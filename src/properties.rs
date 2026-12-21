//! Journaled `server.properties` edits for enable/disable (M5, D-016).
//!
//! On enable we record the original values of the three keys the Front Door
//! manages (`server-ip`, `server-port`, `accepts-transfers`) in a journal
//! file *before* touching the properties file, then apply the desired
//! values. Re-applying is idempotent and never overwrites the recorded
//! originals. On disable the originals are restored and the journal deleted.
//! If the process dies between journal-write and edit (or after enable),
//! startup reconciliation either re-applies (still enabled) or restores
//! (disabled) from the journal — see `supervisor::reconcile_startup`.

use crate::config::BackendConfig;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The only keys the Front Door ever edits.
pub const MANAGED_KEYS: [&str; 3] = ["server-ip", "server-port", "accepts-transfers"];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Journal {
    backend_id: String,
    /// Identity of the server this journal belongs to. A journal whose
    /// recorded identity does not match the current config is refused
    /// (wrong-directory/originals must never be applied elsewhere).
    /// Empty in journals written before identity fields existed.
    #[serde(default)]
    server_dir: String,
    #[serde(default)]
    crafty_server_id: String,
    /// Original values captured at first edit. `None` = key was absent and
    /// must be removed again on restore.
    originals: BTreeMap<String, Option<String>>,
}

impl Journal {
    fn validate_for(&self, cfg: &BackendConfig) -> Result<()> {
        if self.backend_id != cfg.id {
            bail!(
                "journal is for backend {:?}, expected {:?}",
                self.backend_id,
                cfg.id
            );
        }
        if !self.server_dir.is_empty() && self.server_dir != cfg.server_dir {
            bail!(
                "journal server_dir {:?} does not match backend {} server_dir {:?} \
                 (unregister/restore the old backend first)",
                self.server_dir,
                cfg.id,
                cfg.server_dir
            );
        }
        if !self.crafty_server_id.is_empty() && self.crafty_server_id != cfg.crafty_server_id {
            bail!(
                "journal crafty_server_id {:?} does not match backend {} ({:?})",
                self.crafty_server_id,
                cfg.id,
                cfg.crafty_server_id
            );
        }
        Ok(())
    }
}

pub fn journal_path(state_dir: &Path, backend_id: &str) -> PathBuf {
    state_dir.join(format!("{backend_id}-properties-journal.json"))
}

fn properties_path(server_dir: &str) -> PathBuf {
    Path::new(server_dir).join("server.properties")
}

fn is_key_line(line: &str, key: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('!') {
        return false;
    }
    match t.strip_prefix(key) {
        Some(rest) => {
            let rest = rest.trim_start();
            rest.starts_with('=') || rest.starts_with(':')
        }
        None => false,
    }
}

fn get_value(lines: &[String], key: &str) -> Option<String> {
    // Last occurrence wins, matching java.util.Properties load order. The
    // separator is the first '=' or ':' after the key itself, so values may
    // legitimately contain the other character.
    let mut found = None;
    for line in lines {
        if is_key_line(line, key) {
            if let Some(rest) = line.trim_start().strip_prefix(key) {
                let rest = rest.trim_start();
                let value = rest.strip_prefix(|c| c == '=' || c == ':').unwrap_or(rest);
                found = Some(value.trim().to_string());
            }
        }
    }
    found
}

/// Set `key` to `value` (first occurrence replaced, later duplicates
/// dropped), or remove the key entirely when `value` is `None`.
fn set_value(lines: &mut Vec<String>, key: &str, value: Option<&str>) {
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 1);
    let mut placed = false;
    for line in lines.iter() {
        if is_key_line(line, key) {
            if !placed {
                if let Some(v) = value {
                    out.push(format!("{key}={v}"));
                }
                placed = true;
            }
            // drop duplicate occurrences
        } else {
            out.push(line.clone());
        }
    }
    if !placed {
        if let Some(v) = value {
            out.push(format!("{key}={v}"));
        }
    }
    *lines = out;
}

fn read_lines(path: &Path) -> Result<Vec<String>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(text.lines().map(|l| l.to_string()).collect())
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn tmp_path_for(path: &Path) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    PathBuf::from(format!(
        "{}.tmp{}-{}",
        path.display(),
        std::process::id(),
        n
    ))
}

/// Write `text` to a unique temp file, fsync it, rename over `path`, then
/// fsync the parent directory where supported (best-effort on platforms
/// without directory sync). Ordering (journal before properties) remains
/// meaningful across OS crashes, not just process death.
fn write_synced(path: &Path, text: &str) -> Result<()> {
    let tmp = tmp_path_for(path);
    {
        let mut f =
            std::fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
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

fn write_lines(path: &Path, lines: &[String]) -> Result<()> {
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    write_synced(path, &text)
}

fn write_atomic_json(path: &Path, value: &Journal) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
    }
    let text = serde_json::to_string_pretty(value)?;
    write_synced(path, &text)
}

