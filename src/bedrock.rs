//! Bedrock support — slice 1: server-list status across both transports.
//!
//! Era split (wiki "Bedrock Edition protocol"/"NetherNet", 2026-12-14):
//! ≤26.59 BDS speaks RakNet over UDP (Unconnected Ping 0x01 → Pong 0x1c);
//! 26.50+ defaults to NetherNet (WebRTC) with HTTP signaling on TCP
//! (`GET /v1/join` → JSON server info; SDP exchange at `POST /v1/join/{id}`);
//! 26.60+ deprecated RakNet entirely. Front Door auto-detects per backend
//! (HTTP probe first, UDP fallback) and serves both status styles on the
//! same public port number. Wake triggers on connection attempts in
//! either transport; gameplay relays (RakNet session proxy / WebRTC SDP+ICE
//! relay) are later slices. All reads are bounded; payloads are capped.

use anyhow::{Context, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{oneshot, watch};

use crate::backend::BackendHandle;

/// RakNet offline magic (both ping and pong carry it at offset 9 / 17).
pub const RAKNET_MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];
pub const ID_UNCONNECTED_PING: u8 = 0x01;
/// Wiki RakNet: 0x02 = ping that asks for a response only when the
/// server is accepting new connections (Front Door always accepts —
/// it wakes the backend — so it answers both variants identically).
pub const ID_UNCONNECTED_PING_ACCEPT_ONLY: u8 = 0x02;
pub const ID_UNCONNECTED_PONG: u8 = 0x1c;
pub const ID_OPEN_CONNECTION_REQUEST_1: u8 = 0x05;

#[derive(Debug, Clone, PartialEq)]
pub struct BedrockStatus {
    pub server_name: String,
    pub protocol: i32,
    pub version: String,
    pub online: u32,
    pub max: u32,
    /// Backend's own gamemode text (MOTD field 7, e.g. "Survival").
    pub gamemode: String,
    /// Backend's own server UID (MOTD field 6, opaque numeric string).
    pub server_uid: String,
    /// Backend's world/level name (NetherNet JSON `level`; empty for
    /// RakNet pongs, which carry no level field).
    pub level: String,
}

pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Parse an Unconnected Ping: [0x01|0x02][timestamp i64 BE][magic 16]
/// [guid i64 BE]. Returns the client timestamp to echo in the Pong.
pub fn parse_unconnected_ping(data: &[u8]) -> Option<i64> {
    if data.len() < 33
        || (data[0] != ID_UNCONNECTED_PING && data[0] != ID_UNCONNECTED_PING_ACCEPT_ONLY)
    {
        return None;
    }
    if data[9..25] != RAKNET_MAGIC {
        return None;
    }
    let b: [u8; 8] = data[1..9].try_into().ok()?;
    Some(i64::from_be_bytes(b))
}

/// Build an Unconnected Pong:
/// [0x1c][timestamp i64 BE][server guid i64 BE][magic 16][MOTD: u16 BE len + UTF-8].
pub fn build_unconnected_pong(timestamp: i64, server_guid: u64, motd: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(35 + motd.len());
    out.push(ID_UNCONNECTED_PONG);
    out.extend_from_slice(&timestamp.to_be_bytes());
    out.extend_from_slice(&server_guid.to_be_bytes());
    out.extend_from_slice(&RAKNET_MAGIC);
    // Truncate on a UTF-8 char boundary: a mid-char cut would emit an
    // invalid MOTD to the client (2026-12-21 audit H-2).
    let mut end = motd.len().min(u16::MAX as usize);
    while !motd.is_char_boundary(end) {
        end -= 1;
    }
    out.extend_from_slice(&(end as u16).to_be_bytes());
    out.extend_from_slice(&motd.as_bytes()[..end]);
    out
}

/// Parse the MOTD string from a pong:
/// `MCPE;<name>;<protocol>;<version>;<online>;<max>;<uid>;<gamemode>;...`
pub fn parse_pong_motd(motd: &str) -> Option<BedrockStatus> {
    let parts: Vec<&str> = motd.split(';').collect();
    if parts.len() < 6 || parts[0] != "MCPE" {
        return None;
    }
    Some(BedrockStatus {
        server_name: parts[1].to_string(),
        protocol: parts[2].parse().unwrap_or(-1),
        version: parts[3].to_string(),
        online: parts[4].trim().parse().unwrap_or(0),
        max: parts[5].trim().parse().unwrap_or(0),
        server_uid: parts.get(6).unwrap_or(&"").to_string(),
        gamemode: parts
            .get(7)
            .filter(|s| !s.is_empty())
            .unwrap_or(&"Survival")
            .to_string(),
        level: String::new(), // RakNet pong carries no level field
    })
}

/// Build a MOTD string in BDS pong format.
#[allow(clippy::too_many_arguments)]
pub fn build_motd(
    name: &str,
    protocol: i32,
    version: &str,
    online: u32,
    max: u32,
    server_uid: &str,
    gamemode: &str,
    port: u16,
) -> String {
    // Audit L-D: fields are `;`-separated — a `;` (or control char) in
    // a backend/config-supplied string would shift every later field.
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c == ';' || c.is_control() { ' ' } else { c })
            .collect()
    };
    let name = clean(name);
    let version = clean(version);
    let server_uid = clean(server_uid);
    let gamemode = clean(gamemode);
    format!(
        "MCPE;{name};{protocol};{version};{online};{max};{server_uid};{gamemode};0;{port};{port};"
    )
}

