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
use tokio::sync::Semaphore;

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
        crafty,
        cfg.limits.clone(),
        global,
        state_path.clone(),
        state_dir,
        cfg.enroll.clone(),
    );
    // Startup reconciliation (M5): restore journals for disabled backends,
    // then start every enabled backend (journal re-applied idempotently).
    sup.reconcile_startup().await;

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

    shutdown_signal().await;
    tracing::info!("shutdown signal received");
    sup.stop_all().await;
    tracing::info!("frontdoor stopped");
    Ok(())
}