pub fn journal_exists(state_dir: &Path, backend_id: &str) -> bool {
    journal_path(state_dir, backend_id).is_file()
}

/// Desired values for the managed keys under this backend's
/// `loopback_bind` deployment shape.
pub fn desired_values(cfg: &BackendConfig) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    // Docker-published deployments need server-ip blank (all interfaces in
    // the container); same-host deployments bind loopback only.
    m.insert(
        "server-ip".to_string(),
        if cfg.loopback_bind {
            "127.0.0.1".to_string()
        } else {
            String::new()
        },
    );
    // server-port is the port inside the backend's own namespace: for
    // Docker-published backends that is bind_port, not the host local_port.
    m.insert(
        "server-port".to_string(),
        cfg.effective_bind_port().to_string(),
    );
    m.insert("accepts-transfers".to_string(), "true".to_string());
    m
}

/// Apply the desired values, journaling originals on first edit. Returns
/// false (no-op) when `server_dir` is empty (properties managed externally).
pub fn apply(
    state_dir: &Path,
    cfg: &BackendConfig,
    desired: &BTreeMap<String, String>,
) -> Result<bool> {
    if cfg.server_dir.trim().is_empty() {
        tracing::warn!(
            backend = %cfg.id,
            "server_dir empty: properties journal skipped (server.properties managed externally)"
        );
        return Ok(false);
    }
    let props = properties_path(&cfg.server_dir);
    if !props.is_file() {
        bail!(
            "server.properties not found at {} (backend {} cannot be enabled safely)",
            props.display(),
            cfg.id
        );
    }
    let jpath = journal_path(state_dir, &cfg.id);
    if jpath.is_file() {
        let text = std::fs::read_to_string(&jpath)
            .with_context(|| format!("reading journal {}", jpath.display()))?;
        let journal: Journal = serde_json::from_str(&text)
            .with_context(|| format!("parsing journal {}", jpath.display()))?;
        journal.validate_for(cfg).with_context(|| {
            format!(
                "existing journal {} does not belong to the current backend {} config",
                jpath.display(),
                cfg.id
            )
        })?;
    } else {
        let lines = read_lines(&props)?;
        let mut originals = BTreeMap::new();
        for key in MANAGED_KEYS {
            originals.insert(key.to_string(), get_value(&lines, key));
        }
        let journal = Journal {
            backend_id: cfg.id.clone(),
            server_dir: cfg.server_dir.clone(),
            crafty_server_id: cfg.crafty_server_id.clone(),
            originals,
        };
        // Journal first: a crash after this point is recoverable.
        write_atomic_json(&jpath, &journal)?;
    }
    let mut lines = read_lines(&props)?;
    for (k, v) in desired {
        set_value(&mut lines, k, Some(v));
    }
    write_lines(&props, &lines)?;
    Ok(true)
}