/// Stable per-backend server GUID (FNV-1a over id + Crafty UUID).
pub fn server_guid_for(id: &str, crafty_server_id: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.bytes().chain(crafty_server_id.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Parse a full Unconnected Pong payload into a BedrockStatus.
fn parse_pong(data: &[u8]) -> Option<BedrockStatus> {
    // [id][ts 8][guid 8][magic 16][len u16][motd]
    if data.len() < 35 || data[0] != ID_UNCONNECTED_PONG {
        return None;
    }
    if data[17..33] != RAKNET_MAGIC {
        return None;
    }
    let len = u16::from_be_bytes([data[33], data[34]]) as usize;
    let end = (35 + len).min(data.len());
    let motd = std::str::from_utf8(&data[35..end]).ok()?;
    parse_pong_motd(motd)
}

/// Ping a Bedrock backend's Unconnected Ping endpoint (1s timeout).
pub async fn ping_bedrock(host: &str, port: u16) -> Option<BedrockStatus> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect((host, port)).await.ok()?;
    let mut pkt = Vec::with_capacity(33);
    pkt.push(ID_UNCONNECTED_PING);
    pkt.extend_from_slice(&now_millis().to_be_bytes());
    pkt.extend_from_slice(&RAKNET_MAGIC);
    pkt.extend_from_slice(&(std::process::id() as u64).to_be_bytes());
    sock.send(&pkt).await.ok()?;
    let mut buf = [0u8; 2048];
    let n = tokio::time::timeout(Duration::from_secs(1), sock.recv(&mut buf))
        .await
        .ok()?
        .ok()?;
    parse_pong(&buf[..n])
}

/// Raw NetherNet capability exchange: `GET /v1/join` against the BDS HTTP
/// signaling listener. Returns (body, content-type-is-JSON) on any 2xx
/// (the wiki: "A successful response has a 2xx status, an application/json
/// content type, and a JSON object with server information").
async fn nethernet_join_http(host: &str, port: u16) -> Option<(String, bool)> {
    if port == 0 {
        return None;
    }
    let mut stream = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect((host, port)))
        .await
        .ok()?
        .ok()?;
    let _ = stream.set_nodelay(true);
    let req = format!(
        "GET /v1/join HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.ok()?;
    let mut buf = Vec::new();
    let read = tokio::time::timeout(
        Duration::from_secs(2),
        stream.take(65536).read_to_end(&mut buf),
    )
    .await;
    match read {
        Ok(Ok(_)) => {}
        _ => return None,
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    if !text.starts_with("HTTP/1.1 2") && !text.starts_with("HTTP/1.0 2") {
        return None;
    }
    let (head, body) = text.split_once("\r\n\r\n")?;
    let json_ct = head
        .to_ascii_lowercase()
        .contains("content-type: application/json");
    Some((body.to_string(), json_ct))
}

/// Capability-only NetherNet check: true when the signaling listener answers
/// 2xx with a JSON content type, even if the body is empty. BDS >=26.71
/// answers `GET /v1/join` with `200 application/json` and NO body (the wiki
/// documents a server-info JSON object), so liveness must not depend on the
/// body alone. Never used for discovery commits.
pub async fn nethernet_capability_ok(host: &str, port: u16) -> bool {
    matches!(nethernet_join_http(host, port).await, Some((_, true)))
}

/// HTTP capability check against a NetherNet-era BDS (26.50+):
/// `GET /v1/join` returns JSON server information. Returns the raw JSON
/// body plus parsed status. >=26.60 BDS binds TCP (HTTP signaling);
/// older RakNet BDS has no HTTP listener (connect fails fast -> None).
pub async fn ping_nethernet_raw(host: &str, port: u16) -> Option<(String, BedrockStatus)> {
    let (body, _) = nethernet_join_http(host, port).await?;
    let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let get_str = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let get_num = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
    let gamemode = match get_num("gameType") {
        1 => "Creative",
        2 => "Adventure",
        _ => "Survival",
    };
    let st = BedrockStatus {
        server_name: get_str("name"),
        protocol: i32::try_from(get_num("protocol")).unwrap_or(-1),
        version: get_str("version"),
        online: u32::try_from(get_num("players")).unwrap_or(0),
        max: u32::try_from(get_num("maxPlayers")).unwrap_or(0),
        gamemode: gamemode.to_string(),
        server_uid: String::new(),
        level: get_str("level"),
    };
    if st.protocol <= 0 && st.server_name.is_empty() {
        return None;
    }
    Some((body.trim().to_string(), st))
}

/// Ping a NetherNet BDS over HTTP signaling (status only).
pub async fn ping_nethernet(host: &str, port: u16) -> Option<BedrockStatus> {
    ping_nethernet_raw(host, port).await.map(|(_, st)| st)
}

/// Build the sleeping `GET /v1/join` JSON (NetherNet status shape).
/// Level falls back to "world" when the backend's level is unknown.
pub fn sleeping_join_json(
    name: &str,
    protocol: i32,
    version: &str,
    max_players: u32,
    game_type: u64,
    level: &str,
) -> String {
    serde_json::json!({
        "name": name,
        "protocol": protocol,
        "version": version,
        "level": if level.is_empty() { "world" } else { level },
        "players": 0,
        "maxPlayers": max_players,
        "gameType": game_type,
    })
    .to_string()
}

/// Map a gamemode name to the NetherNet JSON gameType number
/// (0 Survival / 1 Creative / 2 Adventure; unknown = Survival).
pub fn gamemode_to_game_type(gamemode: &str) -> u64 {
    match gamemode {
        "Creative" => 1,
        "Adventure" => 2,
        _ => 0,
    }
}

async fn http_respond(stream: &mut TcpStream, code: u16, reason: &str, ctype: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

/// Minimal HTTP exchange for signaling proxying: send raw request,
/// read the full (bounded) response, return (status, body).
async fn http_exchange(host: &str, port: u16, request: &[u8]) -> Option<(u16, Vec<u8>)> {
    let mut stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect((host, port)))
        .await
        .ok()?
        .ok()?;
    let _ = stream.set_nodelay(true);
    stream.write_all(request).await.ok()?;
    let mut buf = Vec::new();
    let read = tokio::time::timeout(
        Duration::from_secs(10),
        stream.take(262144).read_to_end(&mut buf),
    )
    .await;
    match read {
        Ok(Ok(_)) => {}
        _ => return None,
    }
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())?;
    let body_bytes = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body.as_bytes())
    } else {
        body.as_bytes().to_vec()
    };
    Some((status, body_bytes))
}

