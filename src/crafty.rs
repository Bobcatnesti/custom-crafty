//! Minimal Crafty Controller 4 v2 API client (see docs/CRAFTY-API.md).
//! The bearer token is read once from `token_file` at startup and never logged.

use crate::config::CraftyConfig;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone)]
#[allow(dead_code)] // parsed for diagnostics/M6; wake readiness uses MC status probes
pub struct ServerStatus {
    pub running: bool,
    pub version: Option<String>,
    pub online: u64,
    pub max: u64,
}

/// Typed HTTP error from Crafty so callers can distinguish permanent
/// misprovisioning (403/404) from transient failures (network/5xx) —
/// the M6 wake-retry policy depends on it.
#[derive(Debug)]
pub struct CraftyApiError {
    pub status: u16,
    pub path: String,
    pub body: String,
}

impl std::fmt::Display for CraftyApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Crafty request {} returned HTTP {}: {}",
            self.path, self.status, self.body
        )
    }
}

impl std::error::Error for CraftyApiError {}

/// Extract the HTTP status from an anyhow error, if it is a CraftyApiError.
pub fn api_status(err: &anyhow::Error) -> Option<u16> {
    err.downcast_ref::<CraftyApiError>().map(|e| e.status)
}

pub struct CraftyClient {
    base_url: String,
    token: String,
    http: reqwest::Client,
}

