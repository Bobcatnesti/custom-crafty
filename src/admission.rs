//! Per-backend admission: server.properties parsing (cached), whitelist/ops
//! loading (only when white-list=true), offline UUID derivation, and the
//! Minecraft signed-SHA1 serverId hash used for online-mode verification.

use crate::config::BackendConfig;
use crate::proto::format_uuid;
use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub struct BackendSettings {
    pub online_mode: Option<bool>,
    pub white_list: Option<bool>,
    pub prevent_proxy_connections: bool,
}

pub fn parse_properties(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        // Java Properties accepts `=` or `:` (or whitespace) as the
        // key separator (audit L-N): a hand-edited `online-mode: false`
        // must parse, not read as absent -> fail-closed lockout.
        let sep = line
            .char_indices()
            .find(|(_, c)| *c == '=' || *c == ':')
            .map(|(i, _)| i);
        if let Some(i) = sep {
            map.insert(
                line[..i].trim().to_string(),
                line[i + 1..].trim().to_string(),
            );
        }
    }
    map
}

fn parse_bool(map: &HashMap<String, String>, key: &str) -> Option<bool> {
    match map.get(key).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

fn settings_from(map: &HashMap<String, String>) -> BackendSettings {
    BackendSettings {
        // Wiki (Server.properties): online-mode defaults to true in
        // every era — an ABSENT key means online. A present but
        // unparseable value stays None (fail-closed in precheck).
        // (white-list's default flipped to true only in 26.3, so an
        // absent white-list stays None -> fail-closed in precheck.)
        online_mode: match map.get("online-mode") {
            None => Some(true),
            Some(_) => parse_bool(map, "online-mode"),
        },
        white_list: parse_bool(map, "white-list"),
        prevent_proxy_connections: parse_bool(map, "prevent-proxy-connections").unwrap_or(false),
    }
}

#[derive(Debug, Clone, Default)]
pub struct WhitelistData {
    /// UUIDs without dashes, lowercased.
    pub uuids: HashSet<String>,
    /// JE ops UUIDs (operators always connect under an active whitelist).
    pub ops_uuids: HashSet<String>,
}

impl WhitelistData {
    pub fn contains(&self, uuid_bytes: &[u8; 16]) -> bool {
        let key = format_uuid(uuid_bytes).replace('-', "");
        self.uuids.contains(&key) || self.ops_uuids.contains(&key)
    }
}

fn parse_uuid_list(text: &str) -> Result<HashSet<String>> {
    let v: serde_json::Value = serde_json::from_str(text).context("parsing JSON list")?;
    let arr = v.as_array().context("expected JSON array")?;
    let mut out = HashSet::new();
    for entry in arr {
        if let Some(u) = entry.get("uuid").and_then(|x| x.as_str()) {
            out.insert(u.replace('-', "").to_lowercase());
        }
    }
    Ok(out)
}

/// Minecraft offline-mode UUID: MD5("OfflinePlayer:<username>") with
/// version-3 / variant bits set (name-UUID construction).
pub fn offline_uuid(username: &str) -> [u8; 16] {
    let digest = md5::Md5::digest(format!("OfflinePlayer:{username}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest);
    b[6] = (b[6] & 0x0f) | 0x30;
    b[8] = (b[8] & 0x3f) | 0x80;
    b
}

/// Minecraft's non-standard signed SHA-1 hexdigest of
/// (serverId ‖ sharedSecret ‖ publicKey): the digest is treated as one
/// two's-complement integer and printed in hex, with a leading '-' if negative.
pub fn minecraft_server_hash(server_id: &str, secret: &[u8], public_key: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(server_id.as_bytes());
    h.update(secret);
    h.update(public_key);
    let digest = h.finalize();
    let negative = digest[0] & 0x80 != 0;
    let mut mag = digest.to_vec();
    if negative {
        // two's complement negation over 20 bytes
        let mut carry = 1i32;
        for byte in mag.iter_mut().rev() {
            let v = (!*byte as i32) + carry;
            *byte = (v & 0xff) as u8;
            carry = v >> 8;
        }
    }
    let hex: String = mag.iter().map(|b| format!("{b:02x}")).collect();
    let trimmed = hex.trim_start_matches('0');
    let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
    if negative {
        format!("-{trimmed}")
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone)]
pub enum Precheck {
    /// white-list=false: no pre-start validation at all (backend remains authoritative).
    Skip,
    /// white-list=true + offline-mode: identity verified against whitelist/ops already.
    ReadyOffline { uuid: [u8; 16] },
    /// white-list=true + online-mode: caller must run Mojang auth, then check_whitelist_uuid.
    NeedsOnlineAuth,
    /// Caller-facing rejection (safe to show the player). Internal failures are Err instead.
    Reject(String),
}

struct Cached<K, T> {
    key: K,
    loaded_at: Instant,
    value: Result<T, String>,
}

/// Per-backend cached admission data. `server.properties` is stat-checked per
/// login (mtime + 30s TTL cap — never stale indefinitely). `whitelist.json` /
/// `ops.json` are read **only** when white-list=true reaches the check path.
type WhitelistKey = (Option<SystemTime>, Option<SystemTime>);

#[derive(Default)]
pub struct AdmissionCache {
    props: Mutex<Option<Cached<Option<SystemTime>, BackendSettings>>>,
    whitelist: Mutex<Option<Cached<WhitelistKey, WhitelistData>>>,
}

const CACHE_TTL: Duration = Duration::from_secs(30);

impl AdmissionCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn settings(&self, server_dir: &str) -> Result<BackendSettings, String> {
        if server_dir.trim().is_empty() {
            return Err("server_dir is not configured for this backend".into());
        }
        let path = Path::new(server_dir).join("server.properties");
        let mtime = tokio::fs::metadata(&path)
            .await
            .and_then(|m| m.modified())
            .ok();
        {
            let guard = self.props.lock().await;
            if let Some(c) = &*guard {
                if c.key == mtime && c.loaded_at.elapsed() < CACHE_TTL {
                    return c.value.clone();
                }
            }
        }
        let value = match tokio::fs::read_to_string(&path).await {
            Ok(text) => Ok(settings_from(&parse_properties(&text))),
            Err(e) => Err(format!("cannot read server.properties: {e}")),
        };
        let mut guard = self.props.lock().await;
        *guard = Some(Cached {
            key: mtime,
            loaded_at: Instant::now(),
            value: value.clone(),
        });
        value
    }

    pub async fn whitelist(&self, server_dir: &str) -> Result<WhitelistData, String> {
        let wl_path = Path::new(server_dir).join("whitelist.json");
        let ops_path = Path::new(server_dir).join("ops.json");
        let mtime = (
            tokio::fs::metadata(&wl_path)
                .await
                .and_then(|m| m.modified())
                .ok(),
            tokio::fs::metadata(&ops_path)
                .await
                .and_then(|m| m.modified())
                .ok(),
        );
        {
            let guard = self.whitelist.lock().await;
            if let Some(c) = &*guard {
                if c.key == mtime && c.loaded_at.elapsed() < CACHE_TTL {
                    return c.value.clone();
                }
            }
        }
        let value = (async {
            let text = tokio::fs::read_to_string(&wl_path)
                .await
                .map_err(|e| format!("cannot read whitelist.json: {e}"))?;
            let uuids =
                parse_uuid_list(&text).map_err(|e| format!("invalid whitelist.json: {e}"))?;
            // ops.json: missing file is treated as empty; malformed is an error.
            let ops_uuids = match tokio::fs::read_to_string(&ops_path).await {
                Ok(t) => parse_uuid_list(&t).map_err(|e| format!("invalid ops.json: {e}"))?,
                Err(_) => HashSet::new(),
            };
            Ok(WhitelistData { uuids, ops_uuids })
        })
        .await;
        let mut guard = self.whitelist.lock().await;
        *guard = Some(Cached {
            key: mtime,
            loaded_at: Instant::now(),
            value: value.clone(),
        });
        value
    }

    /// Admission precheck. Err(String) means fail-closed reject with that reason.
    pub async fn precheck(&self, cfg: &BackendConfig, username: &str) -> Result<Precheck, String> {
        let settings = self.settings(&cfg.server_dir).await?;
        match settings.white_list {
            Some(false) => Ok(Precheck::Skip),
            Some(true) => match settings.online_mode {
                Some(true) => Ok(Precheck::NeedsOnlineAuth),
                Some(false) => {
                    let wl = self.whitelist(&cfg.server_dir).await?;
                    let uuid = offline_uuid(username);
                    if wl.contains(&uuid) {
                        Ok(Precheck::ReadyOffline { uuid })
                    } else {
                        Ok(Precheck::Reject(
                            "You are not white-listed on this server!".into(),
                        ))
                    }
                }
                None => Err("online-mode could not be determined; refusing to guess".into()),
            },
            None => Err("white-list could not be determined; refusing to guess".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_parsing() {
        let m = parse_properties("# comment\nonline-mode=false\nwhite-list=true\nserver-port=25566\nprevent-proxy-connections=true\n");
        let s = settings_from(&m);
        assert_eq!(s.online_mode, Some(false));
        assert_eq!(s.white_list, Some(true));
        assert!(s.prevent_proxy_connections);
        let m2 = parse_properties("online-mode=yes\n");
        assert_eq!(settings_from(&m2).online_mode, None);
        // Wiki defaults + Java-properties `:` separator (audit L-N):
        // absent online-mode means true; `white-list: false` parses.
        let m3 = parse_properties("white-list: false\n");
        assert_eq!(settings_from(&m3).online_mode, Some(true));
        assert_eq!(settings_from(&m3).white_list, Some(false));
    }

    #[test]
    fn offline_uuid_is_v3_stable_and_case_sensitive() {
        let a = offline_uuid("Notch");
        assert_eq!(a, offline_uuid("Notch"));
        assert_eq!(a[6] >> 4, 0x3, "version nibble must be 3");
        assert_eq!(a[8] >> 6, 0b10, "variant must be RFC4122");
        assert_ne!(a, offline_uuid("notch"));
        assert_eq!(format_uuid(&a).len(), 36);
    }

    #[test]
    fn minecraft_hash_test_vectors() {
        // Vectors from the wiki Encryption article.
        assert_eq!(
            minecraft_server_hash("Notch", b"", b""),
            "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"
        );
        assert_eq!(
            minecraft_server_hash("jeb_", b"", b""),
            "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"
        );
        assert_eq!(
            minecraft_server_hash("simon", b"", b""),
            "88e16a1019277b15d58faf0541e11910eb756f6"
        );
    }

    #[tokio::test]
    async fn whitelist_false_never_reads_files() {
        // server_dir points at a nonexistent dir, but white-list=false would need
        // properties... use a temp dir with properties only; whitelist file absent.
        let dir = std::env::temp_dir().join(format!("fd-adm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("server.properties"),
            "online-mode=false\nwhite-list=false\n",
        )
        .unwrap();
        let cache = AdmissionCache::new();
        let mut cfg = BackendConfig {
            id: "t".into(),
            name: "T".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: 25565,
            local_port: 25566,
            transfer_host: "127.0.0.1".into(),
            server_dir: dir.display().to_string(),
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
        };
        assert!(matches!(
            cache.precheck(&cfg, "Anyone").await,
            Ok(Precheck::Skip)
        ));
        // Now flip to white-list=true with no whitelist.json -> fail closed.
        std::fs::write(
            dir.join("server.properties"),
            "online-mode=false\nwhite-list=true\n",
        )
        .unwrap();
        cfg.server_dir = dir.display().to_string();
        let cache2 = AdmissionCache::new();
        assert!(cache2.precheck(&cfg, "Anyone").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
