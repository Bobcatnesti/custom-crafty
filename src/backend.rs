//! Per-backend runtime: lifecycle state, single-flight wake, status cache,
//! last-seen persistence, waiting/active accounting, and idle shutdown.

use crate::admission::AdmissionCache;
use crate::config::BackendConfig;
use crate::crafty::CraftyClient;
use crate::status::{ping_status, sleeping_status, StatusInfo};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Debug, Clone, PartialEq)]
pub enum LifecycleState {
    Stopped,
    Starting { since: Instant },
    Running,
    Stopping,
    Error(String),
}

#[derive(Debug, Clone)]
pub enum WakeState {
    Pending,
    Ready,
    Failed(String),
}

pub struct Wake {
    pub started: Instant,
    pub state: watch::Sender<WakeState>,
    // Keeps receiver_count >= 1 for this wake's lifetime so `send` always
    // stores the terminal state, even if no player has subscribed yet.
    _keepalive_rx: watch::Receiver<WakeState>,
}

impl Wake {
    pub fn snapshot(&self) -> WakeState {
        self.state.borrow().clone()
    }
    pub fn subscribe_once(&self) -> watch::Receiver<WakeState> {
        self.state.subscribe()
    }
}

struct Inner {
    lifecycle: LifecycleState,
    status_cache: Option<(Instant, StatusInfo)>,
    last_probe_failure: Option<Instant>,
    last_seen: Option<Value>,
    /// Protocol reported by the backend's own status ping (`version.protocol`),
    /// seeded from the persisted last-seen status at startup. Config
    /// `protocol_version` is only a fallback seed when this is unset.
    discovered_protocol: Option<i32>,
    /// Version name reported by the backend's own status ping.
    discovered_version: Option<String>,
    /// True once a ping has succeeded in THIS process. Identity seeded
    /// from the persisted last-seen file at startup is display-only
    /// (sleeping status): if the backend jar changed while we were down
    /// it may be stale, so login mismatch decisions ignore it until a
    /// fresh probe replaces it (the wake probe always runs before Ready).
    discovered_fresh: bool,
    /// Bedrock (UDP) discovery, separate namespace from Java protocol:
    /// game protocol + version reported by the backend's own RakNet pong.
    bedrock_protocol: Option<i32>,
    bedrock_version: Option<String>,
    bedrock_name: Option<String>,
    bedrock_max: Option<u32>,
    /// Last-known gamemode/level/UID for sleeping synthesis fidelity
    /// (audit: sleeping entries previously hardcoded Survival/world).
    bedrock_gamemode: Option<String>,
    bedrock_level: Option<String>,
    bedrock_uid: Option<String>,
    bedrock_cache: Option<(Instant, crate::bedrock::BedrockStatus)>,
    bedrock_last_failure: Option<Instant>,
    /// Last Crafty-reported running flag for this backend (wrong-server
    /// guardrail cache; TTLs: true 5s, false 1s, unknown 2s).
    crafty_running_cache: Option<(Instant, Option<bool>)>,
    active_connections: usize,
    waiting_connections: usize,
    last_activity: Instant,
    generation: u64,
}

pub struct BackendHandle {
    pub cfg: BackendConfig,
    crafty: Arc<CraftyClient>,
    inner: Mutex<Inner>,
    /// Single-flight gate for crafty_running_fresh (audit M3): timestamp
    /// of the last completed fresh fetch; held across the fetch so
    /// concurrent callers coalesce instead of stampeding Crafty.
    crafty_fresh_at: tokio::sync::Mutex<Option<Instant>>,
    probe_lock: tokio::sync::Mutex<()>,
    wake_slot: Mutex<Option<Arc<Wake>>>,
    /// Runtime epoch: bumped when this handle's listener is torn down
    /// (disable/unregister/failed start). Detached idle/wake tasks capture
    /// the epoch at spawn and must refuse to act (especially Crafty stop)
    /// once it has moved on — otherwise a stale timer from a previous
    /// runtime can stop a backend under a new runtime.
    epoch: AtomicU64,
    pub admission: AdmissionCache,
    last_seen_path: PathBuf,
}

pub struct ActiveGuard {
    backend: Arc<BackendHandle>,
    epoch: u64,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let (gen, idle) = {
            let mut g = self.backend.inner.lock().unwrap();
            g.active_connections = g.active_connections.saturating_sub(1);
            g.last_activity = Instant::now();
            g.generation += 1;
            (g.generation, self.backend.cfg.idle_timeout_secs)
        };
        if g_active(&self.backend) == 0 && self.backend.cfg.auto_shutdown {
            let backend = self.backend.clone();
            let epoch = self.epoch;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(idle)).await;
                backend.idle_stop_if_still_idle(gen, epoch).await;
            });
        }
    }
}

fn g_active(b: &BackendHandle) -> usize {
    b.inner.lock().unwrap().active_connections
}

pub struct WaitingGuard {
    backend: Arc<BackendHandle>,
}

impl Drop for WaitingGuard {
    fn drop(&mut self) {
        let mut g = self.backend.inner.lock().unwrap();
        g.waiting_connections = g.waiting_connections.saturating_sub(1);
    }
}

