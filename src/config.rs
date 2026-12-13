use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::HashSet;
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

#[derive(Debug, Clone, Deserialize)]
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
    /// Expected Minecraft protocol version of this backend (status probing / hold support).
    #[serde(default = "default_protocol_version")]
    pub protocol_version: i32,
    /// Version name reported in sleeping status (e.g. "26.2").
    #[serde(default = "default_server_version_name")]
    pub server_version_name: String,
    /// Player cap reported in sleeping status when no live status is cached.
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

fn default_protocol_version() -> i32 {
    776
}

fn default_server_version_name() -> String {
    "26.2".to_string()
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
pub struct FrontDoorConfig {
    #[serde(default)]
    pub runtime: RuntimeConfig,
    pub crafty: CraftyConfig,
    #[serde(default)]
    pub limits: LimitsConfig,
    /// Persisted registry state file (relative to the working directory if not absolute).
    #[serde(default = "default_state_file")]
    pub state_file: String,
    pub backends: Vec<BackendConfig>,
}

fn default_state_file() -> String {
    "frontdoor-state.json".to_string()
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

fn valid_uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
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
        let host_only = host.rsplit('@').next().unwrap_or(&host);
        if self.crafty.base_url.starts_with("http://") && !is_loopback_or_private(host_only) {
            bail!("crafty.base_url over plain http is only allowed for loopback/private hosts");
        }
        if self.crafty.allow_insecure_tls && !is_loopback_or_private(host_only) {
            bail!("crafty.allow_insecure_tls is only allowed for loopback/private hosts");
        }
        if self.crafty.token_file.trim().is_empty() {
            bail!("crafty.token_file must not be empty");
        }
        if self.runtime.worker_threads > 1024 {
            bail!("runtime.worker_threads must be <= 1024 (0 = auto)");
        }
        if self.limits.max_total_connections == 0 {
            bail!("limits.max_total_connections must be > 0");
        }
        if self.limits.max_waiting_per_backend == 0 {
            bail!("limits.max_waiting_per_backend must be > 0");
        }
        if self.backends.is_empty() {
            bail!("at least one [[backends]] entry is required");
        }
        let mut ids = HashSet::new();
        let mut public_ports = HashSet::new();
        let mut local_ports = HashSet::new();
        for b in &self.backends {
            if b.id.trim().is_empty()
                || !b
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                bail!("backend id {:?} must be non-empty [A-Za-z0-9_-]", b.id);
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
            if b.public_port == b.local_port {
                bail!("backend {}: public_port and local_port must differ", b.id);
            }
            if b.transfer_host.trim().is_empty()
                || b.transfer_host.len() > 255
                || b.transfer_host
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
            {
                bail!("backend {}: transfer_host must be non-empty, <=255 chars, no whitespace/control", b.id);
            }
            if b.protocol_version <= 0 {
                bail!("backend {}: protocol_version must be > 0", b.id);
            }
            if b.wake_timeout_secs == 0 || b.wake_timeout_secs > 86400 {
                bail!("backend {}: wake_timeout_secs must be in 1..=86400", b.id);
            }
            if b.idle_timeout_secs > 86400 {
                bail!("backend {}: idle_timeout_secs must be <= 86400", b.id);
            }
            if !ids.insert(b.id.clone()) {
                bail!("duplicate backend id {:?}", b.id);
            }
            if !public_ports.insert(b.public_port) {
                bail!("duplicate public_port {}", b.public_port);
            }
            if !local_ports.insert(b.local_port) {
                bail!("duplicate local_port {}", b.local_port);
            }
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
}
