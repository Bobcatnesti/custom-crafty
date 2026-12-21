use crate::config::{BackendConfig, FrontDoorConfig};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

fn default_idle_timeout_secs() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryEntry {
    pub id: String,
    pub enabled: bool,
    pub crafty_server_id: String,
    pub public_port: u16,
    pub local_port: u16,
    /// Operator-controlled via the admin API / Crafty Config switch (D-013).
    /// Preserved across restarts and TOML edits; TOML values only seed a new
    /// entry. Defaults keep pre-M5 registry files loadable.
    #[serde(default = "default_true")]
    pub auto_shutdown: bool,
    #[serde(default = "default_idle_timeout_secs")]
    pub idle_timeout_secs: u64,
    /// True when this backend was added through the admin API (not the TOML
    /// config). Such entries survive removal from the TOML file; TOML-seeded
    /// entries are dropped when removed from the TOML.
    #[serde(default)]
    pub registered_via_admin: bool,
    /// Full backend config snapshot, so admin-registered backends (absent
    /// from the TOML) can be reconstructed after a restart.
    #[serde(default)]
    pub config: Option<BackendConfig>,
}

impl RegistryEntry {
    /// The effective runtime config: the stored snapshot (or, for legacy
    /// entries without one, a minimal reconstruction) with the
    /// operator-controlled fields taken from this entry.
    pub fn effective_config(&self) -> BackendConfig {
        let mut c = self.config.clone().unwrap_or_else(|| BackendConfig {
            id: self.id.clone(),
            name: self.id.clone(),
            crafty_server_id: self.crafty_server_id.clone(),
            public_port: self.public_port,
            local_port: self.local_port,
            transfer_host: "127.0.0.1".into(),
            server_dir: String::new(),
            loopback_bind: true,
            bind_port: 0,
            public_udp_port: 0,
            local_udp_port: 0,
            public_bind: None,
            // No fabricated version seeds (2026-12-21 audit M9): unset
            // means the backend's own status ping discovers it. The
            // transfer_host below is required non-empty by validation;
            // such legacy entries have an empty server_dir and cannot
            // start until the operator re-registers them anyway.
            protocol_version: None,
            server_version_name: None,
            max_players: 20,
            motd: None,
            wake_timeout_secs: 300,
            idle_timeout_secs: self.idle_timeout_secs,
            auto_shutdown: self.auto_shutdown,
        });
        c.id = self.id.clone();
        c.crafty_server_id = self.crafty_server_id.clone();
        c.public_port = self.public_port;
        c.local_port = self.local_port;
        c.auto_shutdown = self.auto_shutdown;
        c.idle_timeout_secs = self.idle_timeout_secs;
        c
    }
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
        // A hand-edited registry must not smuggle malformed Crafty IDs into
        // API URL paths.
        for e in reg.backends.values() {
            if !crate::config::valid_uuid_like(&e.crafty_server_id) {
                anyhow::bail!(
                    "registry backend {:?} has malformed crafty_server_id {:?}",
                    e.id,
                    e.crafty_server_id
                );
            }
        }
        Ok(reg)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        use std::io::Write as _;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
        }
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = PathBuf::from(format!(
            "{}.tmp{}-{}",
            path.display(),
            std::process::id(),
            n
        ));
        let text = serde_json::to_string_pretty(self)?;
        {
            let mut f = std::fs::File::create(&tmp)
                .with_context(|| format!("creating {}", tmp.display()))?;
            f.write_all(text.as_bytes())
                .with_context(|| format!("writing {}", tmp.display()))?;
            f.sync_all()
                .with_context(|| format!("syncing {}", tmp.display()))?;
        }
        std::fs::rename(&tmp, path)
            .with_context(|| format!("renaming {} -> {}", tmp.display(), path.display()))?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Ok(dir) = std::fs::File::open(parent) {
                    let _ = dir.sync_all();
                }
            }
        }
        Ok(())
    }

    /// Reconcile against config. New TOML backends are added enabled (TOML
    /// seeds auto/idle); surviving ids refresh structural fields (name, ids,
    /// ports, dirs, protocol, timeouts) from the TOML and refresh the stored
    /// snapshot; operator fields (`enabled`, `auto_shutdown`,
    /// `idle_timeout_secs`) are preserved from the registry, never overwritten
    /// by the TOML; entries absent from the TOML are dropped unless
    /// registered via the admin API (those persist from their snapshot).
    /// Returns true if anything changed.
    pub fn sync_with_config(&mut self, cfg: &FrontDoorConfig) -> bool {
        let before = self.backends.clone();
        let mut next: BTreeMap<String, RegistryEntry> = BTreeMap::new();
        for b in &cfg.backends {
            let old = self.backends.get(&b.id);
            next.insert(
                b.id.clone(),
                RegistryEntry {
                    id: b.id.clone(),
                    enabled: old.map(|e| e.enabled).unwrap_or(true),
                    crafty_server_id: b.crafty_server_id.clone(),
                    public_port: b.public_port,
                    local_port: b.local_port,
                    auto_shutdown: old.map(|e| e.auto_shutdown).unwrap_or(b.auto_shutdown),
                    idle_timeout_secs: old
                        .map(|e| e.idle_timeout_secs)
                        .unwrap_or(b.idle_timeout_secs),
                    registered_via_admin: old.map(|e| e.registered_via_admin).unwrap_or(false),
                    config: Some(b.clone()),
                },
            );
        }
        for (id, entry) in &self.backends {
            if entry.registered_via_admin && !next.contains_key(id) {
                next.insert(id.clone(), entry.clone());
            }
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

    #[test]
    fn sync_preserves_operator_fields_and_admin_registered_entries() {
        let mut reg = Registry::empty();
        assert!(reg.sync_with_config(&cfg()));
        {
            let e = reg.backends.get_mut("survival").unwrap();
            e.enabled = false;
            e.auto_shutdown = false;
            e.idle_timeout_secs = 42;
        }
        // Re-sync: operator fields preserved, structural snapshot stored.
        reg.sync_with_config(&cfg());
        let e = &reg.backends["survival"];
        assert!(!e.enabled && !e.auto_shutdown && e.idle_timeout_secs == 42);
        let eff = e.effective_config();
        assert!(!eff.auto_shutdown && eff.idle_timeout_secs == 42);
        assert_eq!(eff.public_port, 25565);

        // Admin-registered entry survives a config that no longer lists it;
        // the TOML-seeded entry is dropped when removed from the TOML.
        let admin_entry = RegistryEntry {
            id: "dyn".into(),
            enabled: true,
            crafty_server_id: "00000000-0000-4000-8000-000000000009".into(),
            public_port: 25580,
            local_port: 25581,
            auto_shutdown: true,
            idle_timeout_secs: 300,
            registered_via_admin: true,
            config: Some(eff.clone()),
        };
        reg.backends.insert("dyn".into(), admin_entry);
        let empty_cfg = FrontDoorConfig::from_toml_str(
            r#"
[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "/etc/frontdoor/crafty-token"
[[backends]]
id = "other"
name = "Other"
crafty_server_id = "00000000-0000-4000-8000-000000000010"
public_port = 25582
local_port = 25583
transfer_host = "127.0.0.1"
"#,
        )
        .unwrap();
        reg.sync_with_config(&empty_cfg);
        assert!(reg.backends.contains_key("dyn"), "admin entry must survive");
        assert!(
            !reg.backends.contains_key("survival"),
            "TOML-removed entry drops"
        );
        assert!(reg.backends.contains_key("other"));
    }

    #[test]
    fn legacy_entry_without_new_fields_loads_with_defaults() {
        let dir = std::env::temp_dir().join(format!(
            "frontdoor-registry-legacy-{}.json",
            std::process::id()
        ));
        std::fs::write(
            &dir,
            r#"{"version":1,"backends":{"survival":{"id":"survival","enabled":true,"crafty_server_id":"00000000-0000-4000-8000-000000000001","public_port":25565,"local_port":25566}}}"#,
        )
        .unwrap();
        let reg = Registry::load(&dir).unwrap();
        let e = &reg.backends["survival"];
        assert!(e.auto_shutdown && e.idle_timeout_secs == 300);
        assert!(!e.registered_via_admin && e.config.is_none());
        let _ = std::fs::remove_file(&dir);
    }
}