impl CraftyClient {
    pub fn new(cfg: &CraftyConfig) -> Result<Self> {
        let token = std::fs::read_to_string(&cfg.token_file)
            .with_context(|| format!("reading Crafty token file {}", cfg.token_file))?
            .trim()
            .to_string();
        if token.is_empty() {
            bail!("Crafty token file {} is empty", cfg.token_file);
        }
        // Mirror the admin-token hardening (audit L1): minimum length
        // and no group/world access on Unix. Scoped tokens guard
        // start/stop for their servers; a world-readable file would
        // hand that to any local user. (Provisioner writes 0600.)
        if token.len() < 8 {
            bail!(
                "Crafty token file {} is too short (minimum 8 characters after trim)",
                cfg.token_file
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mode = std::fs::metadata(&cfg.token_file)
                .with_context(|| format!("stating Crafty token file {}", cfg.token_file))?
                .mode();
            if mode & 0o077 != 0 {
                bail!(
                    "Crafty token file {} must not be group/world accessible (chmod 600)",
                    cfg.token_file
                );
            }
        }
        if token.bytes().any(|b| b <= b' ' || b >= 0x7f) {
            bail!("Crafty token contains whitespace, control, or non-ASCII characters");
        }
        let builder = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            // Fail fast on a dead/unreachable Crafty instead of sitting
            // in the wake path for the full 30s request timeout.
            .connect_timeout(Duration::from_secs(5))
            // Defense in depth (audit L15): never follow redirects into
            // unexpected endpoints with a bearer token attached.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!(
                "custom-crafty-frontdoor/",
                env!("CARGO_PKG_VERSION")
            ))
            .danger_accept_invalid_certs(cfg.allow_insecure_tls);
        if cfg.allow_insecure_tls {
            tracing::warn!(
                "Crafty TLS verification disabled by config (allow_insecure_tls) — dev only"
            );
        }
        let http = builder.build().context("building Crafty HTTP client")?;
        Ok(Self {
            base_url: cfg.base_url.trim_end_matches('/').to_string(),
            token,
            http,
        })
    }

    async fn request_json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let url = format!("{}{}", self.base_url, path);
        let mut req = self.http.request(method, &url).bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let mut resp = req
            .send()
            .await
            .with_context(|| format!("Crafty request {path} failed"))?;
        let status = resp.status();
        // Cap the response body: a malfunctioning endpoint must not be able
        // to force unbounded allocation.
        const MAX_BODY: usize = 1024 * 1024;
        let mut bytes: Vec<u8> = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .with_context(|| format!("reading Crafty response body for {path} (HTTP {status})"))?
        {
            if bytes.len() + chunk.len() > MAX_BODY {
                bail!("Crafty response body for {path} exceeds {MAX_BODY} bytes");
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let text = String::from_utf8_lossy(&bytes);
            return Err(CraftyApiError {
                status: status.as_u16(),
                path: path.to_string(),
                body: truncate(&text, 300),
            }
            .into());
        }
        // Parse straight from bytes: avoids a lossy String copy of every
        // Crafty response on the wake/status hot paths.
        let v: Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("parsing Crafty response for {path}"))?;
        if v.get("status").and_then(|s| s.as_str()) != Some("ok") {
            let text = String::from_utf8_lossy(&bytes);
            bail!(
                "Crafty request {path} returned error: {}",
                truncate(&text, 300)
            );
        }
        Ok(v)
    }

    /// Liveness probe for the coupled-shutdown monitor:
    /// `GET /api/v2/crafty/check/` (unauthenticated upstream, answers
    /// 200 `{"status":"ok"}` when the Crafty web process is up).
    pub async fn check(&self) -> Result<()> {
        self.request_json(reqwest::Method::GET, "/api/v2/crafty/check/", None)
            .await?;
        Ok(())
    }

    /// Queue a lifecycle action. NOTE: HTTP 200 only means Crafty queued the
    /// command (audited + enqueued) — readiness must be probed separately.
    pub async fn action(&self, server_id: &str, action: &str) -> Result<()> {
        // Defense in depth (audit L15): refuse to interpolate anything
        // that is not UUID-shaped into the request path. All current
        // callers pass config-validated ids, so this never fires today.
        if !crate::config::valid_uuid_like(server_id) {
            bail!("invalid Crafty server id {server_id:?}");
        }
        self.request_json(
            reqwest::Method::POST,
            &format!("/api/v2/servers/{server_id}/action/{action}"),
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn start_server(&self, server_id: &str) -> Result<()> {
        self.action(server_id, "start_server").await
    }

    pub async fn stop_server(&self, server_id: &str) -> Result<()> {
        self.action(server_id, "stop_server").await
    }

    /// GET /api/v2/servers/status/ (undocumented in the official OpenAPI spec,
    /// present in pinned source and live-verified).
    #[allow(dead_code)] // diagnostics/M6; wake readiness probes the MC port directly
    pub async fn server_status(&self, server_id: &str) -> Result<Option<ServerStatus>> {
        let v = self
            .request_json(reqwest::Method::GET, "/api/v2/servers/status/", None)
            .await?;
        let arr = v
            .get("data")
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();
        for item in &arr {
            if item.get("id").and_then(|x| x.as_str()) == Some(server_id) {
                let running = item
                    .get("running")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false);
                let version = match item.get("version") {
                    Some(Value::String(s)) if s != "False" && !s.is_empty() => Some(s.clone()),
                    _ => None,
                };
                return Ok(Some(ServerStatus {
                    running,
                    version,
                    online: item.get("online").and_then(|x| x.as_u64()).unwrap_or(0),
                    max: item.get("max").and_then(|x| x.as_u64()).unwrap_or(0),
                }));
            }
        }
        Ok(None)
    }

    /// GET /api/v2/servers/{id}/ — full server record (path, ports, type, execution command).
    /// Used by M5 enrollment/admin flows.
    #[allow(dead_code)]
    pub async fn server_detail(&self, server_id: &str) -> Result<Value> {
        // Same path-interpolation guard as action() (audit L-L).
        if !crate::config::valid_uuid_like(server_id) {
            bail!("invalid Crafty server id {server_id:?}");
        }
        let v = self
            .request_json(
                reqwest::Method::GET,
                &format!("/api/v2/servers/{server_id}/"),
                None,
            )
            .await?;
        Ok(v.get("data").cloned().unwrap_or(Value::Null))
    }
}

