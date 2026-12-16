mod admin;
mod admission;
mod auth;
mod backend;
mod bedrock;
mod config;
mod crafty;
mod listener;
mod properties;
mod proto;
mod raknet;
mod registry;
mod status;
mod supervisor;

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, Semaphore};

fn config_path() -> Result<PathBuf> {
    let mut iter = std::env::args().skip(1).peekable();
    let path = match iter.next() {
        None => PathBuf::from("frontdoor.toml"),
        Some(arg) if arg == "--config" => {
            let v = iter
                .next()
                .ok_or_else(|| anyhow::anyhow!("--config requires a path value"))?;
            PathBuf::from(v)
        }
        Some(arg) => match arg.strip_prefix("--config=") {
            Some(v) if !v.is_empty() => PathBuf::from(v),
            Some(_) => anyhow::bail!("--config= requires a non-empty path"),
            None => anyhow::bail!("unknown argument {arg:?} (only --config <path> is supported)"),
        },
    };
    if let Some(extra) = iter.next() {
        anyhow::bail!("unknown argument {extra:?} (only --config <path> is supported)");
    }
    Ok(path)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();

    let cfg_path = config_path()?;
    let cfg = config::FrontDoorConfig::load(&cfg_path)
        .with_context(|| format!("loading config {}", cfg_path.display()))?;

    // Multi-threaded Tokio runtime by default (one worker per CPU). The
    // worker_threads option is a worst-case escape hatch only: raise it only
    // if measured saturation under full concurrency demands more threads.
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all();
    if cfg.runtime.worker_threads > 0 {
        builder.worker_threads(cfg.runtime.worker_threads);
        tracing::info!(
            worker_threads = cfg.runtime.worker_threads,
            "tokio worker threads overridden by config"
        );
    }
    let runtime = builder.build().context("building tokio runtime")?;
    runtime.block_on(run(cfg, &cfg_path))
}