/// Decode HTTP chunked transfer encoding (BDS signaling responses use it
/// for SDP answers). Malformed tails stop decoding at the last good chunk.
pub fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let Some(eol) = data[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = String::from_utf8_lossy(&data[pos..pos + eol]);
        let size_str = size_str.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(size_str, 16) else {
            break;
        };
        pos += eol + 2;
        if size == 0 {
            break;
        }
        let Some(end) = pos.checked_add(size) else {
            break;
        };
        let end = end.min(data.len());
        out.extend_from_slice(&data[pos..end]);
        pos = end.saturating_add(2); // skip trailing CRLF after chunk data
    }
    out
}

fn content_length(head: &str) -> usize {
    for line in head.lines().skip(1) {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            return v.trim().parse().unwrap_or(0);
        }
    }
    0
}

/// Collect IPv4 host ICE candidates (ip, port) from an SDP blob, deduped.
pub fn collect_host_candidates(sdp: &str) -> Vec<std::net::SocketAddr> {
    let mut out: Vec<std::net::SocketAddr> = Vec::new();
    for line in sdp.lines() {
        let Some(rest) = line.strip_prefix("a=candidate:") else {
            continue;
        };
        let f: Vec<&str> = rest.split_whitespace().collect();
        // foundation component proto priority ip port typ ...
        if f.len() >= 8 && f[7] == "host" {
            if let Ok(ip) = f[4].parse::<std::net::Ipv4Addr>() {
                if let Ok(port) = f[5].parse::<u16>() {
                    let addr = std::net::SocketAddr::from((ip, port));
                    if !out.contains(&addr) {
                        out.push(addr);
                    }
                }
            }
        }
    }
    out
}

/// Rewrite an SDP answer so host ICE candidates point at Front Door UDP
/// relays instead of the backend's own (unreachable) addresses.
/// `mapping` maps original candidate addr -> relay port. IPv6 host
/// candidates and `c=IN IP6` lines are dropped (relay is IPv4).
/// Identity/fingerprint lines are untouched: DTLS stays end-to-end.
pub fn rewrite_answer_sdp(
    sdp: &str,
    relay_ip: &str,
    mapping: &[(std::net::SocketAddr, u16)],
) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    for line in sdp.lines() {
        if let Some(rest) = line.strip_prefix("a=candidate:") {
            let mut f: Vec<String> = rest.split_whitespace().map(|s| s.to_string()).collect();
            if f.len() >= 8 && f[7] == "host" {
                if let Ok(ip) = f[4].parse::<std::net::Ipv4Addr>() {
                    if let Ok(port) = f[5].parse::<u16>() {
                        let addr = std::net::SocketAddr::from((ip, port));
                        if let Some((_, relay_port)) = mapping.iter().find(|(a, _)| *a == addr) {
                            f[4] = relay_ip.to_string();
                            f[5] = relay_port.to_string();
                            out_lines.push(format!("a=candidate:{}", f.join(" ")));
                            continue;
                        }
                        out_lines.push(line.to_string());
                        continue;
                    }
                }
                // IPv6 (or unmapped) host candidate: drop.
                continue;
            }
            out_lines.push(line.to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("c=") {
            let mut f: Vec<&str> = rest.split_whitespace().collect();
            // Only touch c= when at least one candidate got a relay:
            // otherwise it would point at an address with nothing
            // listening (2026-12-21 audit F5).
            if !mapping.is_empty() {
                if f.len() >= 3 && f[0] == "IN" && f[1] == "IP4" {
                    f[2] = relay_ip;
                    out_lines.push(format!("c={}", f.join(" ")));
                    continue;
                }
                if f.len() >= 2 && f[1] == "IP6" {
                    continue;
                }
            }
            out_lines.push(line.to_string());
            continue;
        }
        out_lines.push(line.to_string());
    }
    let mut out = out_lines.join("\r\n");
    out.push_str("\r\n");
    out
}

/// Spawn a UDP media relay: binds an ephemeral port, forwards packets
/// between the (learned) client address and the backend candidate.
/// Ends after `idle` without traffic. Returns the relay address.
pub async fn spawn_udp_relay(
    backend_addr: std::net::SocketAddr,
    guard: Option<crate::backend::ActiveGuard>,
    idle: Duration,
    bind_ip: std::net::IpAddr,
) -> std::io::Result<std::net::SocketAddr> {
    // Bind in the same address family we advertise, so an IPv6 public bind
    // never advertises an IPv6 relay address backed by an IPv4 socket
    // (2026-12-21 audit F6). Mapped IPv4-in-IPv6 addresses are normalized
    // to plain IPv4 first.
    let bind_ip = match bind_ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        other => other,
    };
    let sock = std::sync::Arc::new(UdpSocket::bind(std::net::SocketAddr::new(bind_ip, 0)).await?);
    let local = sock.local_addr()?;
    let s = sock.clone();
    tokio::spawn(async move {
        let _guard = guard;
        let mut client_addr: Option<std::net::SocketAddr> = None;
        let mut buf = [0u8; 2048];
        loop {
            let received = tokio::time::timeout(idle, s.recv_from(&mut buf)).await;
            let (n, src) = match received {
                Ok(Ok(v)) => v,
                _ => break,
            };
            if src == backend_addr {
                if let Some(c) = client_addr {
                    let _ = s.send_to(&buf[..n], c).await;
                }
            } else {
                client_addr = Some(src);
                let _ = s.send_to(&buf[..n], backend_addr).await;
            }
        }
    });
    Ok(local)
}

