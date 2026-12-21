//! Minimal Minecraft Java wire primitives (clean-room, from documented protocol formats).
//! All reads are bounded: packet lengths are validated before allocation.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Per-protocol template (D-012 bare minimum + era layout flags), loaded
/// from the external profiles file (`profiles_file` in frontdoor.toml,
/// default `profiles.json`) — NOT compiled in. Adding/removing a version
/// is a file edit (or fully automatic, see `ensure_discovered`): no
/// recompile. IDs in a hand-written row come from that version's jar data
/// report / minecraft-data via tools/extract_profile.py; never copy
/// another row's numbers blindly. A backend's real protocol is learned
/// from its own status ping (`version.protocol` / `version.name`), which
/// also auto-creates a missing row: exact packet layout fetched from
/// minecraft-data when online, nearest-era derivation when offline,
/// always persisted to the profiles file and marked `auto_generated`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolProfile {
    pub protocol: i32,
    pub version_name: String,
    /// True for rows Front Door created itself from a status ping (instead
    /// of a verified extractor/hand-written row). Verify/correct with
    /// tools/extract_profile.py before trusting Transfer on that version.
    #[serde(default)]
    pub auto_generated: bool,
    pub handshake_intention: i32,
    pub status_response: i32,
    pub status_ping: i32,
    pub status_pong: i32,
    pub status_request: i32,
    pub login_disconnect: i32,
    /// -1 = packet absent in this protocol (online takeover unsupported).
    pub login_encryption_request: i32,
    pub login_success: i32,
    pub login_hello: i32,
    pub login_key: i32,
    pub login_acknowledged: i32,
    /// -1 = no configuration-phase packets in this protocol (pre-1.20.2).
    pub config_disconnect: i32,
    pub config_keep_alive: i32,
    /// -1 = no Transfer packet in this protocol (pre-1.20.5).
    pub config_transfer: i32,
    pub has_config_phase: bool,
    pub supports_transfer: bool,
    /// Mandatory UUID after the name in Login Start (1.20.2+). The
    /// 1.19.3–1.20.1 optional-UUID form is intentionally parsed as
    /// name-only (trailing bytes ignored; offline identity derived).
    pub login_start_has_uuid: bool,
    /// Number of optional fields after the name in Login Start that a
    /// client sends as presence bytes (0x00) when absent (1.19 era:
    /// 759=1 signature, 760=2 signature+UUID, 761-763=1 UUID). Listener
    /// parsing ignores trailing bytes; fabricated logins send that many
    /// 0x00 presence bytes so real backends parse cleanly.
    #[serde(default)]
    pub login_start_optional_fields: i32,
    pub login_success_session_id: bool,
    pub encryption_should_authenticate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfilesFile {
    profiles: Vec<ProtocolProfile>,
}

/// Last-resort template when the profiles file is empty: only the
/// state-defining universal packets (handshake/status ids are 0/1 in
/// every protocol) plus reconnect-fallback flags. Never used for a
/// verified version — auto-created rows are marked `auto_generated`.
fn universal_profile(protocol: i32, version_name: &str) -> ProtocolProfile {
    ProtocolProfile {
        protocol,
        version_name: if version_name.trim().is_empty() {
            protocol.to_string()
        } else {
            version_name.to_string()
        },
        auto_generated: true,
        handshake_intention: 0,
        status_response: 0,
        status_ping: 1,
        status_pong: 1,
        status_request: 0,
        login_disconnect: 0,
        login_encryption_request: 1,
        login_success: 2,
        login_hello: 0,
        login_key: 1,
        login_acknowledged: 3,
        config_disconnect: 2,
        config_keep_alive: 4,
        config_transfer: -1,
        has_config_phase: true,
        supports_transfer: false,
        login_start_has_uuid: true,
        login_start_optional_fields: 0,
        login_success_session_id: false,
        encryption_should_authenticate: true,
    }
}

