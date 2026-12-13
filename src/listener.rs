use crate::config::BackendConfig;
use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tokio::sync::watch;

/// Bind the public listener for one backend and serve it until shutdown.
/// M1 placeholder behaviour: log each connection and close it immediately.
/// Real Minecraft status/login handling arrives in M2/M3.
pub async fn run_listener(backend: BackendConfig, shutdown: watch::Receiver<bool>) -> Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", backend.public_port))
        .await
        .with_context(|| {
            format!(
                "binding backend {} public port {}",
                backend.id, backend.public_port
            )
        })?;
    run_listener_with(listener, backend, shutdown).await
}

async fn run_listener_with(
    listener: TcpListener,
    backend: BackendConfig,
    mut shutdown: watch::Receiver<bool>,
) -> Result<()> {
    tracing::info!(backend = %backend.id, port = backend.public_port, "listening (M1 placeholder: connections are logged and closed)");
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                tracing::info!(backend = %backend.id, "shutdown requested, listener stopping");
                return Ok(());
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer)) => {
                        tracing::info!(backend = %backend.id, %peer, "connection (placeholder close, protocol handling is M2+)");
                        drop(stream);
                    }
                    Err(e) => {
                        tracing::warn!(backend = %backend.id, error = %e, "accept error, continuing");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BackendConfig;
    use tokio::io::AsyncReadExt;

    fn backend() -> BackendConfig {
        BackendConfig {
            id: "test".into(),
            name: "Test".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: 0,
            local_port: 25566,
            transfer_host: "127.0.0.1".into(),
        }
    }

    #[tokio::test]
    async fn accepts_then_closes_and_stops_on_shutdown() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let server = tokio::spawn(run_listener_with(listener, backend(), rx.clone()));

        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut buf = [0u8; 8];
        // Placeholder server closes immediately: first read is EOF (0 bytes).
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(n, 0);

        tx.send(true).unwrap();
        drop(rx);
        server.await.unwrap().unwrap();
    }
}
