//! Loopback admin HTTP API (M5, D-016): dynamic registry operations for the
//! Crafty Config-page handler (M7 proxy) and operator tooling.
//!
//! Hand-rolled HTTP/1.1 (no web framework dependency): one request per
//! connection, bounded header/body sizes, JSON in/out, optional bearer-token
//! auth from a `0600` token file. Never log bodies, headers, or tokens.
//!
//! Routes:
//! - `GET  /health`
//! - `GET  /backends`
//! - `GET  /backends/{id-or-crafty-uuid}`
//! - `POST /backends/{id-or-crafty-uuid}/enable`  `{enabled, auto_shutdown?, idle_timeout_secs?}`
//! - `POST /backends/register`                    `{config: {...BackendConfig}, enabled?}`
//! - `POST /backends/{id-or-crafty-uuid}/unregister`

use crate::config::BackendConfig;
use crate::supervisor::{AdminError, AutoEnrollHints, Supervisor};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnableRequest {
    enabled: bool,
    #[serde(default)]
    auto_shutdown: Option<bool>,
    #[serde(default)]
    idle_timeout_secs: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoRegisterRequest {
    crafty_server_id: String,
    name: String,
    server_dir: String,
    #[serde(default)]
    bind_port_hint: u16,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    auto_shutdown: Option<bool>,
    #[serde(default)]
    idle_timeout_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterRequest {
    config: BackendConfig,
    #[serde(default)]
    enabled: bool,
}

fn token_eq(a: &str, b: &str) -> bool {
    // Constant-time-ish comparison (no early exit on mismatch position).
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    let max = a.len().max(b.len());
    for i in 0..max {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

async fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn respond_json(stream: &mut TcpStream, status: u16, value: &serde_json::Value) {
    respond(stream, status, &value.to_string()).await;
}

async fn respond_error(stream: &mut TcpStream, e: &AdminError) {
    respond_json(
        stream,
        e.status(),
        &serde_json::json!({"error": e.message()}),
    )
    .await;
}

struct Request {
    method: String,
    path: String,
    authorization: Option<String>,
    content_type: Option<String>,
    origin: Option<String>,
    body: Vec<u8>,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    let crlf = find_subslice(buf, b"\r\n\r\n").map(|p| p + 4);
    let lf = find_subslice(buf, b"\n\n").map(|p| p + 2);
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

async fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
            .await
            .context("timed out reading admin request headers")??;
        if n == 0 {
            anyhow::bail!("connection closed before headers complete");
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_HEADER_BYTES {
            anyhow::bail!("request headers too large");
        }
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_text.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut content_length: usize = 0;
    let mut seen_content_length = false;
    let mut chunked = false;
    let mut authorization: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut origin: Option<String> = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match name.as_str() {
                "content-length" => {
                    // Duplicate Content-Length is ambiguous (audit L-O).
                    if seen_content_length {
                        anyhow::bail!("duplicate Content-Length header");
                    }
                    seen_content_length = true;
                    content_length = value.parse().unwrap_or(usize::MAX);
                }
                "transfer-encoding" => {
                    if value.to_ascii_lowercase().contains("chunked") {
                        chunked = true;
                    }
                }
                "authorization" => authorization = Some(value.to_string()),
                "content-type" => content_type = Some(value.to_string()),
                "origin" => origin = Some(value.to_string()),
                _ => {}
            }
        }
    }
    // Chunked bodies are rejected explicitly (audit L-O): treating
    // them as empty (no Content-Length) produced misleading 400s.
    // Our only API caller (the Crafty handler) always sends
    // Content-Length.
    if chunked {
        anyhow::bail!("chunked request bodies not supported by the admin API");
    }
    if content_length > MAX_BODY_BYTES {
        anyhow::bail!("request body too large");
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
            .await
            .context("timed out reading admin request body")??;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Ok(Request {
        method,
        path,
        authorization,
        content_type,
        origin,
        body,
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

async fn handle_conn(mut stream: TcpStream, sup: Arc<Supervisor>, token: Option<Arc<String>>) {
    let req = match read_request(&mut stream).await {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!(error = %e, "admin request read failed");
            respond_json(
                &mut stream,
                400,
                &serde_json::json!({"error": "bad request"}),
            )
            .await;
            return;
        }
    };
    // Mutations are never unauthenticated: a configured bind without a
    // token is a server misconfiguration (config validation also refuses
    // it), surfaced as 500 rather than silently serving open.
    let Some(expected) = &token else {
        respond_json(
            &mut stream,
            500,
            &serde_json::json!({"error": "admin token not configured"}),
        )
        .await;
        return;
    };
    let presented = req
        .authorization
        .as_deref()
        .and_then(|h| {
            h.get(..7)
                .filter(|p| p.eq_ignore_ascii_case("Bearer "))
                .map(|_| h[7..].trim())
        })
        .unwrap_or("");
    if !token_eq(presented, expected) {
        respond_json(
            &mut stream,
            401,
            &serde_json::json!({"error": "unauthorized"}),
        )
        .await;
        return;
    }
    // Browser cross-origin defenses for mutations: browsers always send
    // Origin on POSTs and the Crafty handler (server-side) never does;
    // additionally require an explicit JSON content type so a "simple"
    // text/plain cross-origin POST cannot trigger a mutation.
    if req.method == "POST" {
        if req.origin.is_some() {
            respond_json(
                &mut stream,
                400,
                &serde_json::json!({"error": "cross-origin admin requests are refused"}),
            )
            .await;
            return;
        }
        // Bodyless POSTs (unregister) need no content type; the Origin
        // check above already refuses browser-originated requests.
        let ct_ok = req.body.is_empty()
            || req
                .content_type
                .as_deref()
                .map(|ct| {
                    ct.split(';')
                        .next()
                        .map(|t| t.trim().eq_ignore_ascii_case("application/json"))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
        if !ct_ok {
            respond_json(
                &mut stream,
                400,
                &serde_json::json!({"error": "POST requires Content-Type: application/json"}),
            )
            .await;
            return;
        }
    }
    let path_only = req.path.split('?').next().unwrap_or("");
    let segments: Vec<String> = path_only
        .split('/')
        .filter(|s| !s.is_empty())
        .map(percent_decode)
        .collect();
    let segments_ref: Vec<&str> = segments.iter().map(|s| s.as_str()).collect();
    let method = req.method.as_str();
    let result: Result<(u16, serde_json::Value), AdminError> = async {
        match (method, segments_ref.as_slice()) {
            ("GET", ["health"]) => Ok((
                200,
                serde_json::json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")}),
            )),
            ("GET", ["backends"]) => {
                let list = sup.list_statuses().await;
                Ok((
                    200,
                    serde_json::json!({"backends": serde_json::to_value(list).unwrap()}),
                ))
            }
            ("GET", ["backends", key]) => {
                let st = sup.status(key).await?;
                Ok((200, serde_json::to_value(st).unwrap()))
            }
            ("POST", ["backends", "register"]) => {
                let body: RegisterRequest = serde_json::from_slice(&req.body)
                    .map_err(|e| AdminError::Invalid(format!("invalid register body: {e}")))?;
                let st = sup.register(body.config, body.enabled).await?;
                Ok((201, serde_json::to_value(st).unwrap()))
            }
            ("POST", ["backends", "auto-register"]) => {
                let body: AutoRegisterRequest = serde_json::from_slice(&req.body)
                    .map_err(|e| AdminError::Invalid(format!("invalid auto-register body: {e}")))?;
                let st = sup
                    .auto_register(
                        AutoEnrollHints {
                            crafty_server_id: body.crafty_server_id,
                            name: body.name,
                            server_dir: body.server_dir,
                            bind_port_hint: body.bind_port_hint,
                            auto_shutdown: body.auto_shutdown,
                            idle_timeout_secs: body.idle_timeout_secs,
                        },
                        body.enabled,
                    )
                    .await?;
                Ok((201, serde_json::to_value(st).unwrap()))
            }
            ("POST", ["backends", key, "enable"]) => {
                let body: EnableRequest = serde_json::from_slice(&req.body)
                    .map_err(|e| AdminError::Invalid(format!("invalid enable body: {e}")))?;
                let st = sup
                    .set_enabled(
                        key,
                        body.enabled,
                        body.auto_shutdown,
                        body.idle_timeout_secs,
                    )
                    .await?;
                Ok((200, serde_json::to_value(st).unwrap()))
            }
            ("POST", ["backends", key, "unregister"]) => {
                let st = sup.unregister(key).await?;
                Ok((200, serde_json::to_value(st).unwrap()))
            }
            _ => {
                let known = matches!(
                    segments_ref.as_slice(),
                    ["health"] | ["backends"] | ["backends", _] | ["backends", _, _]
                );
                Err(if known {
                    AdminError::MethodNotAllowed(format!("method {method} not allowed here"))
                } else {
                    AdminError::NotFound("no such route".into())
                })
            }
        }
    }
    .await;
    match result {
        Ok((status, value)) => {
            tracing::debug!(method = %req.method, path = %req.path, status, "admin request");
            respond_json(&mut stream, status, &value).await;
        }
        Err(e) => {
            tracing::debug!(method = %req.method, path = %req.path, status = e.status(), error = %e.message(), "admin request failed");
            respond_error(&mut stream, &e).await;
        }
    }
}

pub async fn run_admin(
    sup: Arc<Supervisor>,
    bind: IpAddr,
    port: u16,
    token: Option<String>,
) -> Result<()> {
    let listener = TcpListener::bind((bind, port))
        .await
        .with_context(|| format!("binding admin API on {bind}:{port}"))?;
    tracing::info!(bind = %bind, port, auth = token.is_some(), "admin API listening");
    let token = token.map(Arc::new);
    let permits = Arc::new(tokio::sync::Semaphore::new(16));
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                // Transient accept errors (e.g. EMFILE) must not kill the
                // admin API permanently; back off and keep serving.
                tracing::error!(error = %e, "admin accept failed; backing off");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let permit = match permits.clone().try_acquire_owned() {
            Ok(p) => p,
            Err(_) => {
                tracing::warn!("admin connection cap reached, dropping connection");
                continue;
            }
        };
        let sup2 = sup.clone();
        let tok = token.clone();
        tokio::spawn(async move {
            let _permit = permit;
            // Total request deadline (not per-read), so slow-drip clients
            // cannot pin a connection indefinitely.
            let _ =
                tokio::time::timeout(Duration::from_secs(10), handle_conn(stream, sup2, tok)).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CraftyConfig, EnrollConfig, LimitsConfig};
    use crate::crafty::CraftyClient;
    use crate::registry::Registry;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::Semaphore;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        drop(l);
        p
    }

    fn backend_cfg(
        id: &str,
        public: u16,
        local: u16,
        server_dir: &std::path::Path,
    ) -> BackendConfig {
        BackendConfig {
            id: id.into(),
            name: "T".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: public,
            local_port: local,
            transfer_host: "127.0.0.1".into(),
            server_dir: server_dir.display().to_string(),
            loopback_bind: true,
            bind_port: 0,
            public_udp_port: 0,
            local_udp_port: 0,
            public_bind: None,
            protocol_version: Some(776),
            server_version_name: Some("26.2".into()),
            max_players: 20,
            motd: None,
            wake_timeout_secs: 300,
            idle_timeout_secs: 300,
            auto_shutdown: true,
        }
    }

    async fn http(port: u16, req: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    fn status_of(resp: &str) -> u16 {
        resp.split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn admin_register_enable_disable_cycle_with_token() {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("fd-admin-test-{}-{}", std::process::id(), n));
        let server_dir = base.join("server");
        let state_dir = base.join("state");
        std::fs::create_dir_all(&server_dir).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(
            server_dir.join("server.properties"),
            "server-ip=0.0.0.0\nserver-port=1\nmotd=x\n",
        )
        .unwrap();
        let token_file = base.join("token");
        std::fs::write(&token_file, "test-token-123456").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600));
        }
        let crafty = Arc::new(
            CraftyClient::new(&CraftyConfig {
                base_url: "http://127.0.0.1:9".into(),
                token_file: token_file.display().to_string(),
                allow_insecure_tls: false,
                exit_when_unreachable_secs: 0,
            })
            .unwrap(),
        );
        let state_path = base.join("frontdoor-state.json");
        crate::registry::Registry::empty()
            .save_atomic(&state_path)
            .unwrap();
        let sup = Supervisor::new(
            Registry::empty(),
            crafty,
            LimitsConfig::default(),
            Arc::new(Semaphore::new(100)),
            state_path.clone(),
            state_dir.clone(),
            EnrollConfig {
                enabled: true,
                ..Default::default()
            },
        );
        let public = free_port();
        let mut local = free_port();
        while local == public {
            local = free_port();
        }
        let admin_port = free_port();
        let sup2 = sup.clone();
        let admin_task = tokio::spawn(async move {
            run_admin(
                sup2,
                "127.0.0.1".parse().unwrap(),
                admin_port,
                Some("sekret".into()),
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;

        // No/wrong token -> 401.
        let r = http(admin_port, "GET /backends HTTP/1.1\r\nhost: x\r\n\r\n").await;
        assert_eq!(status_of(&r), 401, "{r}");
        let r = http(
            admin_port,
            "GET /backends HTTP/1.1\r\nhost: x\r\nauthorization: Bearer wrong\r\n\r\n",
        )
        .await;
        assert_eq!(status_of(&r), 401, "{r}");

        // Browser cross-origin defenses on mutations.
        let evil_body = "{}";
        let r = http(
            admin_port,
            &format!(
                "POST /backends/t1/enable HTTP/1.1\r\nhost: x\r\nauthorization: Bearer sekret\r\norigin: https://evil.example\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{evil_body}",
                evil_body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 400, "Origin POST refused: {r}");
        let r = http(
            admin_port,
            &format!(
                "POST /backends/t1/enable HTTP/1.1\r\nhost: x\r\nauthorization: Bearer sekret\r\ncontent-type: text/plain\r\ncontent-length: {}\r\n\r\n{evil_body}",
                evil_body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 400, "non-JSON POST refused: {r}");
        // Wrong method on a known route -> 405.
        let r = http(
            admin_port,
            "DELETE /backends HTTP/1.1\r\nhost: x\r\nauthorization: Bearer sekret\r\n\r\n",
        )
        .await;
        assert_eq!(status_of(&r), 405, "{r}");

        let auth = "authorization: Bearer sekret\r\n";
        let cfg_json = serde_json::to_value(backend_cfg("t1", public, local, &server_dir))
            .unwrap()
            .to_string();
        let body = format!(r#"{{"config":{cfg_json},"enabled":true}}"#);
        let r = http(
            admin_port,
            &format!(
                "POST /backends/register HTTP/1.1\r\nhost: x\r\n{auth}content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 201, "{r}");
        assert!(r.contains("\"listening\":true"), "{r}");

        // Properties journal applied desired values.
        let props = std::fs::read_to_string(server_dir.join("server.properties")).unwrap();
        assert!(props.contains("server-ip=127.0.0.1"), "{props}");
        assert!(props.contains(&format!("server-port={local}")), "{props}");
        assert!(props.contains("accepts-transfers=true"), "{props}");

        // Public port accepts connections while enabled.
        assert!(TcpStream::connect(("127.0.0.1", public)).await.is_ok());

        // Live idle-settings change on a listening backend: listener is
        // restarted onto a fresh handle carrying the new values.
        let live_body = r#"{"enabled":true,"auto_shutdown":false,"idle_timeout_secs":42}"#;
        let r = http(
            admin_port,
            &format!(
                "POST /backends/t1/enable HTTP/1.1\r\nhost: x\r\n{auth}content-type: application/json\r\ncontent-length: {}\r\n\r\n{live_body}",
                live_body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 200, "{r}");
        assert!(r.contains("\"listening\":true"), "{r}");
        assert!(r.contains("\"auto_shutdown\":false"), "{r}");
        assert!(r.contains("\"idle_timeout_secs\":42"), "{r}");
        assert!(TcpStream::connect(("127.0.0.1", public)).await.is_ok());

        // Duplicate register -> 409.
        let r = http(
            admin_port,
            &format!(
                "POST /backends/register HTTP/1.1\r\nhost: x\r\n{auth}content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 409, "{r}");

        // Disable by Crafty UUID: listener stops, properties restored.
        let uuid_body = r#"{"enabled":false,"auto_shutdown":false,"idle_timeout_secs":42}"#;
        let r = http(
            admin_port,
            &format!(
                "POST /backends/00000000-0000-4000-8000-000000000001/enable HTTP/1.1\r\nhost: x\r\n{auth}content-type: application/json\r\ncontent-length: {}\r\n\r\n{uuid_body}",
                uuid_body.len()
            ),
        )
        .await;
        assert_eq!(status_of(&r), 200, "{r}");
        assert!(r.contains("\"enabled\":false"), "{r}");
        assert!(r.contains("\"idle_timeout_secs\":42"), "{r}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect(("127.0.0.1", public)).await.is_err());
        let props = std::fs::read_to_string(server_dir.join("server.properties")).unwrap();
        assert!(props.contains("server-ip=0.0.0.0"), "{props}");
        assert!(props.contains("server-port=1"), "{props}");
        assert!(!props.contains("accepts-transfers"), "{props}");

        // Unknown backend -> 404; unknown route -> 404.
        let r = http(
            admin_port,
            &format!("GET /backends/nope HTTP/1.1\r\nhost: x\r\n{auth}\r\n"),
        )
        .await;
        assert_eq!(status_of(&r), 404, "{r}");
        let r = http(
            admin_port,
            &format!("GET /whatever HTTP/1.1\r\nhost: x\r\n{auth}\r\n"),
        )
        .await;
        assert_eq!(status_of(&r), 404, "{r}");

        // Registry persisted: disabled, idle 42 retained.
        let reg = Registry::load(&state_path).unwrap();
        let e = &reg.backends["t1"];
        assert!(!e.enabled && e.idle_timeout_secs == 42 && !e.auto_shutdown);

        // Bodyless unregister POST (no Content-Type) still works and the
        // returned status reflects the unregistered end state.
        let r = http(
            admin_port,
            &format!("POST /backends/t1/unregister HTTP/1.1\r\nhost: x\r\n{auth}\r\n"),
        )
        .await;
        assert_eq!(status_of(&r), 200, "{r}");
        assert!(r.contains("\"lifecycle\":\"unregistered\""), "{r}");
        assert!(r.contains("\"listening\":false"), "{r}");
        let r = http(
            admin_port,
            &format!("GET /backends/t1 HTTP/1.1\r\nhost: x\r\n{auth}\r\n"),
        )
        .await;
        assert_eq!(status_of(&r), 404, "{r}");

        admin_task.abort();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn auto_register_allocates_in_loopback_and_docker_modes() {
        async fn setup(enroll: EnrollConfig, tag: &str) -> (std::path::PathBuf, Arc<Supervisor>) {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir().join(format!(
                "fd-autoreg-{}-{}-{}",
                std::process::id(),
                tag,
                n
            ));
            let server_dir = base.join("server");
            let state_dir = base.join("state");
            std::fs::create_dir_all(&server_dir).unwrap();
            std::fs::create_dir_all(&state_dir).unwrap();
            std::fs::write(
                server_dir.join("server.properties"),
                "server-ip=0.0.0.0\nserver-port=1\n",
            )
            .unwrap();
            let token_file = base.join("token");
            std::fs::write(&token_file, "test-token-123456").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ =
                    std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600));
            }
            let crafty = Arc::new(
                CraftyClient::new(&CraftyConfig {
                    base_url: "http://127.0.0.1:9".into(),
                    token_file: token_file.display().to_string(),
                    allow_insecure_tls: false,
                    exit_when_unreachable_secs: 0,
                })
                .unwrap(),
            );
            let sup = Supervisor::new(
                Registry::empty(),
                crafty,
                LimitsConfig::default(),
                Arc::new(Semaphore::new(100)),
                base.join("state.json"),
                state_dir,
                enroll,
            );
            (base, sup)
        }
        fn hints(server_dir: &std::path::Path, bind_hint: u16) -> AutoEnrollHints {
            AutoEnrollHints {
                crafty_server_id: "00000000-0000-4000-8000-000000000009".into(),
                name: "T9".into(),
                server_dir: server_dir.display().to_string(),
                bind_port_hint: bind_hint,
                auto_shutdown: None,
                idle_timeout_secs: None,
            }
        }

        // Loopback mode: public allocated from base, bind/local from hint.
        let public_base = free_port();
        let bind_hint = free_port();
        let (base, sup) = setup(
            EnrollConfig {
                enabled: true,
                loopback_bind: true,
                public_port_base: public_base,
                ..Default::default()
            },
            "loop",
        )
        .await;
        let st = sup
            .auto_register(hints(&base.join("server"), bind_hint), true)
            .await
            .unwrap();
        assert_eq!(st.public_port, public_base);
        assert_eq!(st.local_port, bind_hint);
        assert_eq!(st.bind_port, bind_hint);
        assert!(st.listening && st.registered_via_admin);
        let props = std::fs::read_to_string(base.join("server").join("server.properties")).unwrap();
        assert!(
            props.contains(&format!("server-port={bind_hint}")),
            "{props}"
        );
        // Idempotent: same Crafty UUID again returns the same backend.
        let st2 = sup
            .auto_register(hints(&base.join("server"), bind_hint), true)
            .await
            .unwrap();
        assert_eq!(st2.id, st.id);
        sup.unregister(&st.id).await.unwrap();
        let _ = std::fs::remove_dir_all(&base);

        // Docker mode: bind/local allocated from bind base (hint ignored).
        let public_base2 = free_port();
        let bind_base2 = free_port();
        let (base2, sup2) = setup(
            EnrollConfig {
                enabled: true,
                loopback_bind: false,
                public_port_base: public_base2,
                bind_port_base: bind_base2,
                ..Default::default()
            },
            "docker",
        )
        .await;
        let st = sup2
            .auto_register(hints(&base2.join("server"), 25565), true)
            .await
            .unwrap();
        assert_eq!(st.public_port, public_base2);
        assert_eq!(st.local_port, bind_base2);
        assert_eq!(st.bind_port, bind_base2);
        assert!(!st.loopback_bind);
        sup2.unregister(&st.id).await.unwrap();
        let _ = std::fs::remove_dir_all(&base2);

        // Disabled enroll config refuses.
        let (_base3, sup3) = setup(EnrollConfig::default(), "off").await;
        let dir3 = _base3.join("server");
        assert!(sup3.auto_register(hints(&dir3, 25565), true).await.is_err());
        let _ = std::fs::remove_dir_all(&_base3);
    }
}