fn validate_profile(p: &ProtocolProfile) -> Result<()> {
    if p.protocol <= 0 {
        bail!("profile protocol must be > 0, got {}", p.protocol);
    }
    if p.version_name.trim().is_empty() || p.version_name.len() > 64 {
        bail!("profile {}: version_name must be 1..=64 chars", p.protocol);
    }
    // -1 is the "packet absent" sentinel and is only meaningful for the
    // optional packets below; every other id must be a real (>= 0) id.
    let required = [
        ("handshake_intention", p.handshake_intention),
        ("status_response", p.status_response),
        ("status_ping", p.status_ping),
        ("status_pong", p.status_pong),
        ("status_request", p.status_request),
        ("login_disconnect", p.login_disconnect),
        ("login_success", p.login_success),
        ("login_hello", p.login_hello),
        ("login_key", p.login_key),
        ("login_acknowledged", p.login_acknowledged),
    ];
    for (name, id) in required {
        if id < 0 {
            bail!("profile {}: {name} must be >= 0, got {id}", p.protocol);
        }
    }
    let optional = [
        ("login_encryption_request", p.login_encryption_request),
        ("config_disconnect", p.config_disconnect),
        ("config_keep_alive", p.config_keep_alive),
        ("config_transfer", p.config_transfer),
    ];
    for (name, id) in optional {
        if id < -1 {
            bail!("profile {}: {name} must be >= -1, got {id}", p.protocol);
        }
    }
    // Cross-field consistency (audit L9): config-phase packet ids are
    // only meaningful with a config phase, and Transfer needs both the
    // phase and its id. (All shipped profiles.json rows satisfy this;
    // it guards hand-edited/generated rows from framing packet id -1.)
    if p.has_config_phase && (p.config_disconnect < 0 || p.config_keep_alive < 0) {
        bail!(
            "profile {}: has_config_phase requires config_disconnect and config_keep_alive >= 0",
            p.protocol
        );
    }
    if p.supports_transfer && (!p.has_config_phase || p.config_transfer < 0) {
        bail!(
            "profile {}: supports_transfer requires has_config_phase and config_transfer >= 0",
            p.protocol
        );
    }
    if p.login_start_optional_fields < 0 {
        bail!(
            "profile {}: login_start_optional_fields must be >= 0",
            p.protocol
        );
    }
    if p.login_start_has_uuid && p.login_start_optional_fields > 0 {
        bail!(
            "profile {}: login_start_has_uuid (mandatory) and login_start_optional_fields are mutually exclusive",
            p.protocol
        );
    }
    Ok(())
}

/// Runtime profile table: the profiles-file rows plus rows auto-created
/// from status-ping discovery. Rows are appended (atomically rewritten
/// to the backing file) the first time a backend reports a protocol
/// that has no row yet, so operators never hand-add version numbers.
pub struct ProfileTable {
    profiles: RwLock<Vec<ProtocolProfile>>,
    path: Option<PathBuf>,
}

