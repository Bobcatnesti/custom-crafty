mod admission;
mod auth;
mod backend;
mod config;
mod crafty;
mod listener;
mod proto;
mod registry;
mod status;

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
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
    runtime.block_on(run(cfg))
}

async fn run(cfg: config::FrontDoorConfig) -> Result<()> {
    let state_path = PathBuf::from(&cfg.state_file);
    let mut reg = registry::Registry::load(&state_path)
        .with_context(|| format!("loading registry {}", state_path.display()))?;
    if reg.sync_with_config(&cfg) {
        tracing::info!(path = %state_path.display(), "registry reconciled with config");
    }
    reg.save_atomic(&state_path)
        .with_context(|| format!("persisting registry {}", state_path.display()))?;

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
        "frontdoor starting (status/login handling for MC 26.2; see docs/MILESTONES.md)"
    );

    let (tx, rx) = watch::channel(false);
    let global = Arc::new(Semaphore::new(cfg.limits.max_total_connections));
    let mut tasks = tokio::task::JoinSet::new();
    for backend in &cfg.backends {
        let entry = reg
            .backends
            .get(&backend.id)
            .ok_or_else(|| anyhow::anyhow!("registry missing backend {} after sync", backend.id))?;
        if !entry.enabled {
            tracing::info!(backend = %backend.id, "disabled in registry, not listening");
            continue;
        }
        let mut b = backend.clone();
        // Registry is the reconciled source for ports.
        b.public_port = entry.public_port;
        b.local_port = entry.local_port;
        let handle = backend::BackendHandle::new(b, crafty.clone(), state_dir.clone());
        handle.schedule_startup_idle_check();
        let shutdown_rx = rx.clone();
        tasks.spawn(listener::run_listener(
            handle,
            cfg.limits.clone(),
            global.clone(),
            shutdown_rx,
        ));
    }

    tokio::select! {
        _sig = shutdown_signal() => {
            tracing::info!("shutdown signal received");
        }
        joined = tasks.join_next() => {
            match joined {
                Some(Ok(Ok(()))) => tracing::warn!("a listener exited unexpectedly (all listeners use the same path)"),
                Some(Ok(Err(e))) => {
                    let _ = tx.send(true);
                    return Err(e).context("listener failed");
                }
                Some(Err(e)) => {
                    let _ = tx.send(true);
                    return Err(e).context("listener task panicked");
                }
                None => {}
            }
        }
    }

    let _ = tx.send(true);
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "listener error during shutdown"),
            Err(e) => tracing::warn!(error = %e, "listener task error during shutdown"),
        }
    }
    tracing::info!("frontdoor stopped");
    Ok(())
}
