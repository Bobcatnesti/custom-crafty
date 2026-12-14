//! Minecraft status (Server List Ping) probing and sleeping-status synthesis.

use crate::config::BackendConfig;
use crate::proto::{frame, mc_string, Cursor};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
#[allow(dead_code)] // protocol/max/online used by tests and future mismatch decisions
pub struct StatusInfo {
    pub raw: String,
    pub value: Value,
    pub protocol: i32,
    pub max_players: u32,
    pub online: u32,
}

/// Ping a backend's status endpoint (handshake intent=1 + Status Request).
/// Connect/read timeouts keep this cheap; the caller decides what failure means.
pub async fn ping_status(host: &str, port: u16, protocol_version: i32) -> Result<StatusInfo> {
    let connect = tokio::time::timeout(
        Duration::from_secs(1),
        tokio::net::TcpStream::connect((host, port)),
    );
    let mut stream = connect.await.context("status connect timeout")??;

    let mut hs = crate::proto::varint_bytes(protocol_version);
    hs.extend(mc_string(host));
    hs.extend(port.to_be_bytes());
    hs.extend(crate::proto::varint_bytes(1));
    stream.write_all(&frame(0, &hs)).await?;
    stream.write_all(&frame(0, &[])).await?;

    let pkt = tokio::time::timeout(
        Duration::from_secs(5),
        crate::proto::read_packet(&mut stream, 4_000_000),
    )
    .await
    .context("status read timeout")??;
    let profile = crate::proto::profile_for(protocol_version)
        .unwrap_or_else(|| crate::proto::profile_for(776).unwrap());
    if pkt.id != profile.status_response {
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
        max_players,
        online,
    })
}

fn elapsed_mmss(since: Instant) -> String {
    let s = since.elapsed().as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// Synthesize the sleeping/starting status JSON shown while a backend is down.
/// Uses last-seen version/favicon/max when available; never implies online players.
pub fn sleeping_status(
    cfg: &BackendConfig,
    last_seen: Option<&Value>,
    starting_since: Option<Instant>,
) -> String {
    let description = if let Some(motd) = &cfg.motd {
        motd.clone()
    } else if let Some(since) = starting_since {
        format!(
            "\u{a7}e\u{23f3} Starting up\u{a7}r \u{a7}7({})\n\u{a7}7Join now and you'll get in when it's ready",
            elapsed_mmss(since)
        )
    } else {
        "\u{a7}6\u{263e} Sleeping\u{a7}r - join to start it\n\u{a7}7Starting takes about a minute"
            .to_string()
    };

    let (version_name, protocol, max_players, favicon) = match last_seen {
        Some(v) => {
            let name = v
                .get("version")
                .and_then(|x| x.get("name"))
                .and_then(|x| x.as_str())
                .unwrap_or(&cfg.server_version_name)
                .to_string();
            let proto = i32::try_from(
                v.get("version")
                    .and_then(|x| x.get("protocol"))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(cfg.protocol_version as i64),
            )
            .unwrap_or(cfg.protocol_version);
            let max = v
                .get("players")
                .and_then(|x| x.get("max"))
                .and_then(|x| x.as_u64())
                .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
                .unwrap_or(cfg.max_players);
            let fav = v
                .get("favicon")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            (name, proto, max, fav)
        }
        None => (
            cfg.server_version_name.clone(),
            cfg.protocol_version,
            cfg.max_players,
            None,
        ),
    };

    let mut status = json!({
        "version": { "name": version_name, "protocol": protocol },
        "players": { "max": max_players, "online": 0 },
        "description": { "text": description },
    });
    if let Some(icon) = favicon {
        status["favicon"] = json!(icon);
    }
    status.to_string()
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
            protocol_version: 776,
            server_version_name: "26.2".into(),
            max_players: 20,
            motd: None,
            wake_timeout_secs: 300,
            idle_timeout_secs: 300,
            auto_shutdown: true,
        }
    }

    #[test]
    fn sleeping_status_shape() {
        let s = sleeping_status(&cfg(), None, None);
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["version"]["protocol"], 776);
        assert_eq!(v["players"]["online"], 0);
        assert_eq!(v["players"]["max"], 20);
        assert!(v["description"]["text"]
            .as_str()
            .unwrap()
            .contains("Sleeping"));

        let seen: Value = serde_json::json!({
            "version": {"name": "26.2", "protocol": 776},
            "players": {"max": 5, "online": 3},
            "favicon": "data:image/png;base64,AAAA"
        });
        let s2 = sleeping_status(&cfg(), Some(&seen), Some(Instant::now()));
        let v2: Value = serde_json::from_str(&s2).unwrap();
        assert_eq!(v2["players"]["max"], 5);
        assert_eq!(v2["favicon"], "data:image/png;base64,AAAA");
        assert!(v2["description"]["text"]
            .as_str()
            .unwrap()
            .contains("Starting up"));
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
        assert_eq!((info.max_players, info.online), (5, 2));
        server.await.unwrap();
    }
}
