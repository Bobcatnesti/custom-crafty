//! Dynamic backend supervisor (M5, D-016): owns the live registry, one
//! listener runtime per listening backend, journaled properties edits on
//! enable/disable, and startup reconciliation (crash recovery).
//!
//! The TOML config seeds the registry on startup (see
//! `Registry::sync_with_config`); after that, state truth lives here and is
//! persisted on every mutation. Disabling a backend stops its public
//! listener and restores its properties; it does *not* stop a running
//! Minecraft server (that remains Crafty's/ the operator's call, and the
//! backend may keep running standalone on its loopback port).

use crate::backend::BackendHandle;
use crate::config::{valid_uuid_like, validate_backend, BackendConfig, EnrollConfig, LimitsConfig};
use crate::crafty::CraftyClient;
use crate::listener;
use crate::properties;
use crate::registry::{Registry, RegistryEntry};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{oneshot, watch, Semaphore};

#[derive(Debug)]
pub enum AdminError {
    NotFound(String),
    Conflict(String),
    Invalid(String),
    MethodNotAllowed(String),
    Internal(String),
}

impl AdminError {
    pub fn status(&self) -> u16 {
        match self {
            AdminError::NotFound(_) => 404,
            AdminError::Conflict(_) => 409,
            AdminError::Invalid(_) => 400,
            AdminError::MethodNotAllowed(_) => 405,
            AdminError::Internal(_) => 500,
        }
    }

    pub fn message(&self) -> String {
        match self {
            AdminError::NotFound(m)
            | AdminError::Conflict(m)
            | AdminError::Invalid(m)
            | AdminError::MethodNotAllowed(m)
            | AdminError::Internal(m) => m.clone(),
        }
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for AdminError {}

impl From<anyhow::Error> for AdminError {
    fn from(e: anyhow::Error) -> Self {
        AdminError::Internal(format!("{e:#}"))
    }
}

pub type AdminResult<T> = Result<T, AdminError>;

#[derive(Debug, Clone, Serialize)]
pub struct BackendStatus {
    pub id: String,
    pub name: String,
    pub crafty_server_id: String,
    pub enabled: bool,
    pub listening: bool,
    pub lifecycle: String,
    pub auto_shutdown: bool,
    pub idle_timeout_secs: u64,
    pub public_port: u16,
    pub local_port: u16,
    pub loopback_bind: bool,
    /// Effective properties `server-port` (bind_port if set, else local_port).
    pub bind_port: u16,
    /// Bedrock UDP listener port (0 = disabled).
    pub public_udp_port: u16,
    /// Effective UDP port reaching the Bedrock backend (0 = disabled).
    pub local_udp_port: u16,
    pub registered_via_admin: bool,
    /// Last listener start failure (e.g. PORT_IN_USE), if any.
    pub start_error: Option<String>,
}

struct Runtime {
    backend: Arc<BackendHandle>,
    shutdown_tx: watch::Sender<bool>,
    task: tokio::task::JoinHandle<Result<()>>,
    /// Bedrock UDP listener task (present only when public_udp_port > 0).
    udp_task: Option<tokio::task::JoinHandle<Result<()>>>,
}

struct Inner {
    registry: Registry,
    runtimes: BTreeMap<String, Runtime>,
    /// Last listener start failure per backend (e.g. PORT_IN_USE),
    /// surfaced via admin status so Crafty UI can warn the operator.
    start_errors: BTreeMap<String, String>,
}

/// Hints for auto-enrollment of a Crafty server the Front Door has never
/// seen (from the Crafty handler when the user flips the switch on).
#[derive(Debug, Clone)]
pub struct AutoEnrollHints {
    pub crafty_server_id: String,
    pub name: String,
    pub server_dir: String,
    /// Port the backend currently binds (Crafty record `server_port`).
    pub bind_port_hint: u16,
    pub auto_shutdown: Option<bool>,
    pub idle_timeout_secs: Option<u64>,
}

pub struct Supervisor {
    inner: Mutex<Inner>,
    enroll: EnrollConfig,
    /// Serializes every mutating operation (enable/disable/register/
    /// unregister/reconcile/stop-all) so listener, registry, and journal
    /// state can never interleave from concurrent admin connections.
    mutation: tokio::sync::Mutex<()>,
    crafty: Arc<CraftyClient>,
    limits: LimitsConfig,
    global: Arc<Semaphore>,
    state_path: PathBuf,
    state_dir: PathBuf,
}

fn save_registry(registry: &Registry, state_path: &Path) -> AdminResult<()> {
    registry
        .save_atomic(state_path)
        .map_err(|e| AdminError::Internal(format!("{e:#}")))
}

fn resolve(inner: &Inner, key: &str) -> Option<String> {
    if inner.registry.backends.contains_key(key) {
        return Some(key.to_string());
    }
    inner
        .registry
        .backends
        .values()
        .find(|e| e.crafty_server_id == key)
        .map(|e| e.id.clone())
}

impl Supervisor {
    fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => {
                tracing::error!("supervisor lock poisoned; recovering inner state");
                poisoned.into_inner()
            }
        }
    }