/// One NetherNet HTTP signaling connection.
async fn handle_nethernet_http(mut stream: TcpStream, backend: Arc<BackendHandle>) {
    // Read headers (bounded), keeping any body bytes already received.
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk)).await {
            Ok(Ok(0)) => return,
            Ok(Ok(n)) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 16384 {
                    http_respond(
                        &mut stream,
                        431,
                        "Request Header Fields Too Large",
                        "text/plain",
                        "",
                    )
                    .await;
                    return;
                }
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            }
            _ => return,
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut parts = head.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let path_only = path.split('?').next().unwrap_or(&path).to_string();
    match (method.as_str(), path_only.as_str()) {
        ("GET", "/v1/join") => {
            // Wrong-server guardrail: a foreign server squatting on the
            // local port must not be proxied as this backend's identity —
            // fall through to the sleeping response instead. (Probe first:
            // Crafty saying "stopped" alone is the normal asleep case.)
            let probed = backend.probe_nethernet_raw().await;
            let foreign = probed.is_some() && backend.crafty_running().await == Some(false);
            let live = if foreign { None } else { probed };
            if let Some((raw, _st)) = live {
                // Live: the backend's own server information, verbatim.
                http_respond(&mut stream, 200, "OK", "application/json", &raw).await;
            } else {
                if foreign {
                    tracing::error!(backend = %backend.cfg.id, "{}", backend.port_conflict_msg());
                }
                // Asleep: wake in background + sleeping info (players 0).
                let _wake = backend.ensure_waking();
                let (name, protocol, version, max, level, gamemode, _uid) =
                    backend.bedrock_sleeping_identity().await;
                let body = sleeping_join_json(
                    &name,
                    protocol,
                    &version,
                    max,
                    crate::bedrock::gamemode_to_game_type(&gamemode),
                    &level,
                );
                http_respond(&mut stream, 200, "OK", "application/json", &body).await;
            }
        }
        ("POST", p) if p.starts_with("/v1/join/") => {
            // Read SDP offer body (bounded).
            let clen = content_length(&head);
            if clen > 65536 {
                http_respond(&mut stream, 413, "Payload Too Large", "text/plain", "").await;
                return;
            }
            let mut body: Vec<u8> = buf[header_end..].to_vec();
            while body.len() < clen {
                match tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => body.extend_from_slice(&chunk[..n]),
                    _ => {
                        http_respond(&mut stream, 408, "Request Timeout", "text/plain", "").await;
                        return;
                    }
                }
            }
            body.truncate(clen);
            // Backend must be live; otherwise wake + 503 (client retries later).
            let probed = backend.probe_nethernet_raw().await;
            if probed.is_none() {
                let _wake = backend.ensure_waking();
                http_respond(
                    &mut stream,
                    503,
                    "Service Unavailable",
                    "text/plain",
                    "Server is starting; please retry in a minute",
                )
                .await;
                return;
            }
            // Wrong-server guardrail: never relay a join into a foreign
            // process squatting on this backend's port. Crafty's running
            // flag can lag seconds behind a just-started backend (seen
            // live: BDS answering while Crafty still said stopped), so
            // re-check for a short grace window before refusing.
            let mut guardrail_deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match backend.crafty_running_fresh().await {
                    Some(false) if Instant::now() < guardrail_deadline => {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    Some(false) => {
                        let msg = backend.port_conflict_msg();
                        tracing::error!(backend = %backend.cfg.id, "{msg}");
                        http_respond(&mut stream, 503, "Service Unavailable", "text/plain", &msg)
                            .await;
                        return;
                    }
                    _ => break,
                }
                let _ = &mut guardrail_deadline;
            }
            // Guardrail passed (or Crafty unknown): commit discovery now
            // (audit M2 — probe_nethernet_raw withholds the commit while
            // Crafty reports stopped, e.g. during the start lag above).
            if let Some((_, st)) = &probed {
                backend.commit_bedrock_discovery(st);
            }
            // Forward the SDP offer to the backend signaling endpoint.
            // Normalize IPv4-mapped IPv6 (::ffff:a.b.c.d, what a dual-stack
            // listener reports for IPv4 clients) back to IPv4: the SDP
            // candidate/c= fields are IPv4 and the relay must bind IPv4.
            let relay_ip = match stream.local_addr().map(|a| a.ip()) {
                Ok(std::net::IpAddr::V6(v6)) => v6
                    .to_ipv4_mapped()
                    .map(|v4| v4.to_string())
                    .unwrap_or_else(|| v6.to_string()),
                Ok(ip) => ip.to_string(),
                Err(_) => "127.0.0.1".to_string(),
            };
            let mut req = format!(
                "POST {p} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                backend.cfg.effective_local_udp_port(),
                body.len()
            )
            .into_bytes();
            req.extend_from_slice(&body);
            let Some((status, resp_body)) =
                http_exchange("127.0.0.1", backend.cfg.effective_local_udp_port(), &req).await
            else {
                http_respond(
                    &mut stream,
                    502,
                    "Bad Gateway",
                    "text/plain",
                    "backend signaling failed",
                )
                .await;
                return;
            };
            if status != 200 {
                let text = String::from_utf8_lossy(&resp_body).to_string();
                http_respond(
                    &mut stream,
                    status,
                    "Backend Error",
                    "application/sdp",
                    &text,
                )
                .await;
                return;
            }
            // Rewrite the answer's host candidates to UDP relays we hold.
            let sdp_text = String::from_utf8_lossy(&resp_body).to_string();
            let candidates = collect_host_candidates(&sdp_text);
            let mut mapping: Vec<(std::net::SocketAddr, u16)> = Vec::new();
            let mut first = true;
            for cand in candidates {
                let guard = if first {
                    first = false;
                    Some(backend.connection_started())
                } else {
                    None
                };
                let bind_ip: std::net::IpAddr = relay_ip
                    .parse()
                    .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
                match spawn_udp_relay(cand, guard, Duration::from_secs(300), bind_ip).await {
                    Ok(relay_addr) => mapping.push((cand, relay_addr.port())),
                    Err(e) => {
                        tracing::warn!(backend = %backend.cfg.id, error = %e, candidate = %cand, "bedrock relay bind failed")
                    }
                }
            }
            let rewritten = rewrite_answer_sdp(&sdp_text, &relay_ip, &mapping);
            tracing::info!(
                backend = %backend.cfg.id,
                relays = mapping.len(),
                "bedrock SDP relay established"
            );
            http_respond(&mut stream, 200, "OK", "application/sdp", &rewritten).await;
        }
        _ => {
            http_respond(&mut stream, 404, "Not Found", "text/plain", "").await;
        }
    }
}

