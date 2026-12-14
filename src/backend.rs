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
    active_connections: usize,
    waiting_connections: usize,
    last_activity: Instant,
    generation: u64,
}

pub struct BackendHandle {
    pub cfg: BackendConfig,
    crafty: Arc<CraftyClient>,
    inner: Mutex<Inner>,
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
        Arc::new(Self {
            cfg,
            crafty,
            inner: Mutex::new(Inner {
                lifecycle: LifecycleState::Stopped,
                status_cache: None,
                last_probe_failure: None,
                last_seen,
                active_connections: 0,
                waiting_connections: 0,
                last_activity: Instant::now(),
                generation: 0,
            }),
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
        match ping_status("127.0.0.1", self.cfg.local_port, self.cfg.protocol_version).await {
            Ok(info) => {
                {
                    let mut g = self.inner.lock().unwrap();
                    g.status_cache = Some((Instant::now(), info.clone()));
                    g.last_probe_failure = None;
                    g.last_seen = Some(info.value.clone());
                    if !matches!(g.lifecycle, LifecycleState::Stopping) {
                        g.lifecycle = LifecycleState::Running;
                    }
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
        {
            let g = self.inner.lock().unwrap();
            if let Some((at, info)) = &g.status_cache {
                if at.elapsed() < Duration::from_secs(15) {
                    return (info.raw.clone(), true);
                }
            }
        }
        if let Some(info) = self.probe_once().await {
            return (info.raw, true);
        }
        let (last_seen, starting) = {
            let g = self.inner.lock().unwrap();
            (g.last_seen.clone(), Self::starting_since_from(&g.lifecycle))
        };
        (
            sleeping_status(&self.cfg, last_seen.as_ref(), starting),
            false,
        )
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
            self.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
            return;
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
        loop {
            if !self.epoch_current(epoch) {
                self.finish_wake(
                    &wake,
                    WakeState::Failed("Backend was disabled while starting".into()),
                    LifecycleState::Stopped,
                );
                return;
            }
            if self.probe_once().await.is_some() {
                self.finish_wake(&wake, WakeState::Ready, LifecycleState::Running);
                return;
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
        std::fs::write(&token, "tok").unwrap();
        let crafty = Arc::new(
            CraftyClient::new(&CraftyConfig {
                base_url: base_url.into(),
                token_file: token.display().to_string(),
                allow_insecure_tls: false,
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
                bind_port: 0,
                protocol_version: 776,
                server_version_name: "26.2".into(),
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
