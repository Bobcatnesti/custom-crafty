use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct CraftyConfig {
    /// Base URL of the Crafty API, e.g. https://192.168.1.244:8444 (no trailing slash needed).
    pub base_url: String,
    /// File containing the scoped API bearer token (mode 0600, outside the repo). Not read in M1.
    pub token_file: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LimitsConfig {
    #[serde(default = "default_max_total_connections")]
    pub max_total_connections: usize,
}

fn default_max_total_connections() -> usize {
    1000
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_total_connections: default_max_total_connections(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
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
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrontDoorConfig {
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
        if self.crafty.token_file.trim().is_empty() {
            bail!("crafty.token_file must not be empty");
        }
        if self.limits.max_total_connections == 0 {
            bail!("limits.max_total_connections must be > 0");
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
            if b.transfer_host.trim().is_empty() {
                bail!("backend {}: transfer_host must not be empty", b.id);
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
    fn rejects_bad_uuid_and_empty_backends() {
        assert!(FrontDoorConfig::from_toml_str(
            &GOOD.replace("d4e897b0-5207-4fd5-b70c-547333fce609", "not-a-uuid")
        )
        .is_err());
        let empty = "[crafty]\nbase_url=\"https://x\"\ntoken_file=\"/t\"\nbackends=[]\n";
        assert!(FrontDoorConfig::from_toml_str(empty).is_err());
    }
}