impl ProfileTable {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading profiles file {}", path.display()))?;
        Self::parse(&text, Some(path.to_path_buf()))
    }

    pub fn parse(text: &str, path: Option<PathBuf>) -> Result<Self> {
        let file: ProfilesFile = serde_json::from_str(text).context("parsing profiles file")?;
        let mut seen = std::collections::HashSet::new();
        for p in &file.profiles {
            validate_profile(p)?;
            if !seen.insert(p.protocol) {
                bail!("duplicate profile for protocol {}", p.protocol);
            }
        }
        Ok(Self {
            profiles: RwLock::new(file.profiles),
            path,
        })
    }

    pub fn len(&self) -> usize {
        self.profiles.read().unwrap().len()
    }

    pub fn protocols(&self) -> Vec<i32> {
        self.profiles
            .read()
            .unwrap()
            .iter()
            .map(|p| p.protocol)
            .collect()
    }

    pub fn profile_for(&self, protocol: i32) -> Option<ProtocolProfile> {
        self.profiles
            .read()
            .unwrap()
            .iter()
            .find(|p| p.protocol == protocol)
            .cloned()
    }

    pub fn first(&self) -> Option<ProtocolProfile> {
        self.profiles.read().unwrap().first().cloned()
    }

    /// Derive a row for `protocol` from the nearest known era (greatest
    /// protocol below it, else smallest above, else the universal
    /// template). Packet IDs are copied from that neighbour — they are
    /// usually identical between adjacent releases but occasionally shift
    /// (e.g. Configuration Transfer 776=11 vs 777=12), hence the
    /// `auto_generated` marker and the warning log.
    pub fn derive_profile(&self, protocol: i32, version_name: &str) -> ProtocolProfile {
        let snapshot = self.profiles.read().unwrap().clone();
        let mut row = snapshot
            .iter()
            .filter(|p| p.protocol < protocol)
            .max_by_key(|p| p.protocol)
            .or_else(|| snapshot.iter().min_by_key(|p| p.protocol))
            .cloned()
            .unwrap_or_else(|| universal_profile(protocol, version_name));
        row.protocol = protocol;
        if !version_name.trim().is_empty() {
            row.version_name = version_name.to_string();
        }
        // Bound ping-supplied names (audit L8): status JSON strings can
        // be megabytes; validate_profile caps version_name at 64 chars.
        row.version_name = row.version_name.chars().take(64).collect();
        row.auto_generated = true;
        row
    }

    fn insert_persisted(&self, row: ProtocolProfile) -> ProtocolProfile {
        // Validate before persisting (audit L8/L9): an invalid derived
        // row stays memory-only (discovery must not break), but must
        // never reach the file — it would fail load validation at the
        // next start.
        let persistable = validate_profile(&row).is_ok();
        // Audit L-F: an invalid derived row must not be USED either
        // (e.g. config_disconnect=-1 would frame packet id -1) — fall
        // back to the universal template in memory, still unpersisted.
        let row = if persistable {
            row
        } else {
            tracing::warn!(
                protocol = row.protocol,
                version = %row.version_name,
                "auto-derived profile failed validation; using universal fallback in memory only (not persisted)"
            );
            let mut u = universal_profile(row.protocol, &row.version_name);
            u.auto_generated = true;
            u
        };
        let snapshot = {
            let mut g = self.profiles.write().unwrap();
            if let Some(existing) = g.iter().find(|p| p.protocol == row.protocol) {
                return existing.clone();
            }
            g.push(row.clone());
            g.clone()
        };
        tracing::warn!(
            protocol = row.protocol,
            version = %row.version_name,
            path = ?self.path,
            "auto-created protocol profile from status-ping discovery; \
             correct it with tools/extract_profile.py if hold/transfer misbehaves on this version"
        );
        if persistable {
            self.persist(&snapshot);
        }
        row
    }

    fn persist(&self, snapshot: &[ProtocolProfile]) {
        // Serialize persists (audit L8): concurrent discoveries take
        // consistent snapshots under the write lock, but interleaved
        // write+rename from two persists could still lose a row.
        static PERSIST_LOCK: Mutex<()> = Mutex::new(());
        let _guard = PERSIST_LOCK.lock().unwrap();
        let Some(path) = &self.path else { return };
        let text = match serde_json::to_string_pretty(&ProfilesFile {
            profiles: snapshot.to_vec(),
        }) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %e, "auto-created profile could not be serialized; keeping it in memory only");
                return;
            }
        };
        // Unique tmp name per persist (audit L8): a pid-only name let
        // concurrent persists clobber each other's temp file.
        static PERSIST_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = PERSIST_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = PathBuf::from(format!(
            "{}.tmp{}-{}",
            path.display(),
            std::process::id(),
            seq
        ));
        let write = (|| -> Result<()> {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(&tmp, &text)?;
            let f = std::fs::OpenOptions::new().read(true).open(&tmp)?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        })();
        if let Err(e) = write {
            tracing::warn!(path = %path.display(), error = %e, "auto-created profile could not be persisted to the profiles file; keeping it in memory only");
        }
    }

    /// Ensure a profile exists for a ping-discovered protocol without any
    /// network use (nearest-era derivation). Used by tests; production
    /// discovery goes through `ensure_discovered` (fetch first).
    #[allow(dead_code)]
    pub fn ensure_derived(&self, protocol: i32, version_name: &str) -> Option<ProtocolProfile> {
        if protocol <= 0 {
            return None;
        }
        if let Some(p) = self.profile_for(protocol) {
            return Some(p);
        }
        let row = self.derive_profile(protocol, version_name);
        Some(self.insert_persisted(row))
    }

    /// Ensure a profile exists for a ping-discovered protocol, fetching
    /// the exact packet layout from minecraft-data first (keyed by the
    /// version name the backend itself reported). Falls back to
    /// nearest-era derivation when offline or the version is unknown
    /// to minecraft-data. Either way the row is persisted to the
    /// profiles file, so this happens at most once per protocol.
    pub async fn ensure_discovered(
        &self,
        protocol: i32,
        version_name: &str,
    ) -> Option<ProtocolProfile> {
        if protocol <= 0 {
            return None;
        }
        if let Some(p) = self.profile_for(protocol) {
            return Some(p);
        }
        let fetched = fetch_md_profile(version_name, protocol).await;
        // Another backend may have provisioned this protocol meanwhile.
        if let Some(p) = self.profile_for(protocol) {
            return Some(p);
        }
        let row = match fetched {
            Some(mut r) => {
                r.auto_generated = true;
                r
            }
            None => self.derive_profile(protocol, version_name),
        };
        Some(self.insert_persisted(row))
    }
}