fn load_journal(jpath: &Path) -> Result<Journal> {
    let text = std::fs::read_to_string(jpath)
        .with_context(|| format!("reading journal {}", jpath.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing journal {}", jpath.display()))
}

/// Apply one loaded journal's originals to its properties file (only the
/// managed keys are ever restored), then delete the journal.
/// `allow_missing`: when the properties file itself is gone (server dir
/// deleted out from under Front Door), there is nothing to restore —
/// drop the journal loudly instead of failing forever. Only used on
/// unregister/orphan paths where the backend is going away for good;
/// disable/enable flows stay strict so a temporarily missing file
/// cannot silently strand desired values as future "originals".
fn restore_journal(jpath: &Path, journal: &Journal, allow_missing: bool) -> Result<()> {
    if journal.server_dir.trim().is_empty() {
        // Properties were never ours to edit (or a pre-identity journal with
        // no recoverable target): just drop the journal, loudly.
        tracing::warn!(
            journal = %jpath.display(),
            "journal has no server_dir; deleting without restoring properties"
        );
        std::fs::remove_file(jpath)
            .with_context(|| format!("deleting journal {}", jpath.display()))?;
        return Ok(());
    }
    let props = properties_path(&journal.server_dir);
    if !props.is_file() {
        if allow_missing {
            tracing::warn!(
                props = %props.display(),
                journal = %jpath.display(),
                "server.properties missing; dropping journal without restoring (target gone)"
            );
            std::fs::remove_file(jpath)
                .with_context(|| format!("deleting journal {}", jpath.display()))?;
            return Ok(());
        }
        bail!("cannot restore {}: file missing", props.display());
    }
    let mut lines = read_lines(&props)?;
    for (k, v) in &journal.originals {
        if MANAGED_KEYS.contains(&k.as_str()) {
            set_value(&mut lines, k, v.as_deref());
        } else {
            tracing::warn!(journal = %jpath.display(), key = %k, "ignoring unmanaged key in journal");
        }
    }
    write_lines(&props, &lines)?;
    std::fs::remove_file(jpath).with_context(|| format!("deleting journal {}", jpath.display()))?;
    Ok(())
}

/// Restore journaled originals for `cfg` and delete the journal. Returns
/// false when there was no journal (nothing to restore). The journal's
/// recorded identity must match `cfg` (id, server_dir, Crafty UUID).
/// Strict: a missing properties file is an error.
pub fn restore(state_dir: &Path, cfg: &BackendConfig) -> Result<bool> {
    restore_inner(state_dir, cfg, false)
}

/// Like [`restore`], but tolerates a missing server.properties (drops
/// the journal with a warning). For unregister: the backend entry must
/// be removable even when its server dir was deleted externally.
pub fn restore_allowing_missing(state_dir: &Path, cfg: &BackendConfig) -> Result<bool> {
    restore_inner(state_dir, cfg, true)
}

fn restore_inner(state_dir: &Path, cfg: &BackendConfig, allow_missing: bool) -> Result<bool> {
    let jpath = journal_path(state_dir, &cfg.id);
    if !jpath.is_file() {
        return Ok(false);
    }
    let journal = load_journal(&jpath)?;
    if allow_missing && !properties_path(&journal.server_dir).is_file() {
        // Unregister path (audit L6): the recorded server.properties
        // is gone (dir deleted/moved), so identity validation has
        // nothing left to protect — drop the journal loudly instead
        // of wedging unregister forever. Strict restore (disable)
        // never takes this branch.
        tracing::warn!(
            journal = %jpath.display(),
            backend = %cfg.id,
            "server.properties missing for journal; dropping journal without restoring (unregister path)"
        );
        std::fs::remove_file(&jpath)
            .with_context(|| format!("deleting journal {}", jpath.display()))?;
        return Ok(true);
    }
    journal.validate_for(cfg).with_context(|| {
        format!(
            "journal {} does not belong to backend {}",
            jpath.display(),
            cfg.id
        )
    })?;
    restore_journal(&jpath, &journal, allow_missing)?;
    Ok(true)
}

/// Restore journals whose backend id is no longer in the registry (entry
/// removed from TOML mid-life, or renamed id). The journal is
/// self-describing (server_dir recorded), so this runs before any enabled
/// backend re-applies its desired values at startup. Returns the restored
/// backend ids; per-journal failures are logged and returned as warnings in
/// the returned Vec's error channel via Err from the first failure after
/// attempting the rest — kept simple: returns ids restored, errors logged.
pub fn restore_orphans(state_dir: &Path, known_ids: &HashSet<String>) -> Vec<String> {
    let mut restored = Vec::new();
    let entries = match std::fs::read_dir(state_dir) {
        Ok(e) => e,
        Err(_) => return restored,
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix("-properties-journal.json") else {
            continue;
        };
        if known_ids.contains(id) {
            continue;
        }
        let jpath = entry.path();
        match load_journal(&jpath) {
            Ok(journal) => {
                if journal.backend_id != id {
                    tracing::warn!(
                        journal = %jpath.display(),
                        journal_backend = %journal.backend_id,
                        filename_backend = %id,
                        "orphan journal identity mismatch; quarantining by leaving it in place"
                    );
                    continue;
                }
                match restore_journal(&jpath, &journal, true) {
                    Ok(()) => {
                        tracing::info!(backend = %id, "restored orphaned properties journal (backend no longer registered)");
                        restored.push(id.to_string());
                    }
                    Err(e) => {
                        tracing::error!(backend = %id, error = %e, "failed to restore orphaned journal");
                    }
                }
            }
            Err(e) => {
                tracing::error!(journal = %jpath.display(), error = %e, "orphan journal unreadable; leaving in place");
            }
        }
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn setup(props_text: &str) -> (PathBuf, PathBuf, BackendConfig) {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("fd-props-test-{}-{}", std::process::id(), n));
        let server_dir = base.join("server");
        let state_dir = base.join("state");
        std::fs::create_dir_all(&server_dir).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(server_dir.join("server.properties"), props_text).unwrap();
        let cfg = BackendConfig {
            id: "t".into(),
            name: "T".into(),
            crafty_server_id: "00000000-0000-4000-8000-000000000001".into(),
            public_port: 25565,
            local_port: 25566,
            transfer_host: "127.0.0.1".into(),
            server_dir: server_dir.display().to_string(),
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
        (base, state_dir, cfg)
    }

    fn read_props(server_dir: &Path) -> Vec<String> {
        read_lines(&server_dir.join("server.properties")).unwrap()
    }

    #[test]
    fn apply_journals_originals_and_restore_reverts() {
        let original = "# comment\nmotd=Hello\nserver-ip=0.0.0.0\nserver-port=25599\n";
        let (base, state_dir, cfg) = setup(original);
        let desired = desired_values(&cfg);
        assert!(apply(&state_dir, &cfg, &desired).unwrap());
        let lines = read_props(Path::new(&cfg.server_dir));
        assert_eq!(get_value(&lines, "server-ip").as_deref(), Some("127.0.0.1"));
        assert_eq!(get_value(&lines, "server-port").as_deref(), Some("25566"));
        assert_eq!(
            get_value(&lines, "accepts-transfers").as_deref(),
            Some("true")
        );
        assert_eq!(get_value(&lines, "motd").as_deref(), Some("Hello"));
        assert!(lines.iter().any(|l| l == "# comment"));

        // Second apply (e.g. after crash restart) must keep the *originals*.
        assert!(apply(&state_dir, &cfg, &desired).unwrap());

        assert!(restore(&state_dir, &cfg).unwrap());
        let lines = read_props(Path::new(&cfg.server_dir));
        assert_eq!(get_value(&lines, "server-ip").as_deref(), Some("0.0.0.0"));
        assert_eq!(get_value(&lines, "server-port").as_deref(), Some("25599"));
        assert_eq!(get_value(&lines, "accepts-transfers"), None);
        assert!(!journal_exists(&state_dir, &cfg.id));
        // Restoring again is a no-op.
        assert!(!restore(&state_dir, &cfg).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn docker_shape_desires_blank_server_ip() {
        let (_, _, mut cfg) = setup("server-ip=\n");
        cfg.loopback_bind = false;
        let d = desired_values(&cfg);
        assert_eq!(d["server-ip"], "");
        assert_eq!(d["server-port"], "25566");
        // Docker-published with differing host/container ports: bind_port wins.
        cfg.bind_port = 25565;
        cfg.local_port = 25570;
        let d = desired_values(&cfg);
        assert_eq!(d["server-port"], "25565");
    }

    #[test]
    fn missing_properties_file_fails_apply() {
        let (base, state_dir, mut cfg) = setup("motd=x\n");
        std::fs::remove_file(Path::new(&cfg.server_dir).join("server.properties")).unwrap();
        cfg.local_port = 25566;
        assert!(apply(&state_dir, &cfg, &desired_values(&cfg)).is_err());
        assert!(!journal_exists(&state_dir, &cfg.id));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn journal_identity_mismatch_is_refused_and_orphans_restore() {
        let (base, state_dir, cfg) = setup("server-ip=0.0.0.0\nserver-port=1\n");
        assert!(apply(&state_dir, &cfg, &desired_values(&cfg)).unwrap());
        // Same id, different server_dir: apply and restore must refuse.
        let mut moved = cfg.clone();
        moved.server_dir = base.join("elsewhere").display().to_string();
        assert!(apply(&state_dir, &moved, &desired_values(&moved)).is_err());
        assert!(restore(&state_dir, &moved).is_err());
        // Orphan handling: id not in the known set -> restored from journal.
        let known: HashSet<String> = HashSet::new();
        let restored = restore_orphans(&state_dir, &known);
        assert_eq!(restored, vec!["t".to_string()]);
        let lines = read_props(Path::new(&cfg.server_dir));
        assert_eq!(get_value(&lines, "server-ip").as_deref(), Some("0.0.0.0"));
        assert_eq!(get_value(&lines, "server-port").as_deref(), Some("1"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_allowing_missing_drops_journal_when_props_deleted() {
        // Regression (real-test cleanup): server dir deleted externally
        // after a journal was written. Strict restore must fail (and
        // keep the journal); the unregister-tolerant restore must
        // succeed and drop the journal so the entry can be removed.
        let (base, state_dir, cfg) = setup("server-ip=0.0.0.0\nserver-port=25599\n");
        assert!(apply(&state_dir, &cfg, &desired_values(&cfg)).unwrap());
        std::fs::remove_file(Path::new(&cfg.server_dir).join("server.properties")).unwrap();
        assert!(restore(&state_dir, &cfg).is_err());
        assert!(journal_exists(&state_dir, &cfg.id));
        assert!(restore_allowing_missing(&state_dir, &cfg).unwrap());
        assert!(!journal_exists(&state_dir, &cfg.id));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn empty_server_dir_skips_apply() {
        let (base, state_dir, mut cfg) = setup("motd=x\n");
        cfg.server_dir = String::new();
        assert!(!apply(&state_dir, &cfg, &desired_values(&cfg)).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }
}