/// Per-backend Bedrock UDP listener: answers server-list pings and
/// triggers a backend wake on connection attempts while asleep.
/// (Gameplay relay is a later slice; see module docs.)
pub async fn run_bedrock_udp(
    backend: Arc<BackendHandle>,
    mut shutdown: watch::Receiver<bool>,
    ready: Option<oneshot::Sender<Result<()>>>,
) -> Result<()> {
    // Readiness signals only after BOTH binds succeed (audit M-2):
    // UDP-ready-then-TCP-fails used to report "listening" with dead
    // NetherNet signaling.
    let mut ready = ready;
    let socket = match UdpSocket::bind((
        backend.cfg.effective_public_bind(),
        backend.cfg.public_udp_port,
    ))
    .await
    .with_context(|| {
        format!(
            "binding backend {} Bedrock UDP port {}",
            backend.cfg.id, backend.cfg.public_udp_port
        )
    }) {
        Ok(s) => s,
        Err(e) => {
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(e));
            }
            return Err(anyhow::anyhow!("bedrock UDP listener failed to bind"));
        }
    };
    let socket = Arc::new(socket);
    // NetherNet (26.50+) HTTP signaling shares the same public port
    // number over TCP (RakNet-era clients use UDP on the same number).
    match TcpListener::bind((
        backend.cfg.effective_public_bind(),
        backend.cfg.public_udp_port,
    ))
    .await
    {
        Ok(listener) => {
            let b = backend.clone();
            let mut sd = shutdown.clone();
            tokio::spawn(async move {
                // Bound concurrent signaling connections (slow-loris fodder).
                let permits = Arc::new(tokio::sync::Semaphore::new(64));
                loop {
                    tokio::select! {
                        _ = sd.changed() => return,
                        accepted = listener.accept() => {
                            match accepted {
                                Ok((conn, _peer)) => {
                                    match permits.clone().try_acquire_owned() {
                                        Ok(permit) => {
                                            let bb = b.clone();
                                            tokio::spawn(async move {
                                                let _permit = permit;
                                                // Total deadline (audit M1):
                                                // per-read timeouts alone let
                                                // slow-loris clients hold
                                                // permits (and block every
                                                // other signaling join) for
                                                // hours.
                                                let _ = tokio::time::timeout(
                                                    Duration::from_secs(15),
                                                    handle_nethernet_http(conn, bb),
                                                )
                                                .await;
                                            });
                                        }
                                        Err(_) => {
                                            tracing::debug!(backend = %b.cfg.id, "bedrock HTTP signaling cap reached; dropping connection");
                                        }
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!(backend = %b.cfg.id, error = %e, "bedrock HTTP accept error");
                                    tokio::time::sleep(Duration::from_millis(100)).await;
                                }
                            }
                        }
                    }
                }
            });
        }
        Err(e) => {
            // Audit M-2: signaling is half this listener. Fail startup
            // (ready err -> supervisor start_error/409) instead of
            // warn-only while reporting listening.
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(anyhow::Error::from(e).context(format!(
                    "binding backend {} Bedrock TCP signaling port {}",
                    backend.cfg.id, backend.cfg.public_udp_port
                ))));
            }
            return Err(anyhow::anyhow!(
                "bedrock TCP signaling listener failed to bind"
            ));
        }
    }
    if let Some(tx) = ready.take() {
        let _ = tx.send(Ok(()));
    }
    let guid = server_guid_for(&backend.cfg.id, &backend.cfg.crafty_server_id);
    tracing::info!(
        backend = %backend.cfg.id,
        port = backend.cfg.public_udp_port,
        "bedrock UDP listening"
    );
    let mut buf = [0u8; 8192];
    // Live RakNet sessions keyed by client address (demux target).
    let mut sessions: std::collections::HashMap<
        std::net::SocketAddr,
        tokio::sync::mpsc::Sender<Vec<u8>>,
    > = std::collections::HashMap::new();
    // Bound session spawns: each session holds a backend socket + tasks.
    const MAX_RAKNET_SESSIONS: usize = 32;
    loop {
        // Reap sessions whose task has ended (channel closed) so entries
        // (and address reuse) never leak for the listener's lifetime.
        sessions.retain(|_, tx| !tx.is_closed());
        tokio::select! {
            _ = shutdown.changed() => {
                tracing::info!(backend = %backend.cfg.id, "bedrock UDP shutdown requested");
                return Ok(());
            }
            received = socket.recv_from(&mut buf) => {
                let (n, src) = match received {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!(backend = %backend.cfg.id, error = %e, "bedrock UDP recv error");
                        continue;
                    }
                };
                // RakNet MTUs are <=1400; anything larger is junk that
                // would only fill the session inbox (2026-12-21 audit F2).
                if n > 1500 {
                    continue;
                }
                let data = &buf[..n];
                match data.first() {
                    Some(&ID_UNCONNECTED_PING) | Some(&ID_UNCONNECTED_PING_ACCEPT_ONLY) => {
                        if let Some(ts) = parse_unconnected_ping(data) {
                            // Cache-only answer (audit H2): this shared
                            // demux loop must never await network I/O.
                            // Refresh discovery in the background; the
                            // probe's caches/stamp single-flight it.
                            let motd = backend.bedrock_motd_cached().await;
                            let pong = build_unconnected_pong(ts, guid, &motd);
                            if let Err(e) = socket.send_to(&pong, src).await {
                                tracing::debug!(backend = %backend.cfg.id, error = %e, "bedrock pong send failed");
                            }
                            let b = backend.clone();
                            tokio::spawn(async move {
                                b.probe_bedrock().await;
                            });
                        }
                    }
                    Some(&ID_OPEN_CONNECTION_REQUEST_1) => {
                        // RakNet handshake step 1: answer Reply1 ourselves
                        // and wake the backend; the terminate+originate
                        // session spawns on OCR2 (see below). Fork OCR1
                        // carries no address/MTU/guid fields (zeroes) —
                        // magic+protocol validity is enough; negotiated
                        // MTU derives from packet size, as BDS does.
                        let magic_ok = data.len() >= 17 && data[1..17] == RAKNET_MAGIC;
                        // Fork OCR1 protocol byte (offset 17): BDS replies
                        // IncompatibleProtocol (0x19, expected 11) on
                        // mismatch (D-026 capture-verified) — mirror it
                        // instead of admitting the client to OCR2.
                        if magic_ok && data.len() >= 18 && data[17] != crate::raknet::RAKNET_PROTOCOL_VERSION {
                            let mut inc = vec![
                                crate::raknet::ID_INCOMPATIBLE_PROTOCOL,
                                crate::raknet::RAKNET_PROTOCOL_VERSION,
                            ];
                            inc.extend_from_slice(&RAKNET_MAGIC);
                            inc.extend_from_slice(&(guid as i64).to_be_bytes());
                            let _ = socket.send_to(&inc, src).await;
                            continue;
                        }
                        if magic_ok && data.len() >= 18 {
                            // MTU inferred from datagram length incl.
                            // IP/UDP overhead: Reply1 mtu = min(len+28, 1400)
                            // (D-026 capture-verified).
                            let mtu = (data.len() + 28).clamp(576, 1400) as u16;
                            // Wrong-server guardrail: something answers
                            // on the local port but Crafty says THIS
                            // backend is stopped -> foreign squatter.
                            // Timeout-wrapped: this is the shared demux
                            // loop and must never stall on a hung Crafty.
                            let foreign = tokio::time::timeout(
                                Duration::from_millis(500),
                                async {
                                    backend.probe_bedrock().await.is_some()
                                        && backend.crafty_running().await == Some(false)
                                },
                            )
                            .await
                            .unwrap_or(false);
                            if foreign {
                                tracing::error!(backend = %backend.cfg.id, peer = %src, "{}", backend.port_conflict_msg());
                                continue;
                            }
                            let reply = crate::raknet::build_open_connection_reply_1(guid as i64, mtu);
                            let _ = socket.send_to(&reply, src).await;
                            let _wake = backend.ensure_waking();
                        } else if magic_ok {
                            // Audit L-C: magic present but the fork
                            // protocol byte (offset 17) is absent —
                            // truncated/forged OCR1; drop it quietly
                            // instead of admitting to OCR2.
                            tracing::debug!(backend = %backend.cfg.id, peer = %src, "raknet OCR1 missing protocol byte; dropping");
                        } else {
                            tracing::debug!(backend = %backend.cfg.id, peer = %src, "raknet OCR1 bad magic; triggering wake");
                            let _wake = backend.ensure_waking();
                        }
                    }
                    Some(&crate::raknet::ID_OPEN_CONNECTION_REQUEST_2) => {
                        match crate::raknet::parse_open_connection_request_2(data) {
                            Some((_addr, mtu, client_guid)) => {
                                // Wrong-server guardrail (OCR2 can arrive
                                // without OCR1): refuse foreign squatters,
                                // and wake even if OCR1's wake was lost.
                                let foreign = tokio::time::timeout(
                                    Duration::from_millis(500),
                                    async {
                                        backend.probe_bedrock().await.is_some()
                                            && backend.crafty_running().await == Some(false)
                                    },
                                )
                                .await
                                .unwrap_or(false);
                                if foreign {
                                    tracing::error!(backend = %backend.cfg.id, peer = %src, "{}", backend.port_conflict_msg());
                                    continue;
                                }
                                if sessions.len() >= MAX_RAKNET_SESSIONS && !sessions.contains_key(&src) {
                                    tracing::warn!(backend = %backend.cfg.id, peer = %src, "raknet session cap reached; dropping OCR2");
                                    continue;
                                }
                                let _wake = backend.ensure_waking();
                                let mtu_clamped = (mtu as usize).clamp(576, 1400);
                                let reply = crate::raknet::build_open_connection_reply_2(
                                    guid as i64, src, mtu_clamped as u16,
                                );
                                let _ = socket.send_to(&reply, src).await;
                                if sessions.contains_key(&src) {
                                    // Retransmitted OCR2 (Reply2 was lost):
                                    // session already exists; do not respawn.
                                    continue;
                                }
                                // 256 slots (was 1024): with the <=1500 B
                                // datagram cap below this bounds queued
                                // memory per session to ~384 KiB
                                // (2026-12-21 audit F2).
                                let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(256);
                                sessions.insert(src, tx);
                                let backend_addr = std::net::SocketAddr::from((
                                    std::net::Ipv4Addr::LOCALHOST,
                                    backend.cfg.effective_local_udp_port(),
                                ));
                                let cfg = crate::raknet::RakNetSessionConfig {
                                    backend: backend.clone(),
                                    client_addr: src,
                                    client_guid,
                                    client_mtu: mtu_clamped,
                                    server_guid: guid as i64,
                                    backend_addr,
                                    client_inbox: rx,
                                    public_socket: socket.clone(),
                                };
                                let sd = shutdown.clone();
                                tokio::spawn(crate::raknet::run_raknet_session(cfg, sd));
                                tracing::info!(backend = %backend.cfg.id, peer = %src, "raknet session spawned");
                            }
                            None => {
                                tracing::debug!(backend = %backend.cfg.id, peer = %src, "raknet OCR2 parse failed");
                            }
                        }
                    }
                    _ => {
                        // Datagrams for an established session: demux.
                        match sessions.get(&src) {
                            Some(tx) => {
                                match tx.try_send(data.to_vec()) {
                                    Ok(()) => {}
                                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                        tracing::debug!(backend = %backend.cfg.id, peer = %src, "raknet session inbox full; dropping datagram");
                                    }
                                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                        sessions.remove(&src);
                                    }
                                }
                            }
                            None => {
                                tracing::debug!(backend = %backend.cfg.id, peer = %src, len = n, "bedrock UDP packet ignored (no session)");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_parse_and_magic_check() {
        let mut pkt = vec![ID_UNCONNECTED_PING];
        pkt.extend_from_slice(&123456789i64.to_be_bytes());
        pkt.extend_from_slice(&RAKNET_MAGIC);
        pkt.extend_from_slice(&42u64.to_be_bytes());
        assert_eq!(parse_unconnected_ping(&pkt), Some(123456789));
        // Wrong magic / wrong id / truncated -> None.
        let mut bad = pkt.clone();
        bad[10] ^= 0xff;
        assert_eq!(parse_unconnected_ping(&bad), None);
        let mut variant2 = pkt.clone();
        variant2[0] = 0x02;
        assert_eq!(parse_unconnected_ping(&variant2), Some(123456789));
        let mut bad2 = pkt.clone();
        bad2[0] = 0x03;
        assert_eq!(parse_unconnected_ping(&bad2), None);
        assert_eq!(parse_unconnected_ping(&pkt[..20]), None);
    }

    #[test]
    fn pong_roundtrip_and_motd_parse() {
        let motd = "MCPE;My Server;686;1.21.0;2;20;123456789;Survival;1;19132;19132;";
        let pong = build_unconnected_pong(999, 424242, motd);
        assert_eq!(pong[0], ID_UNCONNECTED_PONG);
        assert_eq!(&pong[1..9], &999i64.to_be_bytes());
        assert_eq!(&pong[9..17], &424242u64.to_be_bytes());
        assert_eq!(&pong[17..33], &RAKNET_MAGIC);
        let st = parse_pong(&pong).expect("pong parses");
        assert_eq!(st.server_name, "My Server");
        assert_eq!(st.protocol, 686);
        assert_eq!(st.version, "1.21.0");
        assert_eq!((st.online, st.max), (2, 20));
        assert_eq!(st.server_uid, "123456789");
        assert_eq!(st.gamemode, "Survival");
        // Non-MCPE / short MOTDs are rejected.
        assert!(parse_pong_motd("hello;world").is_none());
        assert!(parse_pong_motd("MCPE;only-name").is_none());
    }

    #[test]
    fn decode_chunked_handles_extensions_and_trailers() {
        let raw = b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nX-Trailer: x\r\n\r\n";
        assert_eq!(decode_chunked(raw), b"hello world");
        assert_eq!(decode_chunked(b"not chunked"), b"");
        assert_eq!(decode_chunked(b""), b"");
    }

    #[tokio::test]
    async fn ping_nethernet_raw_against_fake_http_server() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"name":"BDS-Minimal","protocol":786,"version":"1.26.66.1","level":"world","players":2,"maxPlayers":5,"gameType":1}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        let (raw, st) = ping_nethernet_raw("127.0.0.1", port)
            .await
            .expect("http probe parses");
        assert!(raw.contains("BDS-Minimal"));
        assert_eq!(st.server_name, "BDS-Minimal");
        assert_eq!(st.protocol, 786);
        assert_eq!(st.version, "1.26.66.1");
        assert_eq!((st.online, st.max), (2, 5));
        assert_eq!(st.gamemode, "Creative"); // gameType 1
        server.await.unwrap();
        // Sleeping JSON shape (players forced 0 by caller values).
        let sj: serde_json::Value = serde_json::from_str(&sleeping_join_json(
            "BDS-Minimal",
            786,
            "1.26.66.1",
            5,
            0,
            "",
        ))
        .unwrap();
        assert_eq!(sj["players"], 0);
        assert_eq!(sj["maxPlayers"], 5);
        assert_eq!(sj["name"], "BDS-Minimal");
    }

    #[tokio::test]
    async fn empty_join_body_is_capability_only() {
        // BDS >=26.71: 200 application/json with NO body. Strict parse
        // yields None (nothing to discover) but the capability check
        // must pass (the signaling listener is alive).
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                sock.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            }
        });
        assert_eq!(ping_nethernet_raw("127.0.0.1", port).await, None);
        assert!(nethernet_capability_ok("127.0.0.1", port).await);
        server.await.unwrap();
    }

    #[test]
    fn build_motd_sleeping_shape() {
        let m = build_motd("Test BDS", 686, "1.21.0", 0, 5, "777", "Survival", 19132);
        assert_eq!(
            m,
            "MCPE;Test BDS;686;1.21.0;0;5;777;Survival;0;19132;19132;"
        );
        // GUID derivation is stable per backend identity.
        assert_eq!(server_guid_for("a", "u-1"), server_guid_for("a", "u-1"));
        assert_ne!(server_guid_for("a", "u-1"), server_guid_for("b", "u-1"));
    }

    #[test]
    fn rewrite_answer_sdp_replaces_host_candidates_only() {
        let sdp = "v=0\r\no=- 1 2 IN IP4 172.22.0.2\r\ns=-\r\nc=IN IP4 172.22.0.2\r\na=identity:{\"idp\":\"x\",\"assertion\":\"keep-me\"}\r\nm=application 9 DTLS/SCTP 5000\r\na=candidate:1 1 UDP 2122260223 172.22.0.2 54321 typ host generation 0\r\na=candidate:2 1 UDP 2122194687 2001:db8::1 54322 typ host generation 0\r\na=candidate:3 1 UDP 1685984255 203.0.113.9 3478 typ srflx raddr 172.22.0.2 rport 54321\r\na=fingerprint:sha-256 AA:BB:CC\r\n";
        let backend: std::net::SocketAddr = "172.22.0.2:54321".parse().unwrap();
        let out = rewrite_answer_sdp(sdp, "192.168.1.244", &[(backend, 40001)]);
        // Host v4 candidate rewritten to relay; srflx untouched.
        assert!(
            out.contains("a=candidate:1 1 UDP 2122260223 192.168.1.244 40001 typ host"),
            "{out}"
        );
        assert!(out.contains("typ srflx"), "{out}");
        // IPv6 host candidate dropped; c= rewritten; identity/fingerprint intact.
        assert!(!out.contains("2001:db8"), "{out}");
        assert!(out.contains("c=IN IP4 192.168.1.244"), "{out}");
        assert!(
            out.contains("a=identity:{\"idp\":\"x\",\"assertion\":\"keep-me\"}"),
            "{out}"
        );
        assert!(out.contains("a=fingerprint:sha-256 AA:BB:CC"), "{out}");
        // Candidate collection sees only the v4 host candidate.
        assert_eq!(collect_host_candidates(sdp), vec![backend]);
    }

    #[tokio::test]
    async fn udp_relay_forwards_both_ways() {
        // Fake backend endpoint: records + replies.
        let backend_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_sock.local_addr().unwrap();
        let relay_addr = spawn_udp_relay(
            backend_addr,
            None,
            Duration::from_secs(5),
            std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
        )
        .await
        .unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.send_to(b"hello-media", relay_addr).await.unwrap();
        let mut buf = [0u8; 2048];
        let (n, from) =
            tokio::time::timeout(Duration::from_secs(3), backend_sock.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(&buf[..n], b"hello-media");
        backend_sock.send_to(b"world-media", from).await.unwrap();
        let (n2, _from2) = tokio::time::timeout(Duration::from_secs(3), client.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..n2], b"world-media");
    }
}