/// Parse a minecraft-data `protocol.json` document into a profile row.
/// Mirrors `md_profile()` in tools/extract_profile.py. Returns `None`
/// when the core login packets cannot be identified (caller falls back
/// to nearest-era derivation).
pub fn md_profile_from_value(version: &str, protocol: i32, doc: &Value) -> Option<ProtocolProfile> {
    fn mapper(doc: &Value, state: &str, direction: &str) -> HashMap<String, i32> {
        let mut out = HashMap::new();
        let Some(packet) = doc
            .get(state)
            .and_then(|s| s.get(direction))
            .and_then(|d| d.get("types"))
            .and_then(|t| t.get("packet"))
        else {
            return out;
        };
        // ["container", [{name: "name", type: ["mapper", {mappings}]}]]
        let Some(fields) = packet.get(1).and_then(|v| v.as_array()) else {
            return out;
        };
        for field in fields {
            if field.get("name").and_then(|v| v.as_str()) == Some("name") {
                if let Some(mappings) = field
                    .get("type")
                    .and_then(|t| t.get(1))
                    .and_then(|m| m.get("mappings"))
                    .and_then(|m| m.as_object())
                {
                    for (hex, name) in mappings {
                        if let Some(name) = name.as_str() {
                            let id = i32::from_str_radix(hex.trim_start_matches("0x"), 16).ok();
                            if let Some(id) = id {
                                out.insert(name.to_string(), id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn pid(m: &HashMap<String, i32>, names: &[&str]) -> Option<i32> {
        names.iter().find_map(|n| m.get(*n).copied())
    }

    fn fields_of(
        doc: &Value,
        state: &str,
        direction: &str,
        type_name: &str,
    ) -> Vec<(String, String)> {
        let Some(entry) = doc
            .get(state)
            .and_then(|s| s.get(direction))
            .and_then(|d| d.get("types"))
            .and_then(|t| t.get(type_name))
        else {
            return Vec::new();
        };
        let Some(container) = entry.get(1).and_then(|v| v.as_array()) else {
            return Vec::new();
        };
        container
            .iter()
            .filter_map(|f| {
                Some((
                    f.get("name")?.as_str()?.to_string(),
                    f.get("type").map(|t| t.to_string()).unwrap_or_default(),
                ))
            })
            .collect()
    }

    let login_c = mapper(doc, "login", "toClient");
    let login_s = mapper(doc, "login", "toServer");
    let status_c = mapper(doc, "status", "toClient");
    let status_s = mapper(doc, "status", "toServer");
    let has_config = doc.get("configuration").is_some();
    let (config_c, config_s) = if has_config {
        (
            mapper(doc, "configuration", "toClient"),
            mapper(doc, "configuration", "toServer"),
        )
    } else {
        (HashMap::new(), HashMap::new())
    };
    let _ = &config_s;

    let login_success = pid(&login_c, &["success", "login_finished"])?;
    let login_hello = pid(&login_s, &["login_start", "hello"])?;
    let login_disconnect = pid(&login_c, &["disconnect", "login_disconnect"])?;
    let transfer = pid(&config_c, &["transfer"]);
    let status_ping = pid(&status_s, &["ping", "ping_request"]).unwrap_or(1);

    let start_fields = fields_of(doc, "login", "toServer", "packet_login_start");
    // Mandatory UUID field only: the 1.19.3-1.20.1 optional-UUID form
    // (`["option", "UUID"]` with a presence byte) is parsed as name-only
    // by the listener (trailing optional bytes are ignored; identity is
    // offline-derived), so it must NOT set this flag.
    let login_start_has_uuid = start_fields.iter().any(|(n, t)| {
        (n.to_lowercase().contains("uuid") || t.to_lowercase().contains("uuid"))
            && !t.to_lowercase().contains("option")
    });
    let login_start_optional_fields = start_fields
        .iter()
        .filter(|(_, t)| t.to_lowercase().contains("option"))
        .count() as i32;
    let success_fields = fields_of(doc, "login", "toClient", "packet_success");
    let login_success_session_id = success_fields
        .iter()
        .any(|(n, _)| n.to_lowercase().contains("session"));
    let enc_fields = fields_of(doc, "login", "toClient", "packet_encryption_begin");
    let encryption_should_authenticate = enc_fields
        .iter()
        .any(|(n, _)| n.to_lowercase().contains("shouldauthenticate"));

    Some(ProtocolProfile {
        protocol,
        version_name: version.to_string(),
        auto_generated: true,
        handshake_intention: 0,
        status_response: pid(&status_c, &["server_info", "response", "status_response"])
            .unwrap_or(0),
        status_ping,
        status_pong: pid(&status_c, &["ping_response", "pong_response", "ping"])
            .unwrap_or(status_ping),
        status_request: pid(&status_s, &["request", "status_request"]).unwrap_or(0),
        login_disconnect,
        login_encryption_request: pid(&login_c, &["encryption_begin", "hello"]).unwrap_or(-1),
        login_success,
        login_hello,
        login_key: pid(&login_s, &["encryption_begin", "key"]).unwrap_or(0),
        login_acknowledged: pid(&login_s, &["login_acknowledged", "acknowledge"]).unwrap_or(3),
        config_disconnect: pid(&config_c, &["disconnect"]).unwrap_or(-1),
        config_keep_alive: pid(&config_c, &["keep_alive"]).unwrap_or(-1),
        config_transfer: transfer.unwrap_or(-1),
        has_config_phase: has_config,
        supports_transfer: transfer.is_some(),
        login_start_has_uuid,
        login_start_optional_fields,
        login_success_session_id,
        encryption_should_authenticate,
    })
}

/// Fetch + parse minecraft-data for a ping-reported version name.
/// Returns `None` on any failure (offline, unknown version, shape
/// mismatch) — the caller derives instead. This is the only network use
/// in the profile path, at most once per newly discovered protocol.
async fn fetch_md_profile(version_name: &str, protocol: i32) -> Option<ProtocolProfile> {
    let version = version_name.trim();
    let sane = !version.is_empty()
        && version.len() <= 32
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !sane {
        return None;
    }
    let url = format!(
        "https://raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/{version}/protocol.json"
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let doc: Value = resp.json().await.ok()?;
    md_profile_from_value(version, protocol, &doc)
}

static TABLE: OnceLock<ProfileTable> = OnceLock::new();

fn load_default_table() -> Result<ProfileTable> {
    if let Ok(path) = std::env::var("FRONTDOOR_PROFILES") {
        return ProfileTable::load(Path::new(&path));
    }
    let mut candidates = vec![PathBuf::from("profiles.json")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("profiles.json"));
        }
    }
    for candidate in &candidates {
        if candidate.is_file() {
            return ProfileTable::load(candidate);
        }
    }
    bail!("no profiles file found (set profiles_file in frontdoor.toml or FRONTDOOR_PROFILES)")
}

/// Initialise the global profile table from the configured profiles
/// file. Called once at startup; a missing/invalid file is fatal there
/// (an explicit deployment file must never be silently ignored).
pub fn init_profiles_file(path: &Path) -> Result<usize> {
    let table = ProfileTable::load(path)
        .with_context(|| format!("loading profiles file {}", path.display()))?;
    let count = table.len();
    TABLE
        .set(table)
        .map_err(|_| anyhow::anyhow!("protocol profiles already initialised"))?;
    Ok(count)
}

/// The global profile table. Lazily loads the default profiles file
/// when `init_profiles_file` was not called (unit tests); an absent
/// file yields an empty table (status still works via universal ids,
/// hold requires discovered/auto-created rows).
pub fn table() -> &'static ProfileTable {
    TABLE.get_or_init(|| match load_default_table() {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, "no profiles file loaded; protocols will be auto-created from status pings");
            ProfileTable {
                profiles: RwLock::new(Vec::new()),
                path: None,
            }
        }
    })
}

pub fn profile_for(protocol: i32) -> Option<ProtocolProfile> {
    table().profile_for(protocol)
}

#[allow(dead_code)] // retained table accessor; probe_protocol now uses -1 (wiki convention)
pub fn first_profile() -> Option<ProtocolProfile> {
    table().first()
}

/// Ensure a profile row exists for a ping-discovered protocol
/// (minecraft-data fetch, then nearest-era derivation; persisted to
/// the profiles file). See `ProfileTable::ensure_discovered`.
pub async fn ensure_profile_discovered(
    protocol: i32,
    version_name: &str,
) -> Option<ProtocolProfile> {
    table().ensure_discovered(protocol, version_name).await
}

pub fn encode_varint(value: i32, out: &mut Vec<u8>) {
    // Logical shift on the unsigned view: arithmetic >> on negatives never reaches 0.
    let mut v = value as u32;
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

pub fn varint_bytes(value: i32) -> Vec<u8> {
    let mut v = Vec::with_capacity(5);
    encode_varint(value, &mut v);
    v
}

pub fn mc_string(s: &str) -> Vec<u8> {
    let mut out = varint_bytes(s.len() as i32);
    out.extend_from_slice(s.as_bytes());
    out
}

pub fn prefixed_bytes(b: &[u8]) -> Vec<u8> {
    let mut out = varint_bytes(b.len() as i32);
    out.extend_from_slice(b);
    out
}

/// Frame a packet: VarInt(length = id + payload) ‖ VarInt(id) ‖ payload.
pub fn frame(packet_id: i32, payload: &[u8]) -> Vec<u8> {
    let mut body = varint_bytes(packet_id);
    body.extend_from_slice(payload);
    let mut out = varint_bytes(body.len() as i32);
    out.extend_from_slice(&body);
    out
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub id: i32,
    /// Payload bytes after the packet id.
    pub data: Vec<u8>,
    /// Full packet as read (length prefix + id + payload), for transparent relay.
    pub raw: Vec<u8>,
}

/// Read one framed packet. `max_len` bounds the announced body length and is
/// checked *before* allocating the body buffer.
pub async fn read_packet<R: AsyncRead + Unpin>(reader: &mut R, max_len: usize) -> Result<Packet> {
    read_packet_prefixed(reader, None, max_len).await
}

/// Like `read_packet`, but the first length byte was already consumed
/// (used to peek at the stream's first byte for legacy-ping detection).
/// The returned `raw` still includes that byte.
pub async fn read_packet_prefixed<R: AsyncRead + Unpin>(
    reader: &mut R,
    first_byte: Option<u8>,
    max_len: usize,
) -> Result<Packet> {
    let mut prefix: Vec<u8> = Vec::with_capacity(5);
    let mut len: i32 = 0;
    let mut shift = 0u32;
    let mut pending_first = first_byte;
    loop {
        let byte_val: u8 = if let Some(b) = pending_first.take() {
            b
        } else {
            let mut byte = [0u8; 1];
            let n = reader.read(&mut byte).await?;
            if n == 0 {
                bail!("eof while reading packet length");
            }
            byte[0]
        };
        prefix.push(byte_val);
        let byte = [byte_val];
        if prefix.len() > 5 {
            bail!("varint packet length too long");
        }
        len |= ((byte[0] & 0x7f) as i32) << shift;
        shift += 7;
        if byte[0] & 0x80 == 0 {
            break;
        }
        if shift >= 35 {
            bail!("varint packet length overflow");
        }
    }
    if len <= 0 {
        bail!("invalid packet length {len}");
    }
    if len as usize > max_len {
        bail!("packet length {len} exceeds max {max_len}");
    }
    let mut body = vec![0u8; len as usize];
    reader.read_exact(&mut body).await?;
    let mut cur = Cursor::new(&body);
    let id = cur.varint()?;
    let data = body[cur.pos..].to_vec();
    let mut raw = prefix;
    raw.extend_from_slice(&body);
    Ok(Packet { id, data, raw })
}

/// Cursor over a packet payload with bounded, checked readers.
#[derive(Debug, Clone)]
pub struct Cursor<'a> {
    buf: &'a [u8],
    pub pos: usize,
}

#[allow(dead_code)] // i64/boolean readers are used by upcoming packet handlers (M8)
impl<'a> Cursor<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            bail!("packet truncated: need {n}, have {}", self.remaining());
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn varint(&mut self) -> Result<i32> {
        let mut value: i32 = 0;
        let mut shift = 0u32;
        loop {
            if self.pos >= self.buf.len() {
                bail!("eof in varint");
            }
            let byte = self.buf[self.pos];
            self.pos += 1;
            if shift >= 35 {
                bail!("varint too long");
            }
            value |= ((byte & 0x7f) as i32) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        Ok(value)
    }

    pub fn string(&mut self, max_chars: usize) -> Result<String> {
        let len = self.varint()?;
        if len < 0 || len as usize > max_chars * 3 {
            bail!("string length {len} out of bounds (max_chars {max_chars})");
        }
        let bytes = self.take(len as usize)?;
        let s =
            std::str::from_utf8(bytes).map_err(|e| anyhow::anyhow!("invalid utf-8 string: {e}"))?;
        Ok(s.to_string())
    }

    pub fn prefixed_bytes(&mut self, max_len: usize) -> Result<Vec<u8>> {
        let len = self.varint()?;
        if len < 0 || len as usize > max_len {
            bail!("prefixed bytes length {len} out of bounds (max {max_len})");
        }
        Ok(self.take(len as usize)?.to_vec())
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn i64(&mut self) -> Result<i64> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn boolean(&mut self) -> Result<bool> {
        let b = self.take(1)?;
        Ok(b[0] != 0)
    }

    pub fn uuid_bytes(&mut self) -> Result<[u8; 16]> {
        let b = self.take(16)?;
        Ok(b.try_into().unwrap())
    }
}

/// Format 16 bytes as a canonical dashed UUID string.
pub fn format_uuid(bytes: &[u8; 16]) -> String {
    let h: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        h[0..4].join(""),
        h[4..6].join(""),
        h[6..8].join(""),
        h[8..10].join(""),
        h[10..16].join("")
    )
}

/// Minimal NBT STRING tag encoding (empty name), as used for modern
/// Text Component values in Configuration disconnects.
/// Assumption to re-verify against a real 26.2 client (see docs/WIKI-RESEARCH.md);
/// a malformed reason still results in a disconnect, which is the safe failure mode.
pub fn nbt_string_component(text: &str) -> Vec<u8> {
    // NBT string lengths are u16: truncate on a char boundary instead of wrapping.
    let mut truncated = String::new();
    for ch in text.chars() {
        if truncated.len() + ch.len_utf8() > 65535 {
            break;
        }
        truncated.push(ch);
    }
    let mut out = Vec::with_capacity(truncated.len() + 5);
    out.push(0x08); // TAG_String
    out.extend_from_slice(&0u16.to_be_bytes()); // empty name
    out.extend_from_slice(&(truncated.len() as u16).to_be_bytes());
    out.extend_from_slice(truncated.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn varint_roundtrip() {
        for v in [0, 1, 127, 128, 25565, -1, i32::MIN, i32::MAX] {
            let bytes = varint_bytes(v);
            let mut c = Cursor::new(&bytes);
            assert_eq!(c.varint().unwrap(), v, "v={v}");
        }
    }

    #[tokio::test]
    async fn packet_roundtrip_and_bounds() {
        let framed = frame(0, &mc_string("hello"));
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(framed.clone()));
        let pkt = read_packet(&mut reader, 1024).await.unwrap();
        assert_eq!(pkt.id, 0);
        assert_eq!(pkt.raw, framed);
        let mut c = Cursor::new(&pkt.data);
        assert_eq!(c.string(16).unwrap(), "hello");

        // Oversized announced length must be rejected before allocation.
        let mut evil = varint_bytes(2_000_000);
        evil.extend_from_slice(&[0u8; 4]);
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(evil));
        assert!(read_packet(&mut reader, 1024).await.is_err());
    }

    #[tokio::test]
    async fn duplex_write_read() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        a.write_all(&frame(3, &mc_string("x"))).await.unwrap();
        let pkt = read_packet(&mut b, 1024).await.unwrap();
        assert_eq!(pkt.id, 3);
    }

    fn sample_row(protocol: i32, transfer: i32) -> ProtocolProfile {
        ProtocolProfile {
            protocol,
            version_name: format!("v{protocol}"),
            auto_generated: false,
            handshake_intention: 0,
            status_response: 0,
            status_ping: 1,
            status_pong: 1,
            status_request: 0,
            login_disconnect: 0,
            login_encryption_request: 1,
            login_success: 2,
            login_hello: 0,
            login_key: 1,
            login_acknowledged: 3,
            config_disconnect: 2,
            config_keep_alive: 4,
            config_transfer: transfer,
            has_config_phase: true,
            supports_transfer: true,
            login_start_has_uuid: true,
            login_start_optional_fields: 0,
            login_success_session_id: true,
            encryption_should_authenticate: true,
        }
    }

    #[test]
    fn profiles_file_roundtrip_and_validation() {
        let mut enc_absent = sample_row(778, 12);
        enc_absent.login_encryption_request = -1; // absent-packet sentinel is legal here
        let text = serde_json::to_string(&ProfilesFile {
            profiles: vec![sample_row(776, 11), enc_absent],
        })
        .unwrap();
        let table = ProfileTable::parse(&text, None).unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(table.profile_for(776).unwrap().config_transfer, 11);
        assert_eq!(table.profile_for(778).unwrap().login_encryption_request, -1);
        assert!(table.profile_for(999).is_none());

        // Duplicate protocol numbers are rejected.
        let dup = serde_json::to_string(&ProfilesFile {
            profiles: vec![sample_row(776, 11), sample_row(776, 12)],
        })
        .unwrap();
        assert!(ProfileTable::parse(&dup, None).is_err());

        // Unknown fields are rejected (typos must fail loudly).
        let typo = text.replacen("{\"protocol\":776,", "{\"protocol\":776,\"bogus\":1,", 1);
        assert!(ProfileTable::parse(&typo, None).is_err());

        // Empty version name / negative required ids are rejected.
        let mut bad = sample_row(776, 11);
        bad.version_name = String::new();
        let bad_text = serde_json::to_string(&ProfilesFile {
            profiles: vec![bad],
        })
        .unwrap();
        assert!(ProfileTable::parse(&bad_text, None).is_err());
        let mut bad2 = sample_row(776, 11);
        bad2.status_response = -1;
        let bad2_text = serde_json::to_string(&ProfilesFile {
            profiles: vec![bad2],
        })
        .unwrap();
        assert!(ProfileTable::parse(&bad2_text, None).is_err());
    }

    #[test]
    fn derive_and_persist_auto_profile() {
        let unique = format!(
            "fd-profiles-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profiles.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&ProfilesFile {
                profiles: vec![sample_row(776, 11)],
            })
            .unwrap(),
        )
        .unwrap();

        let table = ProfileTable::load(&path).unwrap();
        // Existing protocol: returned as-is, not marked generated.
        let existing = table.ensure_derived(776, "26.2").unwrap();
        assert!(!existing.auto_generated);
        assert_eq!(table.len(), 1);
        // Unknown protocol (as a status ping would report): derived from
        // the nearest era (776) and persisted to the profiles file.
        let made = table.ensure_derived(777, "26.3").unwrap();
        assert_eq!(made.protocol, 777);
        assert_eq!(made.version_name, "26.3");
        assert!(made.auto_generated);
        assert_eq!(made.config_transfer, 11); // copied from 776 — unverified by design
        assert_eq!(table.len(), 2);

        let reloaded = ProfileTable::load(&path).unwrap();
        assert_eq!(reloaded.len(), 2);
        let persisted = reloaded.profile_for(777).unwrap();
        assert!(persisted.auto_generated);
        assert_eq!(persisted.version_name, "26.3");
        // Invalid protocols never auto-create.
        assert!(table.ensure_derived(0, "x").is_none());
        assert!(table.ensure_derived(-5, "x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn md_profile_from_value_fixture() {
        fn container(fields: &[(&str, &str)]) -> Value {
            serde_json::json!([
                "container",
                fields
                    .iter()
                    .map(|(n, t)| serde_json::json!({"name": n, "type": t}))
                    .collect::<Vec<_>>()
            ])
        }
        fn packet_value(mappings: &[(&str, i32)]) -> Value {
            let map: serde_json::Map<String, Value> = mappings
                .iter()
                .map(|(name, id)| (format!("0x{:02x}", id), serde_json::json!(name)))
                .collect();
            serde_json::json!(["container", [{"name": "name", "type": ["mapper", {"type": "varint", "mappings": map}]}]])
        }
        fn types_with(packet: Value, extra: &[(&str, Value)]) -> serde_json::Map<String, Value> {
            let mut m = serde_json::Map::new();
            m.insert("packet".to_string(), packet);
            for (k, v) in extra {
                m.insert(k.to_string(), v.clone());
            }
            m
        }

        let login_c = types_with(
            packet_value(&[
                ("disconnect", 0),
                ("encryption_begin", 1),
                ("success", 2),
                ("compress", 3),
            ]),
            &[
                ("packet_disconnect", container(&[])),
                (
                    "packet_encryption_begin",
                    container(&[
                        ("serverId", "pstring"),
                        ("publicKey", "buffer"),
                        ("verifyToken", "buffer"),
                        ("shouldAuthenticate", "bool"),
                    ]),
                ),
                (
                    "packet_success",
                    container(&[("uuid", "uuid"), ("name", "pstring"), ("sessionId", "uuid")]),
                ),
            ],
        );
        let login_s = types_with(
            packet_value(&[
                ("login_start", 0),
                ("encryption_begin", 1),
                ("login_acknowledged", 3),
            ]),
            &[(
                "packet_login_start",
                container(&[("name", "pstring"), ("uuid", "uuid")]),
            )],
        );
        let status_c = types_with(
            packet_value(&[("server_info", 0), ("ping_response", 1)]),
            &[],
        );
        let status_s = types_with(packet_value(&[("request", 0), ("ping", 1)]), &[]);
        let config_c = types_with(
            packet_value(&[("disconnect", 2), ("keep_alive", 4), ("transfer", 12)]),
            &[],
        );
        let config_s = types_with(
            packet_value(&[
                ("client_information", 0),
                ("finish_configuration", 3),
                ("keep_alive", 4),
            ]),
            &[],
        );
        let doc = serde_json::json!({
            "login": {"toClient": {"types": login_c}, "toServer": {"types": login_s}},
            "status": {"toClient": {"types": status_c}, "toServer": {"types": status_s}},
            "configuration": {"toClient": {"types": config_c}, "toServer": {"types": config_s}},
        });
        let row = md_profile_from_value("26.3", 777, &doc).expect("fixture must parse");
        assert_eq!(row.protocol, 777);
        assert_eq!(row.version_name, "26.3");
        assert!(row.auto_generated);
        assert_eq!(row.login_success, 2);
        assert_eq!(row.login_hello, 0);
        assert_eq!(row.login_encryption_request, 1);
        assert_eq!(row.login_key, 1);
        assert_eq!(row.status_response, 0);
        assert_eq!(row.status_pong, 1);
        assert_eq!(row.config_transfer, 12);
        assert!(row.has_config_phase && row.supports_transfer);
        assert!(row.login_start_has_uuid);
        assert!(row.login_success_session_id);
        assert!(row.encryption_should_authenticate);

        // Optional-UUID era variant (1.19.3-1.20.1): not mandatory, one
        // optional field (presence byte) instead.
        let mut doc_opt = doc.clone();
        doc_opt["login"]["toServer"]["types"]["packet_login_start"] = serde_json::json!(
            ["container", [
                {"name": "username", "type": "string"},
                {"name": "playerUUID", "type": ["option", "UUID"]}
            ]]
        );
        let row_opt = md_profile_from_value("1.20.1", 763, &doc_opt).unwrap();
        assert!(!row_opt.login_start_has_uuid);
        assert_eq!(row_opt.login_start_optional_fields, 1);

        // No identifiable login success packet -> None (caller derives).
        let broken = serde_json::json!({
            "login": {"toClient": {"types": types_with(packet_value(&[("disconnect", 0)]), &[])},
                      "toServer": {"types": types_with(packet_value(&[("login_start", 0)]), &[])}}
        });
        assert!(md_profile_from_value("x", 1, &broken).is_none());
    }
}
