use crate::config::FrontDoorConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryEntry {
    pub id: String,
    pub enabled: bool,
    pub crafty_server_id: String,
    pub public_port: u16,
    pub local_port: u16,
}

/// Persisted backend registry. Config file is the desired state; this file
/// records the reconciled, enabled set so restarts recover deterministically.
/// Writes are atomic (write to `<path>.tmp`, then rename over the target).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registry {
    pub version: u32,
    pub backends: BTreeMap<String, RegistryEntry>,
}

impl Registry {
    pub fn empty() -> Self {
        Self {
            version: 1,
            backends: BTreeMap::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::empty());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading registry {}", path.display()))?;
        let reg: Self = serde_json::from_str(&text)
            .with_context(|| format!("parsing registry {}", path.display()))?;
        if reg.version != 1 {
            anyhow::bail!("unsupported registry version {}", reg.version);
        }
        Ok(reg)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
        }
        let tmp = path.with_extension("tmp");
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .with_context(|| format!("renaming {} -> {}", tmp.display(), path.display()))?;
        Ok(())
    }

    /// Reconcile against config: add new backends (enabled), drop removed ones,
    /// refresh ports/server ids, preserve `enabled` for surviving ids.
    /// Returns true if anything changed.
    pub fn sync_with_config(&mut self, cfg: &FrontDoorConfig) -> bool {
        let before = self.backends.clone();
        let mut next: BTreeMap<String, RegistryEntry> = BTreeMap::new();
        for b in &cfg.backends {
            let enabled = self.backends.get(&b.id).map(|e| e.enabled).unwrap_or(true);
            next.insert(
                b.id.clone(),
                RegistryEntry {
                    id: b.id.clone(),
                    enabled,
                    crafty_server_id: b.crafty_server_id.clone(),
                    public_port: b.public_port,
                    local_port: b.local_port,
                },
            );
        }
        self.backends = next;
        self.version = 1;
        self.backends != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FrontDoorConfig;

    fn cfg() -> FrontDoorConfig {
        FrontDoorConfig::from_toml_str(
            r#"
[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "/etc/frontdoor/crafty-token"
[[backends]]
id = "survival"
name = "Survival"
crafty_server_id = "00000000-0000-4000-8000-000000000001"
public_port = 25565
local_port = 25566
transfer_host = "127.0.0.1"
"#,
        )
        .unwrap()
    }

    fn temp_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "frontdoor-registry-test-{}-{}.json",
            std::process::id(),
            tag
        ))
    }

    #[test]
    fn sync_adds_and_preserves_enabled() {
        let mut reg = Registry::empty();
        assert!(reg.sync_with_config(&cfg()));
        assert!(reg.backends["survival"].enabled);
        reg.backends.get_mut("survival").unwrap().enabled = false;
        assert!(!reg.sync_with_config(&cfg())); // ports unchanged, enabled preserved
        assert!(!reg.backends["survival"].enabled);
    }

    #[test]
    fn save_load_roundtrip_atomic() {
        let path = temp_path("roundtrip");
        let mut reg = Registry::empty();
        reg.sync_with_config(&cfg());
        reg.save_atomic(&path).unwrap();
        let loaded = Registry::load(&path).unwrap();
        assert_eq!(loaded.backends.len(), 1);
        assert_eq!(loaded.backends["survival"].local_port, 25566);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_missing_is_empty() {
        let reg = Registry::load(&temp_path("missing-xyz")).unwrap();
        assert!(reg.backends.is_empty());
    }
}