fn truncate(s: &str, n: usize) -> String {
    // Char-boundary safe: never slice inside a multi-byte character.
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // One-shot fake Crafty HTTP server: captures the request, replies canned JSON.
    async fn serve_once(
        response_body: &'static str,
    ) -> (u16, Arc<Mutex<String>>, tokio::task::JoinHandle<()>) {
        serve_with_status(200, response_body).await
    }

    async fn serve_with_status(
        status: u16,
        response_body: &'static str,
    ) -> (u16, Arc<Mutex<String>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(Mutex::new(String::new()));
        let cap = captured.clone();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            *cap.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let reason = match status {
                200 => "OK",
                403 => "Forbidden",
                404 => "Not Found",
                500 => "Internal Server Error",
                _ => "Status",
            };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        (port, captured, handle)
    }

    /// Write a token file the way production requires it: 0600 on Unix
    /// (CraftyClient::new enforces mode + minimum length, audit L1).
    fn write_token(path: &std::path::Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }

    fn test_client(port: u16, token_path: &std::path::Path) -> CraftyClient {
        let cfg = CraftyConfig {
            base_url: format!("http://127.0.0.1:{port}"),
            token_file: token_path.display().to_string(),
            allow_insecure_tls: false,
            exit_when_unreachable_secs: 0,
        };
        CraftyClient::new(&cfg).unwrap()
    }

    #[test]
    fn token_charset_validated() {
        let dir = std::env::temp_dir().join(format!("fd-crafty-tok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_path = dir.join("token");
        write_token(&token_path, "bad token with spaces");
        let cfg = CraftyConfig {
            base_url: "http://127.0.0.1:9".into(),
            token_file: token_path.display().to_string(),
            allow_insecure_tls: false,
            exit_when_unreachable_secs: 0,
        };
        assert!(CraftyClient::new(&cfg).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncate_is_char_boundary_safe() {
        let s = "é".repeat(400);
        let out = truncate(&s, 300);
        assert_eq!(out.chars().count(), 301); // 300 chars + ellipsis
        assert_eq!(truncate("short", 300), "short");
    }

    #[tokio::test]
    async fn start_server_posts_action_with_bearer() {
        let dir = std::env::temp_dir().join(format!("fd-crafty-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_path = dir.join("token");
        write_token(&token_path, "test-token-123\n");

        let (port, captured, handle) = serve_once(r#"{"status":"ok"}"#).await;
        let client = test_client(port, &token_path);
        client
            .start_server("00000000-0000-4000-8000-000000000001")
            .await
            .unwrap();
        handle.await.unwrap();
        let req = captured.lock().unwrap().clone();
        assert!(
            req.starts_with(
                "POST /api/v2/servers/00000000-0000-4000-8000-000000000001/action/start_server"
            ),
            "req: {req}"
        );
        assert!(
            req.to_lowercase()
                .contains("authorization: bearer test-token-123"),
            "req: {req}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn server_status_parses_list() {
        let dir = std::env::temp_dir().join(format!("fd-crafty-test2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_path = dir.join("token");
        write_token(&token_path, "test-token-123456");
        let body: &'static str = r#"{"status":"ok","data":[{"id":"srv-1","running":true,"version":"26.2","online":3,"max":20},{"id":"srv-2","running":false,"version":"False","online":0,"max":0}]}"#;
        let (port, _cap, handle) = serve_once(body).await;
        let client = test_client(port, &token_path);
        let st = client.server_status("srv-1").await.unwrap().unwrap();
        assert!(st.running);
        assert_eq!(st.version.as_deref(), Some("26.2"));
        assert_eq!((st.online, st.max), (3, 20));
        handle.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn http_error_status_is_typed() {
        let dir = std::env::temp_dir().join(format!("fd-crafty-err-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_path = dir.join("token");
        write_token(&token_path, "test-token-123456");
        let (port, _cap, handle) = serve_with_status(403, r#"{"status":"error"}"#).await;
        let client = test_client(port, &token_path);
        let err = client
            .start_server("00000000-0000-4000-8000-000000000001")
            .await
            .unwrap_err();
        assert_eq!(api_status(&err), Some(403));
        assert!(err.to_string().contains("403"), "{err}");
        handle.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
