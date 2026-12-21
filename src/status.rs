//! Minecraft status (Server List Ping) probing and sleeping-status synthesis.

use crate::config::BackendConfig;
use crate::proto::{frame, mc_string, Cursor};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
#[allow(dead_code)] // max_players/online parsed for tests + diagnostics; list path uses raw/Value
pub struct StatusInfo {
    pub raw: String,
    pub value: Value,
    /// Protocol reported by the backend itself (`version.protocol`).
    pub protocol: i32,
    /// Version name reported by the backend itself (`version.name`).
    pub version_name: String,
    pub max_players: u32,
    pub online: u32,
}

/// Ping a backend's status endpoint (handshake intent=1 + Status Request).
/// `probe_protocol` is only the handshake field we claim to speak (vanilla
/// answers status with its own version regardless); the returned
/// `StatusInfo.protocol` / `version_name` are the backend's OWN reported
/// values — this is how Front Door learns a backend's protocol instead of
/// trusting configured numbers. Connect/read timeouts keep this cheap;
/// the caller decides what failure means.
pub async fn ping_status(host: &str, port: u16, probe_protocol: i32) -> Result<StatusInfo> {
    let connect = tokio::time::timeout(
        Duration::from_secs(1),
        tokio::net::TcpStream::connect((host, port)),
    );
    let mut stream = connect.await.context("status connect timeout")??;
    let _ = stream.set_nodelay(true);

    let mut hs = crate::proto::varint_bytes(probe_protocol);
    hs.extend(mc_string(host));
    hs.extend(port.to_be_bytes());
    hs.extend(crate::proto::varint_bytes(1));
    stream.write_all(&frame(0, &hs)).await?;
    stream.write_all(&frame(0, &[])).await?;

    // Buffered: the length-prefix VarInt is read byte-by-byte.
    let mut buffered = tokio::io::BufReader::with_capacity(8192, stream);
    let pkt = tokio::time::timeout(
        Duration::from_secs(5),
        crate::proto::read_packet(&mut buffered, 4_000_000),
    )
    .await
    .context("status read timeout")??;
    // Status Response is packet 0 in every protocol (the status state has
    // exactly one clientbound packet); no profile lookup needed — the
    // backend's own protocol comes from the JSON below, not our table.
    const STATUS_RESPONSE_ID: i32 = 0;
    if pkt.id != STATUS_RESPONSE_ID {
        anyhow::bail!("unexpected status packet id {}", pkt.id);
    }
    let mut cur = Cursor::new(&pkt.data);
    let raw = cur
        .string(1_000_000)
        .context("parsing status response string")?;
    let value: Value = serde_json::from_str(&raw).context("parsing status JSON")?;
    let protocol = i32::try_from(
        value
            .get("version")
            .and_then(|v| v.get("protocol"))
            .and_then(|p| p.as_i64())
            .unwrap_or(-1),
    )
    .unwrap_or(-1);
    let version_name = value
        .get("version")
        .and_then(|v| v.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or_default()
        .to_string();
    let max_players = value
        .get("players")
        .and_then(|p| p.get("max"))
        .and_then(|v| v.as_u64())
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
        .unwrap_or(0);
    let online = value
        .get("players")
        .and_then(|p| p.get("online"))
        .and_then(|v| v.as_u64())
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
        .unwrap_or(0);
    Ok(StatusInfo {
        raw,
        value,
        protocol,
        version_name,
        max_players,
        online,
    })
}

/// Sleeping/starting status JSON shown while a backend is down.
///
/// Backend-faithful by design (user direction 2026-12-14): a sleeping
/// server must look exactly like the same server running empty — the
/// player should see no hint of a Front Door. So when a last-known ping
/// exists, its JSON is reused verbatim (MOTD/description, favicon image,
/// version, player cap, and any other fields the backend sent), with
/// only `players.online` forced to the true current count (0: nobody can
/// be connected to a down backend) and a missing `players.max` filled
/// from the caller-resolved backend limit. An operator `motd` override
/// in config still replaces the description. No "sleeping/starting"
/// pitch text is invented. Before the first successful ping ever, a
/// minimal status is synthesized from discovered/seed identity and the
/// backend's own name.
pub fn sleeping_status(
    cfg: &BackendConfig,
    last_seen: Option<&Value>,
    discovered: Option<&(i32, String)>,
    _starting_since: Option<Instant>,
) -> String {
    if let Some(v) = last_seen {
        if v.is_object() {
            let mut status = v.clone();
            if let Some(motd) = &cfg.motd {
                status["description"] = json!({ "text": motd });
            }
            if !status["players"].is_object() {
                status["players"] = json!({});
            }
            status["players"]["online"] = json!(0);
            // A running-empty server omits sample; keeping the last
            // session's names would leak players and contradict the
            // "looks exactly like the backend running empty" goal
            // (2026-12-21 audit F4).
            if let Some(players) = status["players"].as_object_mut() {
                players.remove("sample");
            }
            if status["players"]
                .get("max")
                .and_then(|m| m.as_u64())
                .is_none()
            {
                status["players"]["max"] = json!(cfg.max_players);
            }
            return status.to_string();
        }
    }

    let (disc_protocol, disc_name) = match discovered {
        Some((p, n)) if *p > 0 => (Some(*p), Some(n.clone())),
        _ => (None, None),
    };
    let profile_name = cfg
        .protocol_version
        .and_then(crate::proto::profile_for)
        .map(|p| p.version_name.clone());
    let protocol = disc_protocol.or(cfg.protocol_version).unwrap_or(0);
    let version_name = disc_name
        .or_else(|| cfg.server_version_name.clone())
        .or(profile_name)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if protocol > 0 {
                protocol.to_string()
            } else {
                cfg.name.clone()
            }
        });
    let description = cfg.motd.clone().unwrap_or_else(|| cfg.name.clone());
    json!({
        "version": { "name": version_name, "protocol": protocol },
        "players": { "max": cfg.max_players, "online": 0 },
        "description": { "text": description },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    fn cfg() -> BackendConfig {
        BackendConfig {
            id: "t".into(),
            name: "T".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: 25565,
            local_port: 25566,
            transfer_host: "127.0.0.1".into(),
            server_dir: String::new(),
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

    #[test]
    fn sleeping_status_shape() {
        let s = sleeping_status(&cfg(), None, None, None);
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["version"]["protocol"], 776);
        assert_eq!(v["players"]["online"], 0);
        assert_eq!(v["players"]["max"], 20);
        // Never pinged: no invented Front Door pitch text — the backend's
        // own name is the description fallback.
        assert_eq!(v["description"]["text"], "T");

        let seen: Value = serde_json::json!({
            "version": {"name": "26.2", "protocol": 776},
            "players": {"max": 5, "online": 3},
            "description": {"text": "Backend MOTD", "color": "gold"},
            "favicon": "data:image/png;base64,AAAA",
            "enforcesSecureChat": true
        });
        let s2 = sleeping_status(&cfg(), Some(&seen), None, Some(Instant::now()));
        let v2: Value = serde_json::from_str(&s2).unwrap();
        assert_eq!(v2["players"]["max"], 5);
        // Hardcoded: sleeping status always shows 0 users, even though the
        // last live ping reported online=3 above.
        assert_eq!(v2["players"]["online"], 0);
        assert_eq!(v2["favicon"], "data:image/png;base64,AAAA");
        // Backend-faithful: MOTD (verbatim component), version, and extra
        // backend fields pass through untouched — no Front Door text.
        assert_eq!(v2["description"]["text"], "Backend MOTD");
        assert_eq!(v2["description"]["color"], "gold");
        assert_eq!(v2["version"]["name"], "26.2");
        assert_eq!(v2["enforcesSecureChat"], true);

        // Operator motd override still wins over the backend description.
        let mut custom = cfg();
        custom.motd = Some("Operator MOTD".to_string());
        let s2b = sleeping_status(&custom, Some(&seen), None, None);
        let v2b: Value = serde_json::from_str(&s2b).unwrap();
        assert_eq!(v2b["description"]["text"], "Operator MOTD");

        // Ping-discovered identity overrides the config seed (776/26.2).
        let discovered = (777, "26.3".to_string());
        let s3 = sleeping_status(&cfg(), None, Some(&discovered), None);
        let v3: Value = serde_json::from_str(&s3).unwrap();
        assert_eq!(v3["version"]["protocol"], 777);
        assert_eq!(v3["version"]["name"], "26.3");

        // No seed, no discovery, no last-seen: protocol 0 and the
        // backend's own name (never a fabricated version, never Front
        // Door branding).
        let mut bare = cfg();
        bare.protocol_version = None;
        bare.server_version_name = None;
        let s4 = sleeping_status(&bare, None, None, None);
        let v4: Value = serde_json::from_str(&s4).unwrap();
        assert_eq!(v4["version"]["protocol"], 0);
        assert_eq!(v4["version"]["name"], "T");
        assert_eq!(v4["description"]["text"], "T");
    }

    #[tokio::test]
    async fn ping_status_against_fake_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut hs = crate::proto::read_packet(&mut sock, 1024).await.unwrap();
            assert_eq!(hs.id, 0);
            let mut c = Cursor::new(&hs.data);
            let proto = c.varint().unwrap();
            assert_eq!(proto, 776);
            let _host = c.string(255).unwrap();
            let _port = c.u16().unwrap();
            let next = c.varint().unwrap();
            assert_eq!(next, 1);
            let req = crate::proto::read_packet(&mut sock, 1024).await.unwrap();
            assert_eq!(req.id, 0);
            let body = r#"{"version":{"name":"26.2","protocol":776},"players":{"max":5,"online":2},"description":"hi"}"#;
            sock.write_all(&frame(0, &mc_string(body))).await.unwrap();
            hs.data.clear();
            let _ = sock.flush().await;
        });
        let info = ping_status("127.0.0.1", port, 776).await.unwrap();
        assert_eq!(info.protocol, 776);
        // The version name comes from the backend's own status JSON.
        assert_eq!(info.version_name, "26.2");
        assert_eq!((info.max_players, info.online), (5, 2));
        server.await.unwrap();
    }
}
