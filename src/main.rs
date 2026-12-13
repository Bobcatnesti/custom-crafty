mod config;
mod listener;
mod registry;

use anyhow::{Context, Result};
use std::path::PathBuf;
use tokio::sync::watch;

fn config_path() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    for i in 0..args.len() {
        if args[i] == "--config" {
            if let Some(v) = args.get(i + 1) {
                return PathBuf::from(v);
            }
        }
        if let Some(v) = args[i].strip_prefix("--config=") {
            return PathBuf::from(v);
        }
    }
    PathBuf::from("frontdoor.toml")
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

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();

    let cfg_path = config_path();
    let cfg = config::FrontDoorConfig::load(&cfg_path)
        .with_context(|| format!("loading config {}", cfg_path.display()))?;

    let state_path = PathBuf::from(&cfg.state_file);
    let mut reg = registry::Registry::load(&state_path)
        .with_context(|| format!("loading registry {}", state_path.display()))?;
    if reg.sync_with_config(&cfg) {
        tracing::info!(path = %state_path.display(), "registry reconciled with config");
    }
    reg.save_atomic(&state_path)
        .with_context(|| format!("persisting registry {}", state_path.display()))?;

    tracing::info!(
        backends = cfg.backends.len(),
        crafty = %cfg.crafty.base_url,
        version = env!("CARGO_PKG_VERSION"),
        "frontdoor starting (M1 skeleton: placeholder listeners, no Minecraft protocol yet)"
    );

    let (tx, rx) = watch::channel(false);
    let mut tasks = tokio::task::JoinSet::new();
    for backend in &cfg.backends {
        let entry = &reg.backends[&backend.id];
        if !entry.enabled {
            tracing::info!(backend = %backend.id, "disabled in registry, not listening");
            continue;
        }
        let mut b = backend.clone();
        // Registry is the reconciled source for ports; keep listener on config ports for M1.
        b.public_port = entry.public_port;
        b.local_port = entry.local_port;
        let shutdown_rx = rx.clone();
        tasks.spawn(listener::run_listener(b, shutdown_rx));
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