/// Resolve the configured profiles file: absolute as-is; relative paths
/// prefer the config file's directory, then the working directory.
/// `FRONTDOOR_PROFILES` overrides `profiles_file` when set.
fn resolve_profiles_path(wanted: &std::path::Path, cfg_path: &std::path::Path) -> PathBuf {
    let wanted = match std::env::var("FRONTDOOR_PROFILES") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
        _ => wanted.to_path_buf(),
    };
    if wanted.is_absolute() {
        return wanted;
    }
    if let Some(dir) = cfg_path.parent() {
        if !dir.as_os_str().is_empty() {
            let candidate = dir.join(&wanted);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    wanted
}

fn init_profiles(cfg: &config::FrontDoorConfig, cfg_path: &std::path::Path) -> Result<()> {
    let resolved = resolve_profiles_path(std::path::Path::new(&cfg.profiles_file), cfg_path);
    let count = proto::init_profiles_file(&resolved)
        .with_context(|| format!("initialising protocol profiles from {}", resolved.display()))?;
    tracing::info!(
        path = %resolved.display(),
        profiles = count,
        protocols = ?proto::table().protocols(),
        "protocol profiles loaded (missing versions auto-created from backend status pings)"
    );
    Ok(())
}

/// Pure coupled-shutdown decision (unit-tested): true once Crafty has
/// been continuously unreachable for at least `threshold`.
fn crafty_unreachable_too_long(
    first_failure: Option<Instant>,
    now: Instant,
    threshold: Duration,
) -> bool {
    match first_failure {
        Some(t) => !threshold.is_zero() && now.duration_since(t) >= threshold,
        None => false,
    }
}

/// Poll Crafty's liveness endpoint; after `threshold` of continuous
/// failure, signal a clean process exit (see `run`).
async fn monitor_crafty(
    client: Arc<crafty::CraftyClient>,
    threshold: Duration,
    shutdown: watch::Sender<bool>,
) {
    let mut first_failure: Option<Instant> = None;
    loop {
        match client.check().await {
            Ok(()) => {
                if first_failure.take().is_some() {
                    tracing::info!("Crafty reachable again; coupled-shutdown timer reset");
                }
            }
            Err(e) => {
                let now = Instant::now();
                let since = *first_failure.get_or_insert(now);
                if crafty_unreachable_too_long(Some(since), now, threshold) {
                    tracing::error!(
                        error = %e,
                        threshold_secs = threshold.as_secs(),
                        "Crafty unreachable too long; exiting Front Door (coupled shutdown)"
                    );
                    let _ = shutdown.send(true);
                    return;
                }
                tracing::warn!(
                    error = %e,
                    remaining = ?threshold.checked_sub(since.elapsed()).unwrap_or_default(),
                    "Crafty unreachable"
                );
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

async fn run(cfg: config::FrontDoorConfig, cfg_path: &std::path::Path) -> Result<()> {
    // Load the external protocol profiles first: backend handles seed
    // their ping-discovered identity (and auto-create missing rows)
    // from this table at construction/probe time.
    init_profiles(&cfg, cfg_path)?;
    let state_path = PathBuf::from(&cfg.state_file);
    let mut reg = registry::Registry::load(&state_path)
        .with_context(|| format!("loading registry {}", state_path.display()))?;
    let registry_changed = reg.sync_with_config(&cfg);
    if registry_changed {
        tracing::info!(path = %state_path.display(), "registry reconciled with config");
    }
    // Validate the merged TOML+registry set as a whole (cross-backend
    // uniqueness) before anything starts listening.
    let merged: Vec<_> = reg
        .backends
        .values()
        .map(|e| e.effective_config())
        .collect();
    config::validate_backend_set(&merged).context("validating reconciled registry")?;
    if registry_changed || !state_path.exists() {
        reg.save_atomic(&state_path)
            .with_context(|| format!("persisting registry {}", state_path.display()))?;
    }

    let crafty = Arc::new(
        crafty::CraftyClient::new(&cfg.crafty)
            .context("initialising Crafty client (token file)")?,
    );
    let state_dir = state_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    tracing::info!(
        backends = cfg.backends.len(),
        crafty = %cfg.crafty.base_url,
        version = env!("CARGO_PKG_VERSION"),
        "frontdoor starting (protocol profiles from file; backend versions discovered by status ping)"
    );

    let global = Arc::new(Semaphore::new(cfg.limits.max_total_connections));
    let sup = supervisor::Supervisor::new(
        reg,
        crafty.clone(),
        cfg.limits.clone(),
        global,
        state_path.clone(),
        state_dir,
        cfg.enroll.clone(),
    );
    // Startup reconciliation (M5): restore journals for disabled backends,
    // then start every enabled backend (journal re-applied idempotently).
    sup.reconcile_startup().await;

    // Coupled shutdown (optional, crafty.exit_when_unreachable_secs):
    // if Crafty stays unreachable continuously past the threshold,
    // exit cleanly (code 0) through the same path as SIGTERM, so a
    // supervisor with Restart=on-failure leaves Front Door DOWN with
    // Crafty. Disabled by default: Front Door then keeps serving
    // sleeping status through a Crafty outage and recovers alone.
    let (coupled_tx, mut coupled_rx) = watch::channel(false);
    let mut coupled_tx = Some(coupled_tx);
    if cfg.crafty.exit_when_unreachable_secs > 0 {
        let threshold = Duration::from_secs(cfg.crafty.exit_when_unreachable_secs);
        tracing::info!(
            threshold_secs = threshold.as_secs(),
            "coupled shutdown enabled: Front Door exits if Crafty is unreachable continuously for >= threshold"
        );
        let tx = coupled_tx.take().expect("coupled sender present");
        let mon = crafty.clone();
        tokio::spawn(async move { monitor_crafty(mon, threshold, tx).await });
    }

    if let Some(bind) = &cfg.admin.bind {
        let ip: std::net::IpAddr = bind
            .trim()
            .parse()
            .with_context(|| format!("admin.bind {bind:?} is not a valid IP address"))?;
        let token = match &cfg.admin.token_file {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("reading admin token file {path}"))?;
                let text = text.trim().to_string();
                if text.len() < 8 {
                    anyhow::bail!(
                        "admin token file {path} is too short (minimum 8 characters after trim)"
                    );
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let mode = std::fs::metadata(path)
                        .with_context(|| format!("stating admin token file {path}"))?
                        .mode();
                    if mode & 0o077 != 0 {
                        anyhow::bail!(
                            "admin token file {path} must not be group/world accessible (chmod 600)"
                        );
                    }
                }
                Some(text)
            }
            None => None,
        };
        let sup_admin = sup.clone();
        let port = cfg.admin.port;
        tokio::spawn(async move {
            if let Err(e) = admin::run_admin(sup_admin, ip, port, token).await {
                tracing::error!(error = %e, "admin API failed (listeners keep running)");
            }
        });
    }

    tokio::select! {
        _ = shutdown_signal() => {
            tracing::info!("shutdown signal received");
        }
        res = coupled_rx.wait_for(|v| *v) => {
            match res {
                Ok(_) => tracing::warn!("coupled shutdown triggered (Crafty unreachable too long)"),
                Err(_) => tracing::info!("shutdown signal received"),
            }
        }
    }
    sup.stop_all().await;
    tracing::info!("frontdoor stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coupled_shutdown_threshold() {
        let t0 = Instant::now();
        let th = Duration::from_secs(60);
        assert!(!crafty_unreachable_too_long(None, t0, th));
        assert!(!crafty_unreachable_too_long(Some(t0), t0, th));
        assert!(!crafty_unreachable_too_long(
            Some(t0),
            t0 + Duration::from_secs(59),
            th
        ));
        assert!(crafty_unreachable_too_long(
            Some(t0),
            t0 + Duration::from_secs(60),
            th
        ));
        assert!(crafty_unreachable_too_long(
            Some(t0),
            t0 + Duration::from_secs(3600),
            th
        ));
        // Zero threshold disables coupling entirely.
        assert!(!crafty_unreachable_too_long(
            Some(t0),
            t0 + Duration::from_secs(3600),
            Duration::ZERO
        ));
    }
}