    pub fn new(
        registry: Registry,
        crafty: Arc<CraftyClient>,
        limits: LimitsConfig,
        global: Arc<Semaphore>,
        state_path: PathBuf,
        state_dir: PathBuf,
        enroll: EnrollConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                registry,
                runtimes: BTreeMap::new(),
                start_errors: BTreeMap::new(),
            }),
            enroll,
            mutation: tokio::sync::Mutex::new(()),
            crafty,
            limits,
            global,
            state_path,
            state_dir,
        })
    }

    fn status_of(inner: &Inner, id: &str) -> Option<BackendStatus> {
        let entry = inner.registry.backends.get(id)?;
        let eff = entry.effective_config();
        let runtime = inner.runtimes.get(id);
        Some(BackendStatus {
            id: entry.id.clone(),
            name: eff.name.clone(),
            crafty_server_id: entry.crafty_server_id.clone(),
            enabled: entry.enabled,
            listening: runtime.is_some(),
            lifecycle: match runtime {
                Some(rt) => rt.backend.lifecycle_label().to_string(),
                None if !entry.enabled => "disabled".to_string(),
                None => "stopped".to_string(),
            },
            auto_shutdown: entry.auto_shutdown,
            idle_timeout_secs: entry.idle_timeout_secs,
            public_port: entry.public_port,
            local_port: entry.local_port,
            loopback_bind: eff.loopback_bind,
            bind_port: eff.effective_bind_port(),
            public_udp_port: eff.public_udp_port,
            local_udp_port: eff.effective_local_udp_port(),
            registered_via_admin: entry.registered_via_admin,
            start_error: inner.start_errors.get(id).cloned(),
        })
    }

    /// Remove runtimes whose listener task has finished unexpectedly.
    async fn prune_finished(self: &Arc<Self>) {
        let finished: Vec<String> = {
            let inner = self.lock_inner();
            inner
                .runtimes
                .iter()
                // A finished Bedrock worker is just as dead as a finished
                // listener (2026-12-21 audit H1): prune both.
                .filter(|(_, rt)| {
                    rt.task.is_finished()
                        || rt.udp_task.as_ref().is_some_and(|t| t.is_finished())
                })
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in finished {
            let rt = {
                let mut inner = self.lock_inner();
                inner.runtimes.remove(&id)
            };
            if let Some(rt) = rt {
                match rt.task.await {
                    Ok(Ok(())) => {
                        tracing::warn!(backend = %id, "listener exited")
                    }
                    Ok(Err(e)) => {
                        tracing::error!(backend = %id, error = %e, "listener failed")
                    }
                    Err(e) => {
                        tracing::error!(backend = %id, error = %e, "listener task failed")
                    }
                }
                if let Some(t) = rt.udp_task {
                    if t.is_finished() {
                        match t.await {
                            Ok(Ok(())) => tracing::warn!(backend = %id, "bedrock listener exited"),
                            Ok(Err(e)) => tracing::error!(backend = %id, error = %e, "bedrock listener failed"),
                            Err(e) => tracing::error!(backend = %id, error = %e, "bedrock listener task failed"),
                        }
                        self.lock_inner()
                            .start_errors
                            .insert(id.clone(), "bedrock listener exited unexpectedly".to_string());
                    } else {
                        t.abort();
                    }
                }
            }
        }
    }

    async fn start_one(self: &Arc<Self>, id: &str) -> AdminResult<()> {
        let cfg = {
            let inner = self.lock_inner();
            if inner.runtimes.contains_key(id) {
                return Ok(());
            }
            let entry = inner
                .registry
                .backends
                .get(id)
                .ok_or_else(|| AdminError::NotFound(format!("unknown backend {id:?}")))?;
            entry.effective_config()
        };
        // Admission needs server.properties (online-mode/whitelist are
        // fail-closed when unreadable), so a backend without server_dir
        // cannot be woken safely — refuse to listen instead of half-working.
        if cfg.server_dir.trim().is_empty() {
            return Err(AdminError::Invalid(format!(
                "backend {id} has no server_dir configured; set it (host path of the Crafty server directory) before enabling"
            )));
        }
        // Port conflict with a currently listening backend? Mirror
        // validate_backend_set (audit M-1): publics key by (bind IP,
        // port) — a specific-IP bind may share a port NUMBER with a
        // loopback local target (D-022) — locals must be disjoint, and
        // public<->local cross-checks apply only in the direction of
        // the non-specific bind.
        {
            let inner = self.lock_inner();
            for (other_id, rt) in &inner.runtimes {
                let oc = &rt.backend.cfg;
                if other_id == id {
                    continue;
                }
                let public_clash = cfg.effective_public_bind() == oc.effective_public_bind()
                    && cfg.public_port == oc.public_port;
                let local_clash = cfg.local_port == oc.local_port;
                let cross_a =
                    !cfg.public_bind_specific() && cfg.public_port == oc.local_port;
                let cross_b =
                    !oc.public_bind_specific() && oc.public_port == cfg.local_port;
                let udp_clash = cfg.public_udp_port > 0
                    && oc.public_udp_port > 0
                    && cfg.effective_public_bind() == oc.effective_public_bind()
                    && cfg.public_udp_port == oc.public_udp_port;
                let local_udp_clash = cfg.public_udp_port > 0
                    && oc.public_udp_port > 0
                    && cfg.effective_local_udp_port() == oc.effective_local_udp_port();
                if public_clash || local_clash || cross_a || cross_b || udp_clash || local_udp_clash
                {
                    return Err(AdminError::Conflict(format!(
                        "ports of backend {id} conflict with listening backend {other_id}"
                    )));
                }
            }
        }
        // Journaled properties edit before anything listens.
        let desired = properties::desired_values(&cfg);
        properties::apply(&self.state_dir, &cfg, &desired)
            .with_context(|| format!("applying server.properties for backend {id}"))
            .map_err(AdminError::from)?;
        let handle = BackendHandle::new(cfg, self.crafty.clone(), self.state_dir.clone());
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (ready_tx, ready_rx) = oneshot::channel();
        let task = tokio::spawn(listener::run_listener(
            handle.clone(),
            self.limits.clone(),
            self.global.clone(),
            shutdown_rx,
            Some(ready_tx),
        ));
        let (udp_ready_tx, udp_ready_rx) = oneshot::channel();
        let mut udp_ready_rx = Some(udp_ready_rx);
        let udp_task = if handle.cfg.public_udp_port > 0 {
            let udp_shutdown = shutdown_tx.subscribe();
            let h = handle.clone();
            Some(tokio::spawn(crate::bedrock::run_bedrock_udp(
                h,
                udp_shutdown,
                Some(udp_ready_tx),
            )))
        } else {
            udp_ready_rx = None;
            None
        };
        {
            let mut inner = self.lock_inner();
            inner.runtimes.insert(
                id.to_string(),
                Runtime {
                    backend: handle.clone(),
                    shutdown_tx,
                    task,
                    udp_task,
                },
            );
        }
        // Surface an immediate bind failure instead of reporting success:
        // the listener signals readiness only after a successful bind.
        fn port_in_use(e: &anyhow::Error) -> bool {
            e.chain().any(|c| {
                c.downcast_ref::<std::io::Error>()
                    .map(|io| io.kind() == std::io::ErrorKind::AddrInUse)
                    .unwrap_or(false)
            }) || format!("{e:#}").contains("Address already in use")
        }
        let ready = tokio::time::timeout(Duration::from_secs(5), ready_rx).await;
        // (message, is_addr_in_use, is_udp)
        let mut start_err: Option<(String, bool, bool)> = match ready {
            Ok(Ok(Ok(()))) => None,
            Ok(Ok(Err(e))) => Some((format!("{e:#}"), port_in_use(&e), false)),
            Ok(Err(_)) => Some(("listener exited before signalling readiness".into(), false, false)),
            Err(_) => Some(("listener did not signal readiness within 5s".into(), false, false)),
        };
        if start_err.is_none() {
            if let Some(rx) = udp_ready_rx.take() {
                match tokio::time::timeout(Duration::from_secs(5), rx).await {
                    Ok(Ok(Ok(()))) => {}
                    Ok(Ok(Err(e))) => {
                        start_err = Some((format!("{e:#}"), port_in_use(&e), true))
                    }
                    Ok(Err(_)) => {
                        start_err =
                            Some(("bedrock listener exited before signalling readiness".into(), false, true))
                    }
                    Err(_) => {
                        start_err =
                            Some(("bedrock listener did not signal readiness within 5s".into(), false, true))
                    }
                }
            }
        }
        if let Some((err, in_use, is_udp)) = start_err {
            // Record the failure for admin status / Crafty warning display.
            let recorded = if in_use {
                let (ip, port) = if is_udp {
                    (
                        handle.cfg.effective_public_bind(),
                        handle.cfg.public_udp_port,
                    )
                } else {
                    (
                        handle.cfg.effective_public_bind(),
                        handle.cfg.public_port,
                    )
                };
                let what = if is_udp { "Bedrock" } else { "public" };
                format!(
                    "PORT_IN_USE: backend {id} {what} port {ip}:{port} is already in use by another process; \
                     Front Door will not start this backend — free that port (stop the conflicting listener) \
                     or choose another public port"
                )
            } else {
                format!("backend {id} failed to start listening: {err}")
            };
            {
                let mut inner = self.lock_inner();
                inner.start_errors.insert(id.to_string(), recorded.clone());
            }
            let rt = {
                let mut inner = self.lock_inner();
                inner.runtimes.remove(id)
            };
            if let Some(mut rt) = rt {
                rt.backend.bump_epoch();
                rt.task.abort();
                if let Some(t) = &mut rt.udp_task {
                    t.abort();
                }
                let _ = (&mut rt.task).await;
            }
            if in_use {
                tracing::error!(backend = %id, "{recorded}");
                return Err(AdminError::Conflict(recorded));
            }
            return Err(AdminError::Internal(recorded));
        }
        // Started cleanly: clear any previous start failure.
        {
            let mut inner = self.lock_inner();
            inner.start_errors.remove(id);
        }
        // Only arm the startup idle check once the listener is proven up.
        handle.schedule_startup_idle_check();
        Ok(())
    }

    async fn stop_runtime(
        self: &Arc<Self>,
        id: &str,
        restore_props: bool,
        tolerate_missing_props: bool,
    ) -> AdminResult<()> {
        let cfg = {
            let inner = self.lock_inner();
            inner
                .registry
                .backends
                .get(id)
                .map(|e| e.effective_config())
        };
        let rt = {
            let mut inner = self.lock_inner();
            inner.start_errors.remove(id);
            inner.runtimes.remove(id)
        };
        // Registry entry may already be gone (unregister flow); the runtime
        // still carries the config needed to restore the journaled props.
        let mut restore_cfg = cfg;
        if let Some(mut rt) = rt {
            if restore_cfg.is_none() {
                restore_cfg = Some(rt.backend.cfg.clone());
            }
            // Invalidate detached idle/wake work from this runtime first.
            rt.backend.bump_epoch();
            let _ = rt.shutdown_tx.send(true);
            match tokio::time::timeout(Duration::from_secs(3), &mut rt.task).await {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(e))) => {
                    tracing::warn!(backend = %id, error = %e, "listener error while stopping")
                }
                Ok(Err(e)) => {
                    tracing::warn!(backend = %id, error = %e, "listener task error while stopping")
                }
                Err(_) => {
                    tracing::warn!(backend = %id, "listener did not stop in 3s; aborting");
                    rt.task.abort();
                }
            }
            if let Some(t) = &mut rt.udp_task {
                t.abort();
            }
        }
        if restore_props {
            if let Some(cfg) = &restore_cfg {
                // Propagate: a failed restore leaves desired values installed
                // and the journal in place (startup reconciliation retries);
                // reporting success here would hide that divergence.
                // Exception: unregister tolerates a missing properties
                // file (server dir deleted externally) — see
                // properties::restore_allowing_missing.
                let restored = if tolerate_missing_props {
                    properties::restore_allowing_missing(&self.state_dir, cfg)
                } else {
                    properties::restore(&self.state_dir, cfg)
                }
                .map_err(AdminError::from)?;
                if restored {
                    tracing::info!(backend = %id, "server.properties restored from journal");
                }
            }
        }
        Ok(())
    }

    /// Startup reconciliation: restore properties for disabled backends that
    /// still have a journal (crash mid-disable), then start every enabled
    /// backend (re-applying its journal idempotently).
    pub async fn reconcile_startup(self: &Arc<Self>) {
        let _guard = self.mutation.lock().await;
        self.reconcile_startup_inner().await;
    }

    async fn reconcile_startup_inner(self: &Arc<Self>) {
        let ids: Vec<String> = {
            let inner = self.lock_inner();
            inner.registry.backends.keys().cloned().collect()
        };
        // Orphaned journals first (backend dropped/renamed while a journal
        // was live): restore their originals before any enabled backend
        // re-applies desired values, so a renamed id cannot capture the
        // already-desired values as its "originals".
        let known: HashSet<String> = ids.iter().cloned().collect();
        let orphans = properties::restore_orphans(&self.state_dir, &known);
        if !orphans.is_empty() {
            tracing::info!(orphans = ?orphans, "startup reconciliation restored orphaned journals");
        }
        for id in &ids {
            let (enabled, cfg) = {
                let inner = self.lock_inner();
                match inner.registry.backends.get(id) {
                    Some(e) => (e.enabled, e.effective_config()),
                    None => continue,
                }
            };
            if !enabled && properties::journal_exists(&self.state_dir, id) {
                match properties::restore(&self.state_dir, &cfg) {
                    Ok(_) => tracing::info!(
                        backend = %id,
                        "startup reconciliation restored server.properties (backend disabled)"
                    ),
                    Err(e) => tracing::error!(
                        backend = %id, error = %e,
                        "startup reconciliation failed to restore server.properties"
                    ),
                }
            }
        }
        for id in &ids {
            let enabled = {
                let inner = self.lock_inner();
                inner
                    .registry
                    .backends
                    .get(id)
                    .map(|e| e.enabled)
                    .unwrap_or(false)
            };
            if enabled {
                if let Err(e) = self.start_one(id).await {
                    tracing::error!(
                        backend = %id, error = %e,
                        "enabled backend failed to start at startup (left enabled in registry; fix and restart, or disable via admin API)"
                    );
                }
            } else {
                tracing::info!(backend = %id, "disabled in registry, not listening");
            }
        }
    }

    pub async fn list_statuses(self: &Arc<Self>) -> Vec<BackendStatus> {
        self.prune_finished().await;
        let inner = self.lock_inner();
        inner
            .registry
            .backends
            .keys()
            .filter_map(|id| Self::status_of(&inner, id))
            .collect()
    }

    pub async fn status(self: &Arc<Self>, key: &str) -> AdminResult<BackendStatus> {
        self.prune_finished().await;
        let inner = self.lock_inner();
        let id = resolve(&inner, key)
            .ok_or_else(|| AdminError::NotFound(format!("unknown backend {key:?}")))?;
        Self::status_of(&inner, &id)
            .ok_or_else(|| AdminError::NotFound(format!("unknown backend {key:?}")))
    }

    pub async fn set_enabled(
        self: &Arc<Self>,
        key: &str,
        enabled: bool,
        auto_shutdown: Option<bool>,
        idle_timeout_secs: Option<u64>,
    ) -> AdminResult<BackendStatus> {
        let _guard = self.mutation.lock().await;
        self.set_enabled_inner(key, enabled, auto_shutdown, idle_timeout_secs)
            .await
    }

    async fn set_enabled_inner(
        self: &Arc<Self>,
        key: &str,
        enabled: bool,
        auto_shutdown: Option<bool>,
        idle_timeout_secs: Option<u64>,
    ) -> AdminResult<BackendStatus> {
        if let Some(idle) = idle_timeout_secs {
            if idle > 86400 {
                return Err(AdminError::Invalid(
                    "idle_timeout_secs must be <= 86400".into(),
                ));
            }
        }
        self.prune_finished().await;
        // Save-before-commit: build the prospective registry, persist it,
        // and only then swap it in. A failed save leaves memory unchanged.
        let (id, settings_changed, was_listening, reg_clone) = {
            let inner = self.lock_inner();
            let id = resolve(&inner, key)
                .ok_or_else(|| AdminError::NotFound(format!("unknown backend {key:?}")))?;
            let (old_auto, old_idle) = {
                let e = inner.registry.backends.get(&id).unwrap();
                (e.auto_shutdown, e.idle_timeout_secs)
            };
            let new_auto = auto_shutdown.unwrap_or(old_auto);
            let new_idle = idle_timeout_secs.unwrap_or(old_idle);
            let mut reg_clone = inner.registry.clone();
            {
                let entry = reg_clone.backends.get_mut(&id).unwrap();
                entry.auto_shutdown = new_auto;
                entry.idle_timeout_secs = new_idle;
                entry.enabled = enabled;
            }
            let changed = new_auto != old_auto || new_idle != old_idle;
            let was_listening = inner.runtimes.contains_key(&id);
            (id, changed, was_listening, reg_clone)
        };
        // Save OUTSIDE the std mutex (2026-12-21 audit M5: fsync while
        // holding it stalls a Tokio worker and every queued admin call).
        // Writers are serialized by `mutation`, so save-then-commit keeps
        // the save-before-commit guarantee.
        save_registry(&reg_clone, &self.state_path)?;
        self.lock_inner().registry = reg_clone;
        if enabled {
            // Live auto/idle changes only take effect on a fresh handle:
            // restart this backend's listener so it picks up the new values.
            if was_listening && settings_changed {
                self.stop_runtime(&id, false, false).await?;
            }
            if let Err(e) = self.start_one(&id).await {
                // Roll back: restore properties first (best effort), then
                // persist disabled (best effort) — never mask the start error.
                let cfg = {
                    let inner = self.lock_inner();
                    inner
                        .registry
                        .backends
                        .get(&id)
                        .map(|e| e.effective_config())
                };
                if let Some(cfg) = &cfg {
                    if let Err(re) = properties::restore(&self.state_dir, cfg) {
                        tracing::error!(backend = %id, error = %re, "rollback properties restore failed");
                    }
                }
                {
                    let mut inner = self.lock_inner();
                    let mut reg_clone = inner.registry.clone();
                    if let Some(entry) = reg_clone.backends.get_mut(&id) {
                        entry.enabled = false;
                    }
                    match save_registry(&reg_clone, &self.state_path) {
                        Ok(()) => inner.registry = reg_clone,
                        Err(se) => tracing::error!(
                            backend = %id, error = %se,
                            "rollback persist failed; registry still shows enabled (consistent with disk)"
                        ),
                    }
                }
                return Err(e);
            }
        } else {
            self.stop_runtime(&id, true, false).await?;
        }
        self.status(&id).await
    }

    pub async fn register(
        self: &Arc<Self>,
        cfg: BackendConfig,
        enabled: bool,
    ) -> AdminResult<BackendStatus> {
        let _guard = self.mutation.lock().await;
        self.register_inner(cfg, enabled).await
    }

    async fn register_inner(
        self: &Arc<Self>,
        cfg: BackendConfig,
        enabled: bool,
    ) -> AdminResult<BackendStatus> {
        validate_backend(&cfg).map_err(|e| AdminError::Invalid(format!("{e:#}")))?;
        let reg_clone = {
            let inner = self.lock_inner();
            for e in inner.registry.backends.values() {
                if e.id == cfg.id {
                    return Err(AdminError::Conflict(format!(
                        "backend id {:?} already registered",
                        cfg.id
                    )));
                }
                if e.crafty_server_id == cfg.crafty_server_id {
                    return Err(AdminError::Conflict(format!(
                        "crafty_server_id {} already registered as backend {:?}",
                        cfg.crafty_server_id, e.id
                    )));
                }
                // Port-space checks mirror validate_backend_set (audit
                // M-1/L-M): publics key by (bind IP, port) so a
                // specific-IP bind may share a port number with a
                // loopback local (D-022); cross-checks only against
                // the non-specific side; UDP space checked too.
                let ec = e.effective_config();
                if ec.effective_public_bind() == cfg.effective_public_bind()
                    && ec.public_port == cfg.public_port
                {
                    return Err(AdminError::Conflict(format!(
                        "public_port {} already used by backend {:?}",
                        cfg.public_port, e.id
                    )));
                }
                if ec.local_port == cfg.local_port {
                    return Err(AdminError::Conflict(format!(
                        "local_port {} already used by backend {:?}",
                        cfg.local_port, e.id
                    )));
                }
                if (!cfg.public_bind_specific() && cfg.public_port == ec.local_port)
                    || (!ec.public_bind_specific() && ec.public_port == cfg.local_port)
                {
                    return Err(AdminError::Conflict(format!(
                        "ports of backend {:?} cross-conflict with backend {:?}",
                        cfg.id, e.id
                    )));
                }
                if cfg.public_udp_port > 0 && ec.public_udp_port > 0 {
                    if cfg.effective_public_bind() == ec.effective_public_bind()
                        && cfg.public_udp_port == ec.public_udp_port
                    {
                        return Err(AdminError::Conflict(format!(
                            "public_udp_port {} already used by backend {:?}",
                            cfg.public_udp_port, e.id
                        )));
                    }
                    if cfg.effective_local_udp_port() == ec.effective_local_udp_port() {
                        return Err(AdminError::Conflict(format!(
                            "local_udp_port {} already used by backend {:?}",
                            cfg.effective_local_udp_port(),
                            e.id
                        )));
                    }
                }
                if e.id == cfg.crafty_server_id || e.crafty_server_id == cfg.id {
                    return Err(AdminError::Conflict(format!(
                        "backend id/crafty_server_id collision with backend {:?}",
                        e.id
                    )));
                }
                let new_dir = cfg.server_dir.trim().trim_end_matches('/');
                let old_dir = e
                    .effective_config()
                    .server_dir
                    .trim()
                    .trim_end_matches('/')
                    .to_string();
                if !new_dir.is_empty() && new_dir == old_dir {
                    return Err(AdminError::Conflict(format!(
                        "server_dir {new_dir:?} already used by backend {:?}",
                        e.id
                    )));
                }
            }
            let entry = RegistryEntry {
                id: cfg.id.clone(),
                enabled: false,
                crafty_server_id: cfg.crafty_server_id.clone(),
                public_port: cfg.public_port,
                local_port: cfg.local_port,
                auto_shutdown: cfg.auto_shutdown,
                idle_timeout_secs: cfg.idle_timeout_secs,
                registered_via_admin: true,
                config: Some(cfg.clone()),
            };
            let mut reg_clone = inner.registry.clone();
            reg_clone.backends.insert(cfg.id.clone(), entry);
            reg_clone
        };
        // Save outside the std mutex (audit M5; writers serialized by
        // `mutation`, so save-then-commit stays safe).
        save_registry(&reg_clone, &self.state_path)?;
        self.lock_inner().registry = reg_clone;
        if enabled {
            if let Err(e) = self.set_enabled_inner(&cfg.id, true, None, None).await {
                // Atomic register semantics: a failed enable removes the
                // just-created registration so the caller can simply retry.
                {
                    let mut inner = self.lock_inner();
                    let mut reg_clone = inner.registry.clone();
                    reg_clone.backends.remove(&cfg.id);
                    match save_registry(&reg_clone, &self.state_path) {
                        Ok(()) => {
                            inner.registry = reg_clone;
                        }
                        Err(se) => {
                            tracing::error!(
                                backend = %cfg.id, error = %se,
                                "failed to roll back registration after enable failure; entry remains registered-but-disabled"
                            );
                        }
                    }
                }
                return Err(e);
            }
        }
        self.status(&cfg.id).await
    }

    /// Auto-enroll a Crafty server the Front Door has never seen (D-018):
    /// allocate ports from the `[enroll]` bases, build a backend config from
    /// the hints + enroll defaults, and register (and enable, per `enabled`).
    /// Idempotent-ish: an already-registered Crafty UUID is simply
    /// enabled/disabled per the hints instead of erroring.
    pub async fn auto_register(
        self: &Arc<Self>,
        hints: AutoEnrollHints,
        enabled: bool,
    ) -> AdminResult<BackendStatus> {
        let _guard = self.mutation.lock().await;
        self.auto_register_inner(hints, enabled).await
    }

    async fn auto_register_inner(
        self: &Arc<Self>,
        hints: AutoEnrollHints,
        enabled: bool,
    ) -> AdminResult<BackendStatus> {
        if !self.enroll.enabled {
            return Err(AdminError::Invalid(
                "auto-enroll is not configured ([enroll] enabled = true required)".into(),
            ));
        }
        if !valid_uuid_like(&hints.crafty_server_id) {
            return Err(AdminError::Invalid(format!(
                "crafty_server_id {:?} is not a UUID",
                hints.crafty_server_id
            )));
        }
        if hints.name.trim().is_empty() {
            return Err(AdminError::Invalid("name must not be empty".into()));
        }
        if hints.server_dir.trim().is_empty() {
            return Err(AdminError::Invalid(
                "server_dir hint is required for auto-enroll".into(),
            ));
        }
        if let Some(idle) = hints.idle_timeout_secs {
            if idle > 86400 {
                return Err(AdminError::Invalid(
                    "idle_timeout_secs must be <= 86400".into(),
                ));
            }
        }
        if let Some(existing) = {
            let inner = self.lock_inner();
            resolve(&inner, &hints.crafty_server_id)
        } {
            return self
                .set_enabled_inner(
                    &existing,
                    enabled,
                    hints.auto_shutdown,
                    hints.idle_timeout_secs,
                )
                .await;
        }
        let mut used: std::collections::HashSet<u16> = std::collections::HashSet::new();
        let mut used_locals: std::collections::HashSet<u16> = std::collections::HashSet::new();
        {
            let inner = self.lock_inner();
            for e in inner.registry.backends.values() {
                used.insert(e.public_port);
                used.insert(e.local_port);
                used_locals.insert(e.local_port);
            }
        }
        let alloc = |used: &mut std::collections::HashSet<u16>,
                     base: u16,
                     what: &str|
         -> AdminResult<u16> {
            let mut p = base;
            loop {
                if !used.contains(&p) {
                    used.insert(p);
                    return Ok(p);
                }
                p = p
                    .checked_add(1)
                    .ok_or_else(|| AdminError::Conflict(format!("{what} port pool exhausted")))?;
                if p >= base.saturating_add(10000) {
                    return Err(AdminError::Conflict(format!(
                        "{what} port pool exhausted from base {base}"
                    )));
                }
            }
        };
        let (local, bind_field) = if self.enroll.port_mode == "crafty" {
            // Crafty owns the port: bind/public follow the Crafty record
            // port; the journal writes back that same value (no rewrite
            // of the server's port). Operator must publish the record
            // port on host loopback (identity or offset publish).
            let hint = hints.bind_port_hint;
            if hint == 0 {
                return Err(AdminError::Invalid(
                    "bind_port_hint (Crafty server_port) is required in crafty port_mode".into(),
                ));
            }
            if used_locals.contains(&hint) {
                return Err(AdminError::Conflict(format!(
                    "local port {hint} already used by another backend"
                )));
            }
            used.insert(hint);
            used_locals.insert(hint);
            (hint, hint)
        } else if self.enroll.loopback_bind {
            let hint = hints.bind_port_hint;
            if hint == 0 {
                return Err(AdminError::Invalid(
                    "bind_port_hint is required in loopback enroll mode".into(),
                ));
            }
            if used.contains(&hint) {
                return Err(AdminError::Conflict(format!(
                    "bind port {hint} already used by another backend"
                )));
            }
            used.insert(hint);
            (hint, 0)
        } else {
            let b = alloc(&mut used, self.enroll.bind_port_base, "bind")?;
            (b, b)
        };
        // Public port: with a specific public_bind IP, players type the
        // server's own (allocated bind) port number — no collision with
        // loopback publishes. Without it, legacy disjoint public pool.
        let public = if self.enroll.public_bind.is_some() {
            let p = if self.enroll.loopback_bind {
                local
            } else {
                bind_field
            };
            used.insert(p);
            p
        } else {
            alloc(&mut used, self.enroll.public_port_base, "public")?
        };
        // Protocol identity is discovered by status ping; the enroll
        // seeds (when set) only label sleeping status pre-discovery.
        let version_name = self.enroll.version_name.clone();
        let short: String = hints
            .crafty_server_id
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .take(8)
            .collect();
        let local_id = {
            let inner = self.lock_inner();
            let mut candidate = format!("mc-{short}");
            let mut n = 2;
            while inner.registry.backends.contains_key(&candidate) {
                candidate = format!("mc-{short}-{n}");
                n += 1;
            }
            candidate
        };
        let cfg = BackendConfig {
            id: local_id,
            name: hints.name.trim().to_string(),
            crafty_server_id: hints.crafty_server_id.clone(),
            public_port: public,
            local_port: local,
            transfer_host: self.enroll.transfer_host.clone(),
            server_dir: hints.server_dir.trim().to_string(),
            loopback_bind: self.enroll.loopback_bind,
            bind_port: bind_field, public_udp_port: 0, local_udp_port: 0, public_bind: self.enroll.public_bind.clone(),
            protocol_version: self.enroll.protocol_version,
            server_version_name: version_name,
            max_players: 20,
            motd: None,
            wake_timeout_secs: 300,
            idle_timeout_secs: hints.idle_timeout_secs.unwrap_or(300),
            auto_shutdown: hints.auto_shutdown.unwrap_or(true),
        };
        tracing::info!(
            backend = %cfg.id, crafty_server_id = %cfg.crafty_server_id,
            public_port = public, local_port = local, bind_port = bind_field,
            "auto-enrolling backend"
        );
        self.register_inner(cfg, enabled).await
    }

    pub async fn unregister(self: &Arc<Self>, key: &str) -> AdminResult<BackendStatus> {
        let _guard = self.mutation.lock().await;
        self.unregister_inner(key).await
    }

    async fn unregister_inner(self: &Arc<Self>, key: &str) -> AdminResult<BackendStatus> {
        self.prune_finished().await;
        let id = {
            let inner = self.lock_inner();
            resolve(&inner, key)
                .ok_or_else(|| AdminError::NotFound(format!("unknown backend {key:?}")))?
        };
        // TOML-managed backends are removed by editing the TOML (startup
        // sync would resurrect them otherwise); refuse loudly here.
        {
            let inner = self.lock_inner();
            let entry = inner.registry.backends.get(&id).unwrap();
            if !entry.registered_via_admin {
                return Err(AdminError::Conflict(format!(
                    "backend {id} is TOML-managed and cannot be unregistered; \
                     remove it from the TOML config or disable it instead"
                )));
            }
        }
        let mut status_before = self.status(&id).await?;
        // Tolerate a missing server.properties here: the entry is being
        // removed for good, so a physically deleted server dir must not
        // wedge unregister forever (the real-test cleanup defect).
        self.stop_runtime(&id, true, true).await?;
        let reg_clone = {
            let inner = self.lock_inner();
            let mut reg_clone = inner.registry.clone();
            reg_clone.backends.remove(&id);
            reg_clone
        };
        // Save outside the std mutex (audit M5; writers serialized by
        // `mutation`, so save-then-commit stays safe).
        save_registry(&reg_clone, &self.state_path)?;
        self.lock_inner().registry = reg_clone;
        tracing::info!(backend = %id, "backend unregistered");
        status_before.listening = false;
        status_before.enabled = false;
        status_before.lifecycle = "unregistered".to_string();
        Ok(status_before)
    }

    /// Graceful process shutdown: stop listeners, keep properties as-is
    /// (enabled backends stay enabled + journaled across restarts).
    pub async fn stop_all(self: &Arc<Self>) {
        let _guard = self.mutation.lock().await;
        let ids: Vec<String> = {
            let inner = self.lock_inner();
            inner.runtimes.keys().cloned().collect()
        };
        for id in &ids {
            if let Err(e) = self.stop_runtime(id, false, false).await {
                tracing::error!(backend = %id, error = %e, "error stopping runtime during shutdown");
            }
        }
    }
}
