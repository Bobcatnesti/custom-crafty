use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftyConfig {
    /// Base URL of the Crafty API, e.g. https://192.168.1.244:8444 (no trailing slash needed).
    pub base_url: String,
    /// File containing the scoped API bearer token (mode 0600, outside the repo). Read at startup, never logged.
    pub token_file: String,
    /// Dev-only escape hatch for Crafty's self-signed cert on loopback/LAN installs.
    /// Default false (verify TLS). Never enable for a non-loopback base URL in production.
    #[serde(default)]
    pub allow_insecure_tls: bool,
    /// Coupled shutdown: exit cleanly (code 0) if Crafty is unreachable
    /// continuously for this many seconds. 0 (default) disables the
    /// coupling — Front Door keeps serving sleeping status (and retrying
    /// wakes) while Crafty is down. Pair a non-zero value with a
    /// supervisor whose restart policy only restarts on failure
    /// (e.g. systemd `Restart=on-failure`): a clean coupled exit then
    /// stays down until Crafty — and Front Door — are started again.
    #[serde(default)]
    pub exit_when_unreachable_secs: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsConfig {
    #[serde(default = "default_max_total_connections")]
    pub max_total_connections: usize,
    /// Max players simultaneously held in the waiting (starting) queue per backend.
    #[serde(default = "default_max_waiting_per_backend")]
    pub max_waiting_per_backend: usize,
}

fn default_max_total_connections() -> usize {
    1000
}

fn default_max_waiting_per_backend() -> usize {
    50
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_total_connections: default_max_total_connections(),
            max_waiting_per_backend: default_max_waiting_per_backend(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BackendConfig {
    /// Stable local identifier, unique within this Front Door (e.g. "survival").
    pub id: String,
    /// Human-readable name shown in logs/status.
    pub name: String,
    /// Crafty server UUID this backend maps to.
    pub crafty_server_id: String,
    /// Public port this Front Door listens on. The connecting port identifies the backend.
    pub public_port: u16,
    /// Localhost port the real Minecraft server listens on.
    pub local_port: u16,
    /// Host/IP sent to clients in Transfer packets (the address players use to reach us).
    pub transfer_host: String,
    /// Host filesystem path of this server's Crafty server directory
    /// (for server.properties / whitelist.json). Required when white-list=true.
    #[serde(default)]
    pub server_dir: String,
    /// Same-host deployment (default true): the Minecraft server binds
    /// 127.0.0.1 only, and the properties journal applies server-ip=127.0.0.1
    /// on enable. Set false when the backend runs in Docker with its port
    /// published to the host — then server-ip must stay blank (all container
    /// interfaces) or the published port can no longer reach the server.
    #[serde(default = "default_true")]
    pub loopback_bind: bool,
    /// Port written to `server-port` in server.properties (the port the
    /// Minecraft process binds inside its own namespace). 0 (default) means
    /// "same as local_port" (same-host deployments). For Docker-published
    /// backends where the host port differs from the container port, set this
    /// to the container port (e.g. local_port=25570 published to bind_port=25565).
    #[serde(default)]
    pub bind_port: u16,
    /// Bedrock (RakNet/UDP) public port this Front Door listens on for
    /// server-list pings and connections. 0 = Bedrock disabled for this
    /// backend (Java-only). Set e.g. 19132 for a Bedrock backend.
    #[serde(default)]
    pub public_udp_port: u16,
    /// Host UDP port reaching the Bedrock backend. 0 = same as
    /// `public_udp_port` (same-host). For Docker-published Bedrock,
    /// set this to the host-published UDP port.
    #[serde(default)]
    pub local_udp_port: u16,
    /// Optional specific IP for the public listeners (TCP Java +
    /// Bedrock UDP/TCP) instead of 0.0.0.0. Binding only the LAN IP
    /// (e.g. "192.168.1.244") avoids colliding with Docker's loopback
    /// publishes on the same port number, so `public_port` can equal
    /// the backend's own port (`<device IP>:25600 -> localhost:25600`).
    /// None = 0.0.0.0 (all interfaces).
    #[serde(default)]
    pub public_bind: Option<String>,
    /// Optional seed for this backend's Minecraft protocol version.
    /// Normally left unset: the backend's real protocol + version name
    /// are discovered from its own status ping (`version.protocol` /
    /// `version.name`) and take precedence over any seed. A seed only
    /// labels the sleeping status before the first successful ping.
    #[serde(default)]
    pub protocol_version: Option<i32>,
    /// Optional seed version name for sleeping status (see
    /// `protocol_version`); ping-discovered names win when available.
    #[serde(default)]
    pub server_version_name: Option<String>,
    /// Last-resort player cap seed for sleeping status. The backend's own
    /// limit wins whenever known: live/last-seen ping `players.max` first,
    /// then `max-players` in its server.properties; this value only applies
    /// when neither is available. (Sleeping `players.online` is always 0.)
    #[serde(default = "default_max_players")]
    pub max_players: u32,
    /// Optional MOTD override for the sleeping status description.
    #[serde(default)]
    pub motd: Option<String>,
    /// Seconds to wait for a backend to answer status pings after a wake request.
    #[serde(default = "default_wake_timeout_secs")]
    pub wake_timeout_secs: u64,
    /// Seconds with zero active connections after which an idle backend is stopped via Crafty.
    #[serde(default = "default_idle_timeout_secs")]
    pub idle_timeout_secs: u64,
    /// Master switch for idle auto-shutdown. When false, backends are never
    /// idle-stopped by the Front Door (idle_timeout_secs is then ignored).
    #[serde(default = "default_true")]
    pub auto_shutdown: bool,
}

fn default_true() -> bool {
    true
}

fn default_max_players() -> u32 {
    20
}

fn default_wake_timeout_secs() -> u64 {
    300
}

fn default_idle_timeout_secs() -> u64 {
    300
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RuntimeConfig {
    /// Tokio worker threads. 0 = auto (num CPUs, the default). Raise only if
    /// measured CPU saturation under full concurrency demands it (worst-case knob).
    #[serde(default)]
    pub worker_threads: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminConfig {
    /// Admin API bind address. `None` (the default) disables the admin API.
    /// A `token_file` is required for every bind (enforced in validation).
    #[serde(default)]
    pub bind: Option<String>,
    #[serde(default = "default_admin_port")]
    pub port: u16,
    /// File (0600) holding the admin bearer token. When set, every admin
    /// request must present `Authorization: Bearer <token>`.
    #[serde(default)]
    pub token_file: Option<String>,
}

fn default_admin_port() -> u16 {
    26565
}

impl Default for AdminConfig {
    fn default() -> Self {
        Self {
            bind: None,
            port: default_admin_port(),
            token_file: None,
        }
    }
}

/// Auto-enrollment defaults (D-018): when enabled, `POST /backends/auto-register`
/// (called by the Crafty handler when a user flips the switch on for a server
/// the Front Door has never seen) allocates ports and registers the backend
/// from Crafty-record hints. Disabled by default.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Host/IP written into Transfer packets for auto-enrolled backends
    /// (must be reachable by players — LAN IP for LAN clients).
    #[serde(default = "default_transfer_host")]
    pub transfer_host: String,
    /// Deployment shape: true = same-host (backend binds loopback on its
    /// hinted port); false = Docker-published (a fresh bind port is allocated
    /// and journaled into server.properties, expecting a matching host
    /// loopback publish range such as 25600-25699 → 25600-25699).
    #[serde(default = "default_true")]
    pub loopback_bind: bool,
    #[serde(default = "default_public_port_base")]
    pub public_port_base: u16,
    #[serde(default = "default_bind_port_base")]
    pub bind_port_base: u16,
    /// Optional specific IP for auto-enrolled public listeners. When set,
    /// the public port equals the allocated bind port (players type the
    /// server's own port number on this IP; no host bind collision with
    /// loopback publishes). Unset = legacy disjoint public pool.
    #[serde(default)]
    pub public_bind: Option<String>,
    /// Port strategy for auto-enrolled backends:
    /// - `"allocate"` (default, legacy): Front Door allocates bind/public
    ///   ports from the pools below and journals `server-port` to the
    ///   allocated bind port.
    /// - `"crafty"`: Crafty is the source of truth — bind and public
    ///   ports follow the Crafty record port (`bind_port_hint`), the
    ///   journal writes back that same value (no port change), and the
    ///   local target is the same number (operator publishes it on host
    ///   loopback, e.g. `127.0.0.1:25570:25565` for record port 25565,
    ///   or an identity range). Front Door is then only wake-on-join +
    ///   idle-stop around Crafty's own port assignment.
    #[serde(default = "default_port_mode")]
    pub port_mode: String,
    /// Optional protocol seed for auto-enrolled backends (normally unset:
    /// discovered by status ping after the backend first runs).
    #[serde(default)]
    pub protocol_version: Option<i32>,
    #[serde(default)]
    pub version_name: Option<String>,
}

fn default_transfer_host() -> String {
    "127.0.0.1".into()
}

fn default_port_mode() -> String {
    "allocate".to_string()
}

fn default_public_port_base() -> u16 {
    // Disjoint from the bind/local publish range below: the public listener
    // binds on the host itself, so it must never collide with a Docker
    // published port (which also binds the host port).
    25700
}

fn default_bind_port_base() -> u16 {
    25600
}

impl Default for EnrollConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            transfer_host: default_transfer_host(),
            loopback_bind: true,
            public_port_base: default_public_port_base(),
            bind_port_base: default_bind_port_base(),
            public_bind: None,
            port_mode: default_port_mode(),
            protocol_version: None,
            version_name: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontDoorConfig {
    #[serde(default)]
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub admin: AdminConfig,
    #[serde(default)]
    pub enroll: EnrollConfig,
    pub crafty: CraftyConfig,
    #[serde(default)]
    pub limits: LimitsConfig,
    /// Persisted registry state file (relative to the working directory if not absolute).
    #[serde(default = "default_state_file")]
    pub state_file: String,
    /// External protocol-profiles file (packet IDs/flags per Minecraft
    /// protocol; add/remove versions here without recompiling). Relative
    /// paths resolve against the config file's directory first, then the
    /// working directory. Backends' protocols are discovered by status
    /// ping and missing rows are auto-created in this file.
    #[serde(default = "default_profiles_file")]
    pub profiles_file: String,
    pub backends: Vec<BackendConfig>,
}

fn default_state_file() -> String {
    "frontdoor-state.json".to_string()
}

fn default_profiles_file() -> String {
    "profiles.json".to_string()
}

fn url_host(base_url: &str) -> Option<String> {
    let after_scheme = base_url.split("://").nth(1)?;
    let authority = after_scheme.split('/').next()?;
    Some(authority.to_string())
}

fn is_loopback_or_private(host_authority: &str) -> bool {
    // Strip port (and brackets for IPv6).
    let host: &str = if let Some(rest) = host_authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        host_authority.split(':').next().unwrap_or(host_authority)
    };
    if host == "localhost" || host.ends_with(".localhost") || host == "::1" {
        return true;
    }
    if host.ends_with(".local") {
        return true;
    }
    let octets: Vec<u32> = host
        .split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if octets.len() == 4 && host.split('.').all(|p| p.parse::<u32>().is_ok()) {
        let (a, b) = (octets[0], octets[1]);
        return a == 127
            || a == 10
            || (a == 192 && b == 168)
            || (a == 172 && (16..=31).contains(&b))
            || (a == 169 && b == 254)
            || (a == 100 && (64..=127).contains(&b));
    }
    false
}

pub(crate) fn valid_uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

impl BackendConfig {
    /// Effective `server-port` for the properties journal: the in-namespace
    /// bind port (Docker container port), defaulting to `local_port`.
    pub fn effective_bind_port(&self) -> u16 {
        if self.bind_port > 0 {
            self.bind_port
        } else {
            self.local_port
        }
    }

    /// IP the public listeners bind (0.0.0.0 unless `public_bind` is set
    /// to a specific address).
    pub fn effective_public_bind(&self) -> IpAddr {
        self.public_bind
            .as_deref()
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
            .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
    }

    /// True when bound to one specific non-loopback address (the
    /// `<device IP>:<port>` shape), which does not collide with
    /// loopback-only Docker publishes on the same port number.
    pub fn public_bind_specific(&self) -> bool {
        let ip = self.effective_public_bind();
        !ip.is_unspecified() && !ip.is_loopback()
    }

    /// Effective UDP port reaching the Bedrock backend (0 = disabled).
    pub fn effective_local_udp_port(&self) -> u16 {
        if self.public_udp_port == 0 {
            0
        } else if self.local_udp_port > 0 {
            self.local_udp_port
        } else {
            self.public_udp_port
        }
    }
}

/// Pairwise port-space conflict between two backends (TCP public/local,
/// cross public<->local, and the Bedrock UDP equivalents). Single source of
/// the rule used by config validation, admin register and start checks
/// (2026-12-21 audit M6). Returns a human-readable reason on conflict.
pub fn port_space_conflict(a: &BackendConfig, b: &BackendConfig) -> Option<String> {
    if a.effective_public_bind() == b.effective_public_bind() && a.public_port == b.public_port {
        return Some(format!(
            "public_port {} already used by backend {:?}",
            a.public_port, b.id
        ));
    }
    if a.local_port == b.local_port {
        return Some(format!(
            "local_port {} already used by backend {:?}",
            a.local_port, b.id
        ));
    }
    if (!a.public_bind_specific() && a.public_port == b.local_port)
        || (!b.public_bind_specific() && b.public_port == a.local_port)
    {
        return Some(format!(
            "ports of backend {:?} cross-conflict with backend {:?}",
            a.id, b.id
        ));
    }
    if a.public_udp_port > 0 && b.public_udp_port > 0 {
        if a.effective_public_bind() == b.effective_public_bind()
            && a.public_udp_port == b.public_udp_port
        {
            return Some(format!(
                "public_udp_port {} already used by backend {:?}",
                a.public_udp_port, b.id
            ));
        }
        if a.effective_local_udp_port() == b.effective_local_udp_port() {
            return Some(format!(
                "local_udp_port {} already used by backend {:?}",
                a.effective_local_udp_port(),
                b.id
            ));
        }
    }
    None
}

/// Validate a whole backend set: per-backend rules plus cross-backend
/// uniqueness — ids, Crafty UUIDs, non-empty server dirs, and the combined
/// public+local port space (a local target port may not equal any public
/// listener port, and no id may collide with another backend's Crafty UUID).
pub fn validate_backend_set(backends: &[BackendConfig]) -> Result<()> {
    let mut ids: HashSet<&str> = HashSet::new();
    let mut crafty_ids: HashSet<&str> = HashSet::new();
    let mut dirs: HashSet<String> = HashSet::new();
    for b in backends {
        validate_backend(b)?;
        if crafty_ids.contains(b.id.as_str()) || ids.contains(b.crafty_server_id.as_str()) {
            bail!(
                "backend id/crafty_server_id collision involving {:?} / {}",
                b.id,
                b.crafty_server_id
            );
        }
        if !ids.insert(&b.id) {
            bail!("duplicate backend id {:?}", b.id);
        }
        if !crafty_ids.insert(&b.crafty_server_id) {
            bail!("duplicate crafty_server_id {}", b.crafty_server_id);
        }
        let dir = b.server_dir.trim().trim_end_matches('/');
        if !dir.is_empty() && !dirs.insert(dir.to_string()) {
            bail!("duplicate server_dir {dir:?} (backend {})", b.id);
        }
    }
    // Port-space rules (single shared predicate, audit M6): publics key by
    // (bind IP, port) so a specific-IP bind may share a port number with a
    // loopback local (D-022); cross-checks only in the non-specific
    // direction; UDP space checked too.
    for (i, b) in backends.iter().enumerate() {
        for o in &backends[i + 1..] {
            if let Some(reason) = port_space_conflict(b, o) {
                bail!("{reason}");
            }
        }
    }
    Ok(())
}

/// Validate a single backend entry (uniqueness across backends is checked
/// separately). Reused by the admin API's dynamic register operation.
pub fn validate_backend(b: &BackendConfig) -> Result<()> {
    if b.id.trim().is_empty()
        || b.id.len() > 64
        || !b
            .id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        bail!(
            "backend id {:?} must be non-empty, <=64 chars, [A-Za-z0-9_-]",
            b.id
        );
    }
    if b.loopback_bind && b.bind_port > 0 && b.bind_port != b.local_port {
        bail!(
            "backend {}: bind_port differs from local_port but loopback_bind=true \
             (a differing bind port is the Docker shape: set loopback_bind=false)",
            b.id
        );
    }
    if b.name.trim().is_empty() {
        bail!("backend {}: name must not be empty", b.id);
    }
    if !valid_uuid_like(&b.crafty_server_id) {
        bail!("backend {}: crafty_server_id must be a UUID", b.id);
    }
    if b.public_port == 0 || b.local_port == 0 {
        bail!("backend {}: ports must be > 0", b.id);
    }
    if let Some(pb) = &b.public_bind {
        if pb.trim().is_empty() || pb.trim().parse::<IpAddr>().is_err() {
            bail!(
                "backend {}: public_bind {:?} must be a valid IP address (or unset for 0.0.0.0)",
                b.id,
                pb
            );
        }
    }
    if b.public_port == b.local_port && !b.public_bind_specific() {
        bail!(
            "backend {}: public_port and local_port must differ \
             (or set public_bind to one specific LAN IP to allow <IP>:{} -> localhost:{})",
            b.id,
            b.public_port,
            b.public_port
        );
    }
    if b.local_udp_port > 0 && b.public_udp_port == 0 {
        bail!(
            "backend {}: local_udp_port set but Bedrock disabled (public_udp_port=0); \
             set public_udp_port or remove local_udp_port",
            b.id
        );
    }
    if b.public_udp_port > 0
        && b.public_udp_port == b.effective_local_udp_port()
        && !b.public_bind_specific()
    {
        // Same-host Bedrock: Front Door public UDP and the backend's own
        // UDP bind would collide on one host. effective_local_udp_port()
        // defaults 0 -> public, so this fires for a plain public_udp_port
        // with local_udp_port unset too (audit L-G) — same-host Bedrock
        // needs distinct ports, e.g. public 19132 / local 19133 with the
        // backend bound to local, unless public_bind is specific.
        bail!(
            "backend {}: public_udp_port and local_udp_port must differ \
             (same-host Bedrock: Front Door listener and backend bind need distinct UDP ports)",
            b.id
        );
    }
    if b.transfer_host.trim().is_empty()
        || b.transfer_host.len() > 255
        || b.transfer_host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        bail!(
            "backend {}: transfer_host must be non-empty, <=255 chars, no whitespace/control",
            b.id
        );
    }
    if let Some(p) = b.protocol_version {
        if p <= 0 {
            bail!(
                "backend {}: protocol_version seed must be > 0 when set",
                b.id
            );
        }
    }
    if let Some(v) = &b.server_version_name {
        if v.trim().is_empty() || v.len() > 64 {
            bail!(
                "backend {}: server_version_name seed must be 1..=64 chars when set",
                b.id
            );
        }
    }
    if b.wake_timeout_secs == 0 || b.wake_timeout_secs > 86400 {
        bail!("backend {}: wake_timeout_secs must be in 1..=86400", b.id);
    }
    if b.idle_timeout_secs > 86400 {
        bail!("backend {}: idle_timeout_secs must be <= 86400", b.id);
    }
    Ok(())
}

impl FrontDoorConfig {
    pub fn from_toml_str(text: &str) -> Result<Self> {
        let mut cfg: Self = toml::from_str(text).context("parsing config TOML")?;
        cfg.crafty.base_url = cfg.crafty.base_url.trim().trim_end_matches('/').to_string();
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading config {}", path.display()))?;
        Self::from_toml_str(&text).with_context(|| format!("validating config {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        if self.crafty.base_url.is_empty()
            || !(self.crafty.base_url.starts_with("https://")
                || self.crafty.base_url.starts_with("http://"))
        {
            bail!("crafty.base_url must be a non-empty http(s) URL");
        }
        if self.crafty.base_url.contains('?') || self.crafty.base_url.contains('#') {
            bail!("crafty.base_url must not contain a query or fragment");
        }
        let host = url_host(&self.crafty.base_url)
            .ok_or_else(|| anyhow::anyhow!("crafty.base_url has no host"))?;
        if host.contains('@') {
            bail!("crafty.base_url must not contain userinfo");
        }
        if self.crafty.base_url.starts_with("http://") && !is_loopback_or_private(&host) {
            bail!("crafty.base_url over plain http is only allowed for loopback/private hosts");
        }
        if self.crafty.allow_insecure_tls && !is_loopback_or_private(&host) {
            bail!("crafty.allow_insecure_tls is only allowed for loopback/private hosts");
        }
        if self.crafty.token_file.trim().is_empty() {
            bail!("crafty.token_file must not be empty");
        }
        if self.crafty.exit_when_unreachable_secs > 86_400 {
            bail!("crafty.exit_when_unreachable_secs must be <= 86400 (0 = disabled)");
        }
        if self.runtime.worker_threads > 1024 {
            bail!("runtime.worker_threads must be <= 1024 (0 = auto)");
        }
        if self.state_file.trim().is_empty() {
            bail!("state_file must not be empty");
        }
        if self.profiles_file.trim().is_empty() {
            bail!("profiles_file must not be empty");
        }
        if self.limits.max_total_connections == 0 || self.limits.max_total_connections > 1_000_000 {
            bail!("limits.max_total_connections must be in 1..=1000000");
        }
        if self.limits.max_waiting_per_backend == 0 || self.limits.max_waiting_per_backend > 100_000
        {
            bail!("limits.max_waiting_per_backend must be in 1..=100000");
        }
        if self.admin.port == 0 {
            bail!("admin.port must be > 0");
        }
        if let Some(bind) = &self.admin.bind {
            if bind.trim().is_empty() {
                bail!("admin.bind must not be empty (omit it to disable the admin API)");
            }
            let _ip: IpAddr = bind
                .trim()
                .parse()
                .with_context(|| format!("admin.bind {bind:?} is not a valid IP address"))?;
            // A bearer token is required for EVERY admin bind, loopback
            // included: any local process (or a web page via a simple
            // cross-origin POST) could otherwise mutate registry state.
            let token_ok = self
                .admin
                .token_file
                .as_deref()
                .map(|t| !t.trim().is_empty())
                .unwrap_or(false);
            if !token_ok {
                bail!(
                    "admin.token_file is required whenever admin.bind is set \
                     (mutations are never unauthenticated)"
                );
            }
        }
        if let Some(tf) = &self.admin.token_file {
            if tf.trim().is_empty() {
                bail!("admin.token_file must not be empty");
            }
        }
        if self.enroll.enabled {
            let th = &self.enroll.transfer_host;
            if th.trim().is_empty()
                || th.len() > 255
                || th.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                bail!("enroll.transfer_host must be non-empty, <=255 chars, no whitespace/control");
            }
            if self.enroll.public_port_base == 0 || self.enroll.bind_port_base == 0 {
                bail!("enroll port bases must be > 0");
            }
            if let Some(pb) = &self.enroll.public_bind {
                if pb.trim().is_empty() || pb.trim().parse::<IpAddr>().is_err() {
                    bail!("enroll.public_bind must be a valid IP address (or unset)");
                }
            }
            if self.enroll.port_mode != "allocate" && self.enroll.port_mode != "crafty" {
                bail!(
                    "enroll.port_mode {:?} must be \"allocate\" or \"crafty\"",
                    self.enroll.port_mode
                );
            }
            if let Some(p) = self.enroll.protocol_version {
                if p <= 0 {
                    bail!("enroll.protocol_version seed must be > 0 when set");
                }
            }
            if let Some(v) = &self.enroll.version_name {
                if v.trim().is_empty() {
                    bail!("enroll.version_name must not be empty when set");
                }
            }
        }
        if self.backends.is_empty() {
            bail!("at least one [[backends]] entry is required");
        }
        validate_backend_set(&self.backends)?;
        if self.admin.bind.is_some()
            && self
                .backends
                .iter()
                .any(|b| b.public_port == self.admin.port || b.local_port == self.admin.port)
        {
            bail!(
                "admin.port {} collides with a backend public/local port",
                self.admin.port
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[crafty]
base_url = "https://192.168.1.244:8444/"
token_file = "/etc/frontdoor/crafty-token"

[[backends]]
id = "survival"
name = "Survival"
crafty_server_id = "d4e897b0-5207-4fd5-b70c-547333fce609"
public_port = 25565
local_port = 25566
transfer_host = "127.0.0.1"

[[backends]]
id = "creative"
name = "Creative"
crafty_server_id = "00000000-0000-4000-8000-000000000002"
public_port = 25567
local_port = 25568
transfer_host = "127.0.0.1"
"#;

    #[test]
    fn parses_and_normalizes() {
        let cfg = FrontDoorConfig::from_toml_str(GOOD).unwrap();
        assert_eq!(cfg.crafty.base_url, "https://192.168.1.244:8444");
        assert_eq!(cfg.backends.len(), 2);
        assert_eq!(cfg.limits.max_total_connections, 1000);
        assert_eq!(cfg.state_file, "frontdoor-state.json");
        // Profiles file defaults to profiles.json; backend protocol seeds
        // default to unset (discovered by status ping).
        assert_eq!(cfg.profiles_file, "profiles.json");
        assert!(cfg.backends.iter().all(|b| b.protocol_version.is_none()));
        assert!(cfg.backends.iter().all(|b| b.server_version_name.is_none()));
    }

    #[test]
    fn profiles_file_and_protocol_seeds_parse() {
        let seeded = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nprotocol_version = 777\nserver_version_name = \"26.3\"",
            1,
        );
        let cfg = FrontDoorConfig::from_toml_str(&seeded).unwrap();
        assert_eq!(cfg.backends[0].protocol_version, Some(777));
        assert_eq!(cfg.backends[0].server_version_name.as_deref(), Some("26.3"));
        assert_eq!(cfg.backends[1].protocol_version, None);
        // profiles_file is top-level: prepend it (appending after the last
        // [[backends]] table would scope it to that backend and fail).
        let custom = format!("profiles_file = \"/etc/frontdoor/profiles.json\"\n{GOOD}");
        assert!(FrontDoorConfig::from_toml_str(&custom)
            .unwrap()
            .profiles_file
            .contains("profiles.json"));
        let bad_seed = GOOD.replace(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nprotocol_version = 0",
        );
        assert!(FrontDoorConfig::from_toml_str(&bad_seed).is_err());
    }

    #[test]
    fn rejects_duplicate_public_port() {
        let bad = GOOD.replace("public_port = 25567", "public_port = 25565");
        assert!(FrontDoorConfig::from_toml_str(&bad).is_err());
    }

    #[test]
    fn rejects_duplicate_local_port_and_id_and_equal_ports() {
        assert!(FrontDoorConfig::from_toml_str(
            &GOOD.replace("local_port = 25568", "local_port = 25566")
        )
        .is_err());
        assert!(FrontDoorConfig::from_toml_str(
            &GOOD.replace("id = \"creative\"", "id = \"survival\"")
        )
        .is_err());
        assert!(FrontDoorConfig::from_toml_str(
            &GOOD.replace("local_port = 25566", "local_port = 25565")
        )
        .is_err());
    }

    #[test]
    fn rejects_public_http_and_insecure_and_bad_timeouts() {
        // Plain http to a public host: rejected.
        let bad_http = GOOD.replace("https://192.168.1.244:8444/", "http://example.com");
        assert!(FrontDoorConfig::from_toml_str(&bad_http).is_err());
        // Insecure TLS to a public host: rejected.
        let bad_tls = GOOD
            .replace("https://192.168.1.244:8444/", "https://example.com")
            .replace(
                "token_file = \"/etc/frontdoor/crafty-token\"",
                "token_file = \"/etc/frontdoor/crafty-token\"\nallow_insecure_tls = true",
            );
        assert!(FrontDoorConfig::from_toml_str(&bad_tls).is_err());
        // Insecure TLS to a private LAN host: allowed.
        let ok_tls = GOOD.replace(
            "token_file = \"/etc/frontdoor/crafty-token\"",
            "token_file = \"/etc/frontdoor/crafty-token\"\nallow_insecure_tls = true",
        );
        assert!(FrontDoorConfig::from_toml_str(&ok_tls).is_ok());
        // wake_timeout 0 and absurd values: rejected.
        let zero_wake = GOOD.replace(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nwake_timeout_secs = 0",
        );
        assert!(FrontDoorConfig::from_toml_str(&zero_wake).is_err());
        let huge_wake = GOOD.replace(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nwake_timeout_secs = 999999999",
        );
        assert!(FrontDoorConfig::from_toml_str(&huge_wake).is_err());
    }

    #[test]
    fn auto_shutdown_defaults_true_and_parses_false() {
        let cfg = FrontDoorConfig::from_toml_str(GOOD).unwrap();
        assert!(cfg.backends.iter().all(|b| b.auto_shutdown));
        let off = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nauto_shutdown = false",
            1,
        );
        let cfg2 = FrontDoorConfig::from_toml_str(&off).unwrap();
        assert!(!cfg2.backends[0].auto_shutdown);
        assert!(cfg2.backends[1].auto_shutdown);
    }

    #[test]
    fn rejects_unknown_fields() {
        // A typo'd key must fail loudly, never be silently ignored
        // (this is how a misplaced state_file under [limits] went unnoticed).
        let typo_limits = GOOD.replace(
            "[[backends]]",
            "[limits]\nstate_file = \"oops.json\"\n\n[[backends]]",
        );
        assert!(FrontDoorConfig::from_toml_str(&typo_limits).is_err());
        let typo_top = format!("bogus_key = 1\n{GOOD}");
        assert!(FrontDoorConfig::from_toml_str(&typo_top).is_err());
    }

    #[test]
    fn rejects_bad_uuid_and_empty_backends() {
        assert!(FrontDoorConfig::from_toml_str(
            &GOOD.replace("d4e897b0-5207-4fd5-b70c-547333fce609", "not-a-uuid")
        )
        .is_err());
        let empty = "[crafty]\nbase_url=\"https://x\"\ntoken_file=\"/t\"\nbackends=[]\n";
        assert!(FrontDoorConfig::from_toml_str(empty).is_err());
    }

    #[test]
    fn admin_defaults_disabled_and_loopback_bind_defaults_true() {
        let cfg = FrontDoorConfig::from_toml_str(GOOD).unwrap();
        assert!(cfg.admin.bind.is_none());
        assert_eq!(cfg.admin.port, 26565);
        assert!(cfg.backends.iter().all(|b| b.loopback_bind));
    }

    #[test]
    fn admin_requires_token_for_any_bind() {
        let with_admin = |extra: &str| {
            FrontDoorConfig::from_toml_str(&format!("{GOOD}\n[admin]\nbind = \"0.0.0.0\"\n{extra}"))
        };
        assert!(with_admin("").is_err());
        assert!(with_admin("token_file = \"/etc/frontdoor/admin-token\"\n").is_ok());
        // Loopback without a token is refused too (any local process or a
        // web page could otherwise mutate state).
        let loopback = format!("{GOOD}\n[admin]\nbind = \"127.0.0.1\"\n");
        assert!(FrontDoorConfig::from_toml_str(&loopback).is_err());
        let loopback_tok = format!(
            "{GOOD}\n[admin]\nbind = \"127.0.0.1\"\ntoken_file = \"/etc/frontdoor/admin-token\"\n"
        );
        assert!(FrontDoorConfig::from_toml_str(&loopback_tok).is_ok());
        // Admin port colliding with a backend port is refused.
        let clash = format!(
            "{GOOD}\n[admin]\nbind = \"127.0.0.1\"\nport = 25565\ntoken_file = \"/etc/frontdoor/admin-token\"\n"
        );
        assert!(FrontDoorConfig::from_toml_str(&clash).is_err());
        // loopback_bind=false parses (Docker deployment shape).
        let docker = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nloopback_bind = false",
            1,
        );
        let cfg = FrontDoorConfig::from_toml_str(&docker).unwrap();
        assert!(!cfg.backends[0].loopback_bind);
        assert!(cfg.backends[1].loopback_bind);
    }

    #[test]
    fn enroll_defaults_disabled() {
        let cfg = FrontDoorConfig::from_toml_str(GOOD).unwrap();
        assert!(!cfg.enroll.enabled);
        assert_eq!(cfg.enroll.public_port_base, 25700);
        assert_eq!(cfg.enroll.bind_port_base, 25600);
        let on = format!("{GOOD}\n[enroll]\nenabled = true\ntransfer_host = \"192.168.1.10\"\nloopback_bind = false\n");
        let cfg = FrontDoorConfig::from_toml_str(&on).unwrap();
        assert!(cfg.enroll.enabled && !cfg.enroll.loopback_bind);
        assert_eq!(cfg.enroll.port_mode, "allocate");
        let crafty_mode = format!("{GOOD}\n[enroll]\nenabled = true\ntransfer_host = \"192.168.1.10\"\nloopback_bind = false\nport_mode = \"crafty\"\npublic_bind = \"192.168.1.244\"\n");
        let cfg2 = FrontDoorConfig::from_toml_str(&crafty_mode).unwrap();
        assert_eq!(cfg2.enroll.port_mode, "crafty");
        assert_eq!(cfg2.enroll.public_bind.as_deref(), Some("192.168.1.244"));
        let bogus = format!("{GOOD}\n[enroll]\nenabled = true\nport_mode = \"bogus\"\n");
        assert!(FrontDoorConfig::from_toml_str(&bogus).is_err());
    }

    #[test]
    fn public_bind_specific_ip_allows_same_public_and_local_port() {
        // <device IP>:25600 -> localhost:25600 shape: specific LAN bind
        // does not collide with the loopback publish on the same number.
        let same_num = GOOD.replacen(
            "public_port = 25565",
            "public_port = 25566\npublic_bind = \"192.168.1.244\"",
            1,
        );
        let cfg = FrontDoorConfig::from_toml_str(&same_num).unwrap();
        assert_eq!(
            cfg.backends[0].effective_public_bind().to_string(),
            "192.168.1.244"
        );
        assert!(cfg.backends[0].public_bind_specific());
        // Without the specific bind, public == local is rejected.
        let no_bind = GOOD.replacen("public_port = 25565", "public_port = 25566", 1);
        assert!(FrontDoorConfig::from_toml_str(&no_bind).is_err());
        // Invalid IP rejected.
        let bad_ip = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\npublic_bind = \"not-an-ip\"",
            1,
        );
        assert!(FrontDoorConfig::from_toml_str(&bad_ip).is_err());
    }

    #[test]
    fn cross_backend_conflicts_rejected() {
        // Duplicate Crafty UUID.
        let dup_uuid = GOOD.replace(
            "00000000-0000-4000-8000-000000000002",
            "d4e897b0-5207-4fd5-b70c-547333fce609",
        );
        assert!(FrontDoorConfig::from_toml_str(&dup_uuid).is_err());
        // Cross-port conflict: backend B local == backend A public.
        let cross = GOOD.replace("local_port = 25568", "local_port = 25565");
        assert!(FrontDoorConfig::from_toml_str(&cross).is_err());
        // bind_port differing from local_port requires loopback_bind=false.
        let incoherent = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nbind_port = 25599",
            1,
        );
        assert!(FrontDoorConfig::from_toml_str(&incoherent).is_err());
        let coherent = GOOD.replacen(
            "transfer_host = \"127.0.0.1\"",
            "transfer_host = \"127.0.0.1\"\nloopback_bind = false\nbind_port = 25599",
            1,
        );
        assert!(FrontDoorConfig::from_toml_str(&coherent).is_ok());
        assert_eq!(
            FrontDoorConfig::from_toml_str(&coherent).unwrap().backends[0].effective_bind_port(),
            25599
        );
    }
}