impl BackendHandle {
    pub fn new(cfg: BackendConfig, crafty: Arc<CraftyClient>, state_dir: PathBuf) -> Arc<Self> {
        let last_seen_path = state_dir.join(format!("{}-last-seen.json", cfg.id));
        let last_seen = match std::fs::read_to_string(&last_seen_path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!(backend = %cfg.id, path = %last_seen_path.display(), error = %e, "corrupt last-seen cache, ignoring");
                    None
                }
            },
            Err(_) => None,
        };
        if last_seen.is_some() {
            tracing::info!(backend = %cfg.id, "loaded last-seen status cache");
        }
        // Seed ping-discovered identity from the persisted last-seen status
        // so sleeping status / mismatch decisions are correct before the
        // first live probe of this process.
        let (discovered_protocol, discovered_version) = match &last_seen {
            Some(v) => {
                let proto = v
                    .get("version")
                    .and_then(|x| x.get("protocol"))
                    .and_then(|x| x.as_i64())
                    .and_then(|n| i32::try_from(n).ok())
                    .filter(|n| *n > 0);
                let name = v
                    .get("version")
                    .and_then(|x| x.get("name"))
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                (proto, name)
            }
            None => (None, None),
        };
        Arc::new(Self {
            cfg,
            crafty,
            inner: Mutex::new(Inner {
                lifecycle: LifecycleState::Stopped,
                status_cache: None,
                last_probe_failure: None,
                last_seen,
                discovered_protocol,
                discovered_version,
                discovered_fresh: false,
                bedrock_protocol: None,
                bedrock_version: None,
                bedrock_name: None,
                bedrock_max: None,
                bedrock_gamemode: None,
                bedrock_level: None,
                bedrock_uid: None,
                bedrock_cache: None,
                bedrock_last_failure: None,
                crafty_running_cache: None,
                active_connections: 0,
                waiting_connections: 0,
                last_activity: Instant::now(),
                generation: 0,
            }),
            crafty_fresh_at: tokio::sync::Mutex::new(None),
            probe_lock: tokio::sync::Mutex::new(()),
            wake_slot: Mutex::new(None),
            epoch: AtomicU64::new(0),
            admission: AdmissionCache::new(),
            last_seen_path,
        })
    }

    // Used by the M5 admin API; kept as the single lifecycle reader.
    #[allow(dead_code)]
    pub fn lifecycle(&self) -> LifecycleState {
        self.inner.lock().unwrap().lifecycle.clone()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Invalidate detached idle/wake work spawned under the current epoch.
    pub fn bump_epoch(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }

    fn epoch_current(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::Acquire) == epoch
    }

    /// Short lowercase lifecycle label for admin/status output.
    pub fn lifecycle_label(&self) -> &'static str {
        match self.lifecycle() {
            LifecycleState::Stopped => "stopped",
            LifecycleState::Starting { .. } => "starting",
            LifecycleState::Running => "running",
            LifecycleState::Stopping => "stopping",
            LifecycleState::Error(_) => "error",
        }
    }

    /// After a (re)start, a backend that was left running by a previous
    /// process has no ActiveGuard drop coming to arm the idle timer.
    /// Schedule one check after the idle timeout; generation guards make it
    /// a no-op if anyone connects meanwhile.
    pub fn schedule_startup_idle_check(self: &Arc<Self>) {
        if !self.cfg.auto_shutdown {
            return;
        }
        let generation = self.inner.lock().unwrap().generation;
        let idle = self.cfg.idle_timeout_secs;
        let epoch = self.epoch();
        let backend = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(idle)).await;
            backend.idle_stop_if_still_idle(generation, epoch).await;
        });
    }

    pub fn connection_started(self: &Arc<Self>) -> ActiveGuard {
        {
            let mut g = self.inner.lock().unwrap();
            g.active_connections += 1;
            g.last_activity = Instant::now();
            g.generation += 1;
        }
        ActiveGuard {
            backend: self.clone(),
            epoch: self.epoch(),
        }
    }

    pub fn try_enter_waiting(self: &Arc<Self>, max: usize) -> Option<WaitingGuard> {
        let mut g = self.inner.lock().unwrap();
        if g.waiting_connections >= max {
            return None;
        }
        g.waiting_connections += 1;
        Some(WaitingGuard {
            backend: self.clone(),
        })
    }

    async fn persist_last_seen(&self, value: &Value) {
        let text = match serde_json::to_string(value) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(backend = %self.cfg.id, error = %e, "last-seen serialize failed, cache not persisted");
                return;
            }
        };
        let tmp = self.last_seen_path.with_extension("tmp");
        let path = self.last_seen_path.clone();
        let backend_id = self.cfg.id.clone();
        let write = async move {
            if let Some(parent) = path.parent() {
                if let Err(e) = tokio::fs::create_dir_all(parent).await {
                    tracing::warn!(backend = %backend_id, path = %parent.display(), error = %e, "last-seen cache dir create failed");
                    return;
                }
            }
            match tok_io_write(&tmp, &text).await {
                Ok(()) => {
                    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
                        tracing::warn!(backend = %backend_id, path = %path.display(), error = %e, "last-seen cache rename failed");
                    }
                }
                Err(e) => {
                    tracing::warn!(backend = %backend_id, path = %tmp.display(), error = %e, "last-seen cache write failed");
                }
            }
        };
        if let Err(e) = tokio::spawn(write).await {
            tracing::warn!(backend = %self.cfg.id, error = %e, "last-seen persist task failed");
        }
    }

    /// Backend protocol as known from its own status ping, falling back
    /// to the optional config seed. `None` = never pinged successfully
    /// and no seed configured (login treats this as "assume the client's
    /// protocol"; the wake-time probe then discovers the truth).
    pub fn known_backend_protocol(&self) -> Option<i32> {
        let discovered = self.inner.lock().unwrap().discovered_protocol;
        discovered.or(self.cfg.protocol_version)
    }

    /// Protocol for login mismatch decisions: identity discovered fresh
    /// in this process, else the config seed. Stale disk-seeded identity
    /// is deliberately ignored here (see `discovered_fresh`); when this
    /// returns None the hold proceeds optimistically and serve_config
    /// re-checks after the wake-time probe.
    pub fn login_backend_protocol(&self) -> Option<i32> {
        let (fresh, discovered) = {
            let g = self.inner.lock().unwrap();
            (g.discovered_fresh, g.discovered_protocol)
        };
        if fresh {
            discovered.or(self.cfg.protocol_version)
        } else {
            self.cfg.protocol_version
        }
    }

    /// Version name matching `login_backend_protocol` (fresh discovery,
    /// else seed/profile), for login-facing mismatch messages.
    pub fn login_version_name(&self) -> String {
        let fresh_name = {
            let g = self.inner.lock().unwrap();
            if g.discovered_fresh {
                g.discovered_version.clone()
            } else {
                None
            }
        };
        if let Some(n) = fresh_name {
            return n;
        }
        if let Some(n) = &self.cfg.server_version_name {
            return n.clone();
        }
        match self.login_backend_protocol() {
            Some(p) => crate::proto::profile_for(p)
                .map(|pr| pr.version_name)
                .unwrap_or_else(|| p.to_string()),
            None => "unknown".to_string(),
        }
    }

    /// Version name for messages/status: ping-discovered name first,
    /// then config seed, then the profiles-table name for the known
    /// protocol, then the number itself.
    pub fn effective_version_name(&self) -> String {
        let (discovered, known) = {
            let g = self.inner.lock().unwrap();
            (g.discovered_version.clone(), g.discovered_protocol)
        };
        if let Some(n) = discovered {
            return n;
        }
        if let Some(n) = &self.cfg.server_version_name {
            return n.clone();
        }
        match self.known_backend_protocol().or(known) {
            Some(p) => crate::proto::profile_for(p)
                .map(|pr| pr.version_name)
                .unwrap_or_else(|| p.to_string()),
            None => "unknown".to_string(),
        }
    }

    fn discovered_info(&self) -> Option<(i32, String)> {
        self.known_backend_protocol()
            .map(|p| (p, self.effective_version_name()))
    }

    /// Whether Crafty itself reports this backend as running (cached;
    /// TTLs: true 5s, false 1s, unknown 2s so a hung Crafty does not
    /// stampede every caller). `None` = unknown (API unreachable /
    /// server not in status list / stub Crafty) — callers fail open in
    /// that case. `Some(false)` while the local port answers means a
    /// *different* server is squatting on this backend's port:
    /// relaying would join the wrong server.
    pub async fn crafty_running(&self) -> Option<bool> {
        {
            let g = self.inner.lock().unwrap();
            if let Some((at, v)) = &g.crafty_running_cache {
                let ttl = match v {
                    Some(true) => Duration::from_secs(5),
                    Some(false) => Duration::from_secs(1),
                    None => Duration::from_secs(2),
                };
                if at.elapsed() < ttl {
                    return *v;
                }
            }
        }
        self.fetch_crafty_running().await
    }

    /// Like `crafty_running` but re-fetches (still updates the cache).
    /// Refusal paths use this so a just-started backend is not refused
    /// on a stale cached `Some(false)` (and vice versa). Concurrent
    /// callers within 400ms of a completed fetch coalesce onto that
    /// result instead of stampeding the Crafty status endpoint per
    /// login attempt (audit M3); the mutex is held across the fetch
    /// on purpose (single-flight) and waiters re-check the timestamp.
    pub async fn crafty_running_fresh(&self) -> Option<bool> {
        let mut slot = self.crafty_fresh_at.lock().await;
        if let Some(at) = *slot {
            if at.elapsed() < Duration::from_millis(400) {
                return self.crafty_running().await;
            }
        }
        let v = self.fetch_crafty_running().await;
        *slot = Some(Instant::now());
        v
    }

    async fn fetch_crafty_running(&self) -> Option<bool> {
        let r = match self
            .crafty
            .server_status(&self.cfg.crafty_server_id)
            .await
        {
            Ok(Some(st)) => Some(st.running),
            _ => None,
        };
        let mut g = self.inner.lock().unwrap();
        g.crafty_running_cache = Some((Instant::now(), r));
        r
    }

    /// The local port a foreign squatter would be occupying for this
    /// backend (Bedrock UDP port for Bedrock backends, else local_port).
    pub fn conflict_port(&self) -> u16 {
        let udp = self.cfg.effective_local_udp_port();
        if udp > 0 {
            udp
        } else {
            self.cfg.local_port
        }
    }

    /// Player/admin-facing explanation for the wrong-server guardrail.
    pub fn port_conflict_msg(&self) -> String {
        format!(
            "PORT_IN_USE: another server is using this backend's port (localhost:{}); \
             Front Door will not relay into a foreign server — tell the admin to free that port",
            self.conflict_port()
        )
    }

    /// `crafty_running()` bounded to 2s, failing open (None) on timeout:
    /// a hung Crafty must not stall a server-list ping for its 30s
    /// request timeout (2026-12-21 audit H-4).
    async fn crafty_running_quick(&self) -> Option<bool> {
        match tokio::time::timeout(Duration::from_secs(2), self.crafty_running()).await {
            Ok(v) => v,
            Err(_) => {
                tracing::debug!(backend = %self.cfg.id, "Crafty status check timed out; failing open");
                None
            }
        }
    }

    /// Protocol number to claim in our status-probe handshake: the
    /// backend's known protocol, else -1 (the wiki Server List Ping
    /// convention for "ping to learn the version"; strict/modded
    /// servers may close on bogus claims like 0 or an arbitrary
    /// profile's protocol — audit finding).
    fn probe_protocol(&self) -> i32 {
        self.known_backend_protocol().unwrap_or(-1)
    }

    /// Probe the Bedrock backend's status endpoint (never wakes).
    /// Transport auto-detection: NetherNet HTTP (`GET /v1/join`, 26.50+
    /// BDS) first, RakNet UDP ping fallback (older BDS). Updates Bedrock
    /// discovery (game protocol/version/max) on success; 2s
    /// positive/negative caches keep list pings cheap.
    pub async fn probe_bedrock(&self) -> Option<crate::bedrock::BedrockStatus> {
        let port = self.cfg.effective_local_udp_port();
        if port == 0 {
            return None;
        }
        {
            let mut g = self.inner.lock().unwrap();
            if let Some((at, st)) = &g.bedrock_cache {
                if at.elapsed() < Duration::from_secs(2) {
                    return Some(st.clone());
                }
            }
            if let Some(at) = g.bedrock_last_failure {
                if at.elapsed() < Duration::from_secs(2) {
                    return None;
                }
            }
            // Stamp the attempt NOW (audit H2): if this probe is
            // cancelled by a caller's timeout (demux 500ms wraps), the
            // negative cache still throttles the next attempt instead
            // of re-probing (and stalling the demux loop) per packet.
            // Success clears the stamp in update_bedrock_discovery.
            g.bedrock_last_failure = Some(Instant::now());
        }
        // Transport auto-detection per backend: NetherNet HTTP first
        // (26.50+ BDS binds TCP signaling), RakNet UDP fallback (older BDS).
        let mut st =
            crate::bedrock::ping_nethernet("127.0.0.1", self.cfg.effective_local_udp_port()).await;
        if st.is_none() {
            st = crate::bedrock::ping_bedrock("127.0.0.1", port).await;
        }
        if st.is_none()
            && crate::bedrock::nethernet_capability_ok("127.0.0.1", port).await
        {
            // BDS >=26.71: 200 application/json with an empty body. Alive,
            // but nothing to discover: synthesize from cached identity so
            // the SDP gate / server list proceed. update_bedrock_discovery
            // only keeps non-empty/positive fields, so trusted discovery is
            // never overwritten with zeros.
            let (name, proto, ver, max, level, gamemode, uid) =
                self.bedrock_sleeping_identity().await;
            st = Some(crate::bedrock::BedrockStatus {
                server_name: name,
                protocol: proto,
                version: ver,
                online: 0,
                max,
                gamemode,
                server_uid: uid,
                level,
            });
        }
        // Same identity guardrail as probe_once: a foreign answerer must
        // not overwrite trusted Bedrock discovery/last-seen state.
        if st.is_some() && self.crafty_running().await == Some(false) {
            tracing::warn!(
                backend = %self.cfg.id,
                "bedrock probe answered but Crafty reports backend stopped; not committing discovery (possible foreign squatter)"
            );
            // Throttle re-probes (2s negative cache) without touching
            // previously committed discovery state. Crafty says our
            // backend is stopped, so lifecycle Running is stale: flip
            // to Stopped so a Ready wake is not reused (audit H1).
            {
                let mut g = self.inner.lock().unwrap();
                g.bedrock_last_failure = Some(Instant::now());
                if matches!(g.lifecycle, LifecycleState::Running) {
                    g.lifecycle = LifecycleState::Stopped;
                }
            }
            return st;
        }
        self.update_bedrock_discovery(st.as_ref());
        st
    }

    fn update_bedrock_discovery(&self, st: Option<&crate::bedrock::BedrockStatus>) {
        let mut g = self.inner.lock().unwrap();
        match st {
            Some(s) => {
                g.bedrock_cache = Some((Instant::now(), s.clone()));
                g.bedrock_last_failure = None;
                if s.protocol > 0 {
                    g.bedrock_protocol = Some(s.protocol);
                }
                if !s.version.is_empty() {
                    g.bedrock_version = Some(s.version.clone());
                }
                if !s.server_name.is_empty() {
                    g.bedrock_name = Some(s.server_name.clone());
                }
                if s.max > 0 {
                    g.bedrock_max = Some(s.max);
                }
                if !s.gamemode.is_empty() {
                    g.bedrock_gamemode = Some(s.gamemode.clone());
                }
                if !s.level.is_empty() {
                    g.bedrock_level = Some(s.level.clone());
                }
                if !s.server_uid.is_empty() {
                    g.bedrock_uid = Some(s.server_uid.clone());
                }
            }
            None => {
                g.bedrock_last_failure = Some(Instant::now());
                // Mirror the Java probe (probe_once Err path): a
                // backend that stops answering is no longer Running,
                // so a stale Ready wake must not be reused — Bedrock
                // wake sites call ensure_waking() right after probes
                // like this, and previously deadlocked forever after
                // an external stop/crash (audit H1).
                if matches!(g.lifecycle, LifecycleState::Running) {
                    g.lifecycle = LifecycleState::Stopped;
                }
            }
        }
    }

    /// Fetch the backend's raw NetherNet `/v1/join` JSON (live proxying).
    /// Discovery is committed only when Crafty does not positively
    /// report the backend stopped (audit M2: a foreign squatter's
    /// identity must not overwrite trusted discovery before callers
    /// run their own guardrail; the POST path commits explicitly via
    /// [`Self::commit_bedrock_discovery`] after its grace loop).
    pub async fn probe_nethernet_raw(&self) -> Option<(String, crate::bedrock::BedrockStatus)> {
        let port = self.cfg.effective_local_udp_port();
        let r = crate::bedrock::ping_nethernet_raw("127.0.0.1", port).await;
        if let Some((_, st)) = &r {
            if self.crafty_running().await != Some(false) {
                self.update_bedrock_discovery(Some(st));
            }
            return r;
        }
        // BDS >=26.71 answers GET /v1/join with 200 application/json and an
        // EMPTY body: the signaling listener is alive but publishes no info.
        // Return the cached identity so the SDP-exchange gate proceeds;
        // committing it later is harmless (update_bedrock_discovery keeps
        // only non-empty/positive fields).
        if crate::bedrock::nethernet_capability_ok("127.0.0.1", port).await {
            let (name, proto, ver, max, level, gamemode, uid) =
                self.bedrock_sleeping_identity().await;
            return Some((
                String::new(),
                crate::bedrock::BedrockStatus {
                    server_name: name,
                    protocol: proto,
                    version: ver,
                    online: 0,
                    max,
                    gamemode,
                    server_uid: uid,
                    level,
                },
            ));
        }
        r
    }

    /// Commit a previously probed Bedrock status as trusted discovery
    /// (callers that re-checked the wrong-server guardrail themselves).
    pub fn commit_bedrock_discovery(&self, st: &crate::bedrock::BedrockStatus) {
        self.update_bedrock_discovery(Some(st));
    }

    /// Sleeping identity for Bedrock status synthesis: last-known backend
    /// name/protocol/version/max/level/gamemode/UID (backend-faithful —
    /// audit: these were previously hardcoded), else its
    /// server.properties (server-name / max-players), else config seeds.
    /// Returns (name, protocol, version, max, level, gamemode, uid).
    pub async fn bedrock_sleeping_identity(
        &self,
    ) -> (String, i32, String, u32, String, String, String) {
        let (proto, ver, bname, bmax, bgamemode, blevel, buid) = {
            let g = self.inner.lock().unwrap();
            (
                g.bedrock_protocol,
                g.bedrock_version.clone(),
                g.bedrock_name.clone(),
                g.bedrock_max,
                g.bedrock_gamemode.clone(),
                g.bedrock_level.clone(),
                g.bedrock_uid.clone(),
            )
        };
        let name = match bname {
            Some(n) => n,
            None => match self.backend_server_name_fallback().await {
                Some(n) => n,
                None => self.cfg.name.clone(),
            },
        };
        let max = match bmax {
            Some(m) => m,
            None => self.backend_max_players_fallback().await,
        };
        let uid = buid.unwrap_or_else(|| {
            crate::bedrock::server_guid_for(&self.cfg.id, &self.cfg.crafty_server_id).to_string()
        });
        (
            name,
            proto.unwrap_or(0),
            ver.unwrap_or_default(),
            max,
            blevel.unwrap_or_else(|| "world".to_string()),
            bgamemode.unwrap_or_else(|| "Survival".to_string()),
            uid,
        )
    }

    /// Cache-only MOTD for the shared Bedrock demux loop (audit H2):
    /// never probes the network and never fetches Crafty status — the
    /// demux loop must not stall on I/O. Live values only from a fresh
    /// (<2s) positive cache whose Crafty verdict is not a fresh
    /// `Some(false)`; otherwise sleeping synthesis. Callers refresh
    /// discovery in a spawned single-flight task.
    pub async fn bedrock_motd_cached(&self) -> String {
        let (cached, foreign) = {
            let g = self.inner.lock().unwrap();
            let cached = match &g.bedrock_cache {
                Some((at, st)) if at.elapsed() < Duration::from_secs(2) => Some(st.clone()),
                _ => None,
            };
            let foreign = matches!(
                &g.crafty_running_cache,
                Some((at, Some(false))) if at.elapsed() < Duration::from_secs(1)
            );
            (cached, foreign)
        };
        if let Some(st) = cached {
            if !foreign {
                return crate::bedrock::build_motd(
                    &st.server_name,
                    st.protocol,
                    &st.version,
                    st.online,
                    st.max,
                    &st.server_uid,
                    &st.gamemode,
                    self.cfg.public_udp_port,
                );
            }
        }
        let (name, proto, ver, max, _level, gamemode, uid) =
            self.bedrock_sleeping_identity().await;
        crate::bedrock::build_motd(
            &name,
            proto,
            &ver,
            0,
            max,
            &uid,
            &gamemode,
            self.cfg.public_udp_port,
        )
    }

    /// Backend's own `server-name` from its server.properties (BDS uses
    /// the same key), else None.
    async fn backend_server_name_fallback(&self) -> Option<String> {
        if self.cfg.server_dir.trim().is_empty() {
            return None;
        }
        let path = std::path::Path::new(&self.cfg.server_dir).join("server.properties");
        let text = tokio::fs::read_to_string(&path).await.ok()?;
        parse_server_name(&text)
    }

    /// Probe the backend once (single-flight) and update caches on success.
    /// Returns the fresh StatusInfo on success.
    pub async fn probe_once(&self) -> Option<StatusInfo> {
        let _guard = self.probe_lock.lock().await;
        // Re-check a very fresh cache inside the lock to coalesce bursts,
        // and honour a 2s negative cache so dead ports aren't re-dialled constantly.
        {
            let g = self.inner.lock().unwrap();
            if let Some((at, info)) = &g.status_cache {
                if at.elapsed() < Duration::from_secs(2) {
                    return Some(info.clone());
                }
            }
            if let Some(at) = g.last_probe_failure {
                if at.elapsed() < Duration::from_secs(2) {
                    return None;
                }
            }
        }
        match ping_status("127.0.0.1", self.cfg.local_port, self.probe_protocol()).await {
            Ok(info) => {
                // Wrong-server guardrail (identity side): if Crafty says
                // this backend is stopped while something answers, the
                // answerer may be a foreign squatter — do NOT commit its
                // identity/protocol/last-seen as ours (callers still get
                // the raw info to make their own refusal decision).
                if self.crafty_running().await == Some(false) {
                    tracing::warn!(
                        backend = %self.cfg.id,
                        protocol = info.protocol,
                        version = %info.version_name,
                        "probe answered but Crafty reports backend stopped; not committing discovery (possible foreign squatter)"
                    );
                    return Some(info);
                }
                // The backend's own reported protocol/name are authoritative
                // (they override any config seed). A protocol with no
                // profiles-file row yet gets one auto-created in the
                // background (minecraft-data fetch, else nearest-era
                // derivation; `auto_generated`-marked + persisted), so
                // operators never hand-add version numbers.
                let changed = {
                    let mut g = self.inner.lock().unwrap();
                    let changed = info.protocol > 0
                        && (g.discovered_protocol != Some(info.protocol)
                            || g.discovered_version.as_deref() != Some(info.version_name.as_str()));
                    if info.protocol > 0 {
                        g.discovered_protocol = Some(info.protocol);
                        if !info.version_name.is_empty() {
                            g.discovered_version = Some(info.version_name.clone());
                        }
                    }
                    g.discovered_fresh = true;
                    g.status_cache = Some((Instant::now(), info.clone()));
                    g.last_probe_failure = None;
                    g.last_seen = Some(info.value.clone());
                    if !matches!(g.lifecycle, LifecycleState::Stopping) {
                        g.lifecycle = LifecycleState::Running;
                    }
                    changed
                };
                if info.protocol > 0 && crate::proto::profile_for(info.protocol).is_none() {
                    let (p, n) = (info.protocol, info.version_name.clone());
                    tokio::spawn(async move {
                        crate::proto::ensure_profile_discovered(p, &n).await;
                    });
                }
                if changed {
                    tracing::info!(
                        backend = %self.cfg.id,
                        protocol = info.protocol,
                        version = %info.version_name,
                        "backend protocol discovered via status ping"
                    );
                }
                self.persist_last_seen(&info.value).await;
                Some(info)
            }
            Err(e) => {
                tracing::debug!(backend = %self.cfg.id, port = self.cfg.local_port, error = %e, "status probe failed");
                let mut g = self.inner.lock().unwrap();
                g.last_probe_failure = Some(Instant::now());
                if matches!(g.lifecycle, LifecycleState::Running) {
                    g.lifecycle = LifecycleState::Stopped;
                    g.status_cache = None;
                }
                None
            }
        }
    }

    /// Status JSON for a server-list ping: live status when reachable (cached
    /// for 15s with single-flight refresh), otherwise sleeping synthesis.
    /// Never wakes the backend.
    pub async fn status_for_list(&self) -> (String, bool) {
        // Cache-hit path gets the same wrong-server gate as the fresh
        // probe (audit L-I): a stopped backend whose port was taken
        // over within the 15s window must not serve stale live JSON.
        let cached_raw = {
            let g = self.inner.lock().unwrap();
            match &g.status_cache {
                Some((at, info)) if at.elapsed() < Duration::from_secs(15) => {
                    Some(info.raw.clone())
                }
                _ => None,
            }
        };
        if let Some(raw) = cached_raw {
            if self.crafty_running_quick().await != Some(false) {
                return (raw, true);
            }
            tracing::debug!(
                backend = %self.cfg.id,
                "status cache suppressed: Crafty reports backend stopped (possible foreign squatter)"
            );
        }
        if let Some(info) = self.probe_once().await {
            // Foreign squatter answered while Crafty says stopped:
            // never serve its status as ours (audit M2).
            if self.crafty_running_quick().await != Some(false) {
                return (info.raw, true);
            }
        }
        let (last_seen, starting) = {
            let g = self.inner.lock().unwrap();
            (g.last_seen.clone(), Self::starting_since_from(&g.lifecycle))
        };
        let discovered = self.discovered_info();
        // players.max for the sleeping entry is the backend's own limit:
        // last-seen ping wins inside sleeping_status; when no ping data is
        // cached yet, resolve it from the backend's server.properties
        // (max-players) before falling back to the config seed.
        let mut cfg = self.cfg.clone();
        cfg.max_players = self.backend_max_players_fallback().await;
        (
            sleeping_status(&cfg, last_seen.as_ref(), discovered.as_ref(), starting),
            false,
        )
    }

    /// Backend's own `max-players` from its server.properties, else the
    /// config seed. Only consulted for sleeping status when no ping
    /// `players.max` is cached (ping data takes precedence upstream).
    async fn backend_max_players_fallback(&self) -> u32 {
        if !self.cfg.server_dir.trim().is_empty() {
            let path = std::path::Path::new(&self.cfg.server_dir).join("server.properties");
            if let Ok(text) = tokio::fs::read_to_string(&path).await {
                if let Some(n) = parse_max_players(&text) {
                    return n;
                }
            }
        }
        self.cfg.max_players
    }

    fn starting_since_from(lc: &LifecycleState) -> Option<Instant> {
        match lc {
            LifecycleState::Starting { since } => Some(*since),
            _ => None,
        }
    }

    fn wake_reusable(&self, w: &Wake) -> bool {
        match w.snapshot() {
            WakeState::Pending => true,
            WakeState::Ready => matches!(self.lifecycle(), LifecycleState::Running),
            WakeState::Failed(_) => false,
        }
    }

    /// Drop a stale Ready wake (e.g. backend was stopped externally after a
    /// successful wake). Callers that just probed the backend asleep should
    /// invoke this before `ensure_waking` so a fresh attempt is spawned.
    pub fn invalidate_ready_wake(&self) {
        let mut slot = self.wake_slot.lock().unwrap();
        if let Some(w) = &*slot {
            if matches!(w.snapshot(), WakeState::Ready) {
                *slot = None;
            }
        }
    }

    /// Single-flight wake: concurrent callers share one startup attempt.
    /// Returns the shared Wake; subscribe to watch its state.
    pub fn ensure_waking(self: &Arc<Self>) -> Arc<Wake> {
        {
            let slot = self.wake_slot.lock().unwrap();
            if let Some(w) = &*slot {
                if self.wake_reusable(w) {
                    return w.clone();
                }
            }
        }
        let (tx, rx) = watch::channel(WakeState::Pending);
        let wake = Arc::new(Wake {
            started: Instant::now(),
            state: tx,
            _keepalive_rx: rx,
        });
        {
            let mut slot = self.wake_slot.lock().unwrap();
            // Another caller may have won the race while we built ours.
            if let Some(existing) = &*slot {
                if self.wake_reusable(existing) {
                    return existing.clone();
                }
            }
            *slot = Some(wake.clone());
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.lifecycle = LifecycleState::Starting {
                since: wake.started,
            };
        }
        let backend = self.clone();
        let w = wake.clone();
        let epoch = self.epoch();
        let handle = tokio::spawn(async move {
            backend.run_wake(w, epoch).await;
        });
        // Supervise the wake task: a panic must not strand waiters in Pending.
        let backend2 = self.clone();
        let w2 = wake.clone();
        tokio::spawn(async move {
            if let Err(e) = handle.await {
                tracing::error!(backend = %backend2.cfg.id, error = %e, "wake task failed");
                backend2.finish_wake(
                    &w2,
                    WakeState::Failed("Internal wake task failed".into()),
                    LifecycleState::Error("wake task failed".into()),
                );
            }
        });
        wake
    }

    async fn run_wake(self: &Arc<Self>, wake: Arc<Wake>, epoch: u64) {
        if !self.epoch_current(epoch) {
            self.finish_wake(
                &wake,
                WakeState::Failed("Backend was disabled while starting".into()),
                LifecycleState::Stopped,
            );
            return;
        }
        // Already running? (e.g. started manually in Crafty UI)
        if self.probe_once().await.is_some() {
            // Wrong-server guardrail: if Crafty says THIS backend is not
            // running, the answering process is a foreign squatter on the
            // local port — do not mark Ready (poll loop will deadline-fail
            // with PORT_IN_USE after the grace window).
            if self.crafty_running_fresh().await != Some(false) {
                self.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
                return;
            }
            tracing::warn!(
                backend = %self.cfg.id,
                "local port answers but Crafty reports this backend stopped; possible foreign server on the port"
            );
        }
        // Bounded start attempts (M6): permanent HTTP errors (403/404/other
        // 4xx = misprovisioning) fail fast with an actionable message;
        // transient failures (network, timeout, 5xx) retry up to 3 attempts
        // with backoff, then fall through to readiness polling (the start
        // may have queued server-side despite the response error).
        const MAX_START_ATTEMPTS: usize = 3;
        let mut attempt = 0usize;
        loop {
            if !self.epoch_current(epoch) {
                self.finish_wake(
                    &wake,
                    WakeState::Failed("Backend was disabled while starting".into()),
                    LifecycleState::Stopped,
                );
                return;
            }
            attempt += 1;
            match self.crafty.start_server(&self.cfg.crafty_server_id).await {
                Ok(()) => {
                    tracing::info!(backend = %self.cfg.id, "Crafty start_server queued");
                    break;
                }
                Err(e) => {
                    let status = crate::crafty::api_status(&e);
                    match status {
                        Some(403) | Some(404) => {
                            let msg = format!(
                                "Crafty refused to start the server (HTTP {}): \
                                 check the frontdoor role/key provisioning for this backend",
                                status.unwrap()
                            );
                            tracing::error!(backend = %self.cfg.id, error = %e, "start_server permanently refused");
                            self.finish_wake(
                                &wake,
                                WakeState::Failed(msg.clone()),
                                LifecycleState::Error(msg),
                            );
                            return;
                        }
                        Some(s) if (400..500).contains(&s) => {
                            let msg = format!(
                                "Crafty rejected start_server (HTTP {s}): not retrying a permanent error"
                            );
                            tracing::error!(backend = %self.cfg.id, error = %e, "start_server rejected");
                            self.finish_wake(
                                &wake,
                                WakeState::Failed(msg.clone()),
                                LifecycleState::Error(msg),
                            );
                            return;
                        }
                        _ => {
                            if attempt >= MAX_START_ATTEMPTS {
                                tracing::warn!(
                                    backend = %self.cfg.id, error = %e, attempts = attempt,
                                    "Crafty start_server failed after retries; polling readiness anyway"
                                );
                                break;
                            }
                            let backoff = Duration::from_secs(if attempt == 1 { 1 } else { 2 });
                            tracing::warn!(
                                backend = %self.cfg.id, error = %e, attempt,
                                "Crafty start_server transient failure; retrying"
                            );
                            tokio::time::sleep(backoff).await;
                        }
                    }
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(self.cfg.wake_timeout_secs);
        let mut conflict_since: Option<Instant> = None;
        // Once a foreign-squatter verdict was seen during this wake,
        // require two consecutive answering+running polls before Ready
        // (Crafty's running flag can flip true while our process is
        // still dying on the occupied port and the squatter answers).
        let mut conflict_seen = false;
        let mut ready_streak = 0u32;
        loop {
            if !self.epoch_current(epoch) {
                self.finish_wake(
                    &wake,
                    WakeState::Failed("Backend was disabled while starting".into()),
                    LifecycleState::Stopped,
                );
                return;
            }
            // Readiness: Java status ping, plus Bedrock probe for Bedrock
            // backends (their wake must not depend on the Java probe).
            let answering = self.probe_once().await.is_some()
                || (self.cfg.public_udp_port > 0 && self.probe_bedrock().await.is_some());
            if answering {
                match self.crafty_running().await {
                    Some(false) => {
                        // Foreign squatter (or Crafty status lag right after
                        // start): grace window, then fail loudly.
                        conflict_seen = true;
                        ready_streak = 0;
                        let since = *conflict_since.get_or_insert_with(Instant::now);
                        if since.elapsed() > Duration::from_secs(30) {
                            let msg = self.port_conflict_msg();
                            tracing::error!(backend = %self.cfg.id, "{msg}");
                            self.finish_wake(
                                &wake,
                                WakeState::Failed(msg.clone()),
                                LifecycleState::Error(msg),
                            );
                            return;
                        }
                    }
                    _ => {
                        if conflict_seen {
                            ready_streak += 1;
                            if ready_streak < 2 {
                                // keep polling (loop tail sleeps)
                            } else {
                                self.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
                                return;
                            }
                        } else {
                            self.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
                            return;
                        }
                    }
                }
            } else {
                conflict_since = None;
                // Polls separated by a non-answering gap must not
                // combine into the two-poll Ready streak (audit L14).
                ready_streak = 0;
            }
            if Instant::now() >= deadline {
                let msg = format!(
                    "Timed out after {}s waiting for the server to start",
                    self.cfg.wake_timeout_secs
                );
                self.finish_wake(
                    &wake,
                    WakeState::Failed(msg.clone()),
                    LifecycleState::Error(msg),
                );
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    fn finish_wake(&self, wake: &Arc<Wake>, state: WakeState, lifecycle: LifecycleState) {
        {
            let mut g = self.inner.lock().unwrap();
            g.lifecycle = lifecycle;
        }
        let is_failed = matches!(state, WakeState::Failed(_));
        let _ = wake.state.send(state);
        if is_failed {
            let mut slot = self.wake_slot.lock().unwrap();
            if let Some(existing) = &*slot {
                if Arc::ptr_eq(existing, wake) {
                    *slot = None;
                }
            }
        }
    }

    async fn idle_stop_if_still_idle(self: &Arc<Self>, generation: u64, epoch: u64) {
        if !self.cfg.auto_shutdown || !self.epoch_current(epoch) {
            return;
        }
        {
            let g = self.inner.lock().unwrap();
            if g.active_connections > 0 || g.generation != generation {
                return;
            }
            if g.last_activity.elapsed() < Duration::from_secs(self.cfg.idle_timeout_secs) {
                return;
            }
        }
        // Only stop a backend that is actually up (probe does not wake anything).
        // If it is still Starting (e.g. the only player disconnected mid-start),
        // wait and re-probe instead of leaking an idle running backend. The
        // wake slot stays intact — its wake is still Pending.
        let mut probe = self.probe_once().await;
        while probe.is_none() && matches!(self.lifecycle(), LifecycleState::Starting { .. }) {
            {
                let g = self.inner.lock().unwrap();
                if g.active_connections > 0 || g.generation != generation {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
            probe = self.probe_once().await;
        }
        if probe.is_none() {
            let mut g = self.inner.lock().unwrap();
            if matches!(g.lifecycle, LifecycleState::Running) {
                g.lifecycle = LifecycleState::Stopped;
            }
            drop(g);
            // Clear the slot only if the wake is not still Pending (clearing a
            // pending wake would let a later login spawn a duplicate attempt).
            let mut slot = self.wake_slot.lock().unwrap();
            if let Some(w) = &*slot {
                if !matches!(w.snapshot(), WakeState::Pending) {
                    *slot = None;
                }
            }
            return;
        }
        // Atomic claim: re-check generation/active/epoch and transition to
        // Stopping in the same critical section (no TOCTOU between check and act).
        {
            let mut g = self.inner.lock().unwrap();
            if g.active_connections > 0 || g.generation != generation || !self.epoch_current(epoch)
            {
                return;
            }
            g.lifecycle = LifecycleState::Stopping;
        }
        tracing::info!(backend = %self.cfg.id, idle_secs = self.cfg.idle_timeout_secs, "idle timeout reached, stopping backend via Crafty");
        match self.crafty.stop_server(&self.cfg.crafty_server_id).await {
            Ok(()) => {
                // A connection that arrived while Crafty was stopping must not be
                // stranded: restart the backend for it instead of settling Stopped.
                let arrived_meanwhile = {
                    let g = self.inner.lock().unwrap();
                    g.active_connections > 0 || g.generation != generation
                };
                // Clear the slot only if it does not hold a still-Pending
                // wake (a login may have installed a fresh wake while the
                // stop was in flight; clearing it would orphan that wake).
                {
                    let mut slot = self.wake_slot.lock().unwrap();
                    if let Some(w) = &*slot {
                        if !matches!(w.snapshot(), WakeState::Pending) {
                            *slot = None;
                        }
                    }
                }
                if arrived_meanwhile {
                    tracing::warn!(backend = %self.cfg.id, "connection arrived during idle stop; restarting backend");
                    let _ = self.ensure_waking();
                } else {
                    let mut g = self.inner.lock().unwrap();
                    g.lifecycle = LifecycleState::Stopped;
                    g.status_cache = None;
                }
            }
            Err(e) => {
                let mut g = self.inner.lock().unwrap();
                g.lifecycle = LifecycleState::Error(format!("idle stop failed: {e}"));
                tracing::warn!(backend = %self.cfg.id, error = %e, "idle stop via Crafty failed");
            }
        }
    }
}

/// Parse `server-name` from server.properties content. Reuses the
/// shared parser (audit L-N: `=`/`:` separators, comments handled).
fn parse_server_name(text: &str) -> Option<String> {
    crate::admission::parse_properties(text)
        .get("server-name")
        .cloned()
        .filter(|v| !v.is_empty())
}

/// Parse `max-players` from server.properties content.
fn parse_max_players(text: &str) -> Option<u32> {
    crate::admission::parse_properties(text)
        .get("max-players")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| *n > 0)
}

async fn tok_io_write(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    tokio::fs::write(path, text).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CraftyConfig;
    use std::sync::Arc;

    fn handle(wake_timeout_secs: u64) -> Arc<BackendHandle> {
        handle_with_url("http://127.0.0.1:9", wake_timeout_secs)
    }

    fn handle_with_url(base_url: &str, wake_timeout_secs: u64) -> Arc<BackendHandle> {
        // Unique dir per call: tests run in parallel and share a process, so a
        // pid-only dir lets one test's token write race another's read (empty
        // token -> CraftyClient::new fails intermittently).
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("fd-backend-test-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        let token = dir.join("token");
        std::fs::write(&token, "test-token-123456").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600));
        }
        let crafty = Arc::new(
            CraftyClient::new(&CraftyConfig {
                base_url: base_url.into(),
                token_file: token.display().to_string(),
                allow_insecure_tls: false,
                exit_when_unreachable_secs: 0,
            })
            .unwrap(),
        );
        // A port with nothing listening: get one by binding then dropping.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = probe.local_addr().unwrap().port();
        drop(probe);
        BackendHandle::new(
            BackendConfig {
                id: "t".into(),
                name: "T".into(),
                crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
                public_port: 25565,
                local_port: closed_port,
                transfer_host: "127.0.0.1".into(),
                server_dir: dir.display().to_string(),
                loopback_bind: true,
                bind_port: 0, public_udp_port: 0, local_udp_port: 0, public_bind: None,
                protocol_version: Some(776),
                server_version_name: Some("26.2".into()),
                max_players: 20,
                motd: None,
                wake_timeout_secs,
                idle_timeout_secs: 300,
                auto_shutdown: true,
            },
            crafty,
            dir,
        )
    }

    #[tokio::test]
    async fn stale_ready_wake_is_not_reused_when_stopped() {
        let h = handle(2);
        let (tx, rx) = watch::channel(WakeState::Ready);
        let stale = Arc::new(Wake {
            started: Instant::now(),
            state: tx,
            _keepalive_rx: rx,
        });
        *h.wake_slot.lock().unwrap() = Some(stale.clone());
        // lifecycle is Stopped (not Running): ensure_waking must spawn a fresh attempt.
        let w = h.ensure_waking();
        assert!(
            !Arc::ptr_eq(&w, &stale),
            "stale Ready wake must not be reused while Stopped"
        );
        assert!(matches!(w.snapshot(), WakeState::Pending));
    }

    /// Fake Crafty HTTP server answering every request with `status`.
    async fn serve_crafty_always(status: u16, hits: Arc<std::sync::atomic::AtomicUsize>) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let reason = match status {
                        403 => "Forbidden",
                        500 => "Internal Server Error",
                        _ => "Status",
                    };
                    let body = r#"{"status":"error"}"#;
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    async fn wait_terminal(wake: &Wake, secs: u64) -> WakeState {
        let mut rx = wake.subscribe_once();
        tokio::time::timeout(Duration::from_secs(secs), async {
            loop {
                let state = { rx.borrow().clone() };
                match state {
                    WakeState::Pending => {
                        let _ = rx.changed().await;
                    }
                    s => return s,
                }
            }
        })
        .await
        .expect("wake did not reach a terminal state in time")
    }

    #[tokio::test]
    async fn wake_fails_fast_on_403_without_retry() {
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let port = serve_crafty_always(403, hits.clone()).await;
        let h = handle_with_url(&format!("http://127.0.0.1:{port}"), 300);
        let w = h.ensure_waking();
        let state = wait_terminal(&w, 5).await;
        match state {
            WakeState::Failed(msg) => {
                assert!(msg.contains("403"), "msg: {msg}");
                assert!(msg.contains("provisioning"), "msg: {msg}");
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(h.lifecycle_label(), "error");
    }

    #[tokio::test]
    async fn wake_retries_transient_500_three_times_then_times_out() {
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let port = serve_crafty_always(500, hits.clone()).await;
        let h = handle_with_url(&format!("http://127.0.0.1:{port}"), 1);
        let w = h.ensure_waking();
        let state = wait_terminal(&w, 15).await;
        match state {
            WakeState::Failed(msg) => assert!(msg.contains("Timed out"), "msg: {msg}"),
            other => panic!("expected Failed timeout, got {other:?}"),
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 3);
    }

    #[test]
    fn parse_server_name_from_properties() {
        assert_eq!(
            parse_server_name("server-name=My BDS\nmax-players=5\n"),
            Some("My BDS".to_string())
        );
        assert_eq!(parse_server_name("#server-name=Hidden\n"), None);
        assert_eq!(parse_server_name("server-name=\n"), None);
        assert_eq!(parse_server_name(""), None);
    }

    #[test]
    fn parse_max_players_from_properties() {
        assert_eq!(parse_max_players("max-players=42\n"), Some(42));
        assert_eq!(
            parse_max_players("# comment\nmotd=x\nmax-players= 7 \n"),
            Some(7)
        );
        // Commented-out and invalid/zero values are ignored.
        assert_eq!(parse_max_players("#max-players=99\n"), None);
        assert_eq!(parse_max_players("max-players=0\n"), None);
        assert_eq!(parse_max_players("max-players=abc\n"), None);
        assert_eq!(parse_max_players(""), None);
    }

    #[test]
    fn wake_publish_before_subscribe_is_stored() {
        let h = handle(2);
        let (tx, rx) = watch::channel(WakeState::Pending);
        let wake = Arc::new(Wake {
            started: Instant::now(),
            state: tx,
            _keepalive_rx: rx,
        });
        // No external subscriber exists yet — send must still be stored
        // because Wake itself holds a receiver.
        h.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
        assert!(matches!(wake.snapshot(), WakeState::Ready));
        let late = wake.subscribe_once();
        assert!(matches!(*late.borrow(), WakeState::Ready));
    }
}
