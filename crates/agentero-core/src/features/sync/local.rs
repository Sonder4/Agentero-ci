//! Local sync state under `.agentero/` (ignored by the vault watcher, so
//! writes here never loop back as file-change events).
//!
//! - `.agentero/vault.json` — durable vault identity (UUID)
//! - `.agentero/sync/base.json` — manifest of the last successful sync
//! - `.agentero/sync/state.json` — last sync time / version for status UI
//! - `.agentero/sync/pushed.jsonl` — blobs uploaded but not yet published

use crate::error::AppError;
use crate::features::sync::snapshot::Manifest;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultIdentity {
    id: String,
    created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMeta {
    #[serde(default)]
    pub needs_merge: bool,
    #[serde(default)]
    pub last_sync_at: Option<String>,
    #[serde(default)]
    pub last_version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_key: Option<String>,
    /// Last failed pass's error message; cleared by the next success.
    /// Surfaced by the CLI `sync status` (the desktop reports it live via
    /// `sync:state` events instead).
    #[serde(default)]
    pub last_error: Option<String>,
    /// Skipped names whose notice the desktop last showed: remote names this
    /// file system cannot store and local names that read as ignored. Written
    /// only by `engine::acknowledge_skipped`, never by a pass; a pass whose
    /// list differs sets `SyncOutcome::skipped_changed`. Local only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_names: Vec<String>,
}

/// Record a failed pass on top of the existing meta (keeps last_sync_at /
/// last_version from the last success). Best-effort: a broken state.json
/// must not mask the sync error itself.
pub fn record_error(vault: &Path, error: &str) {
    let Ok(mut meta) = read_meta(vault) else {
        return;
    };
    meta.last_error = Some(error.to_string());
    let _ = write_meta(vault, &meta);
}

fn identity_path(vault: &Path) -> PathBuf {
    vault.join(".agentero").join("vault.json")
}

pub(super) fn sync_dir(vault: &Path) -> PathBuf {
    vault.join(".agentero").join("sync")
}

/// How the vault's file system folds names: two names that differ only in
/// the folded aspect are one file there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct NameFolding {
    /// Letter case (Windows, default macOS).
    pub case: bool,
    /// Unicode normalization form, NFC vs NFD (macOS).
    pub unicode: bool,
}

/// Probe the vault's file system once with a scratch file under the sync
/// directory: look it up again with its name upper-cased and NFD-decomposed.
pub(super) fn name_folding(vault: &Path) -> Result<NameFolding, AppError> {
    use unicode_normalization::UnicodeNormalization;
    let dir = sync_dir(vault);
    fs::create_dir_all(&dir)?;
    let probe = tempfile::Builder::new()
        .prefix("fold-")
        .suffix("-\u{e9}.tmp")
        .tempfile_in(&dir)?;
    let name = probe
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::message("name probe has a non-UTF-8 name"))?
        .to_owned();
    let exists = |other: String| other != name && dir.join(other).exists();
    Ok(NameFolding {
        case: exists(name.to_uppercase()),
        unicode: exists(name.nfd().collect()),
    })
}

pub(super) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::fs::json_store(path, value)
}

pub(super) fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, AppError> {
    match fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw)
            .map(Some)
            .map_err(|e| AppError::message(format!("invalid {}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Durable vault UUID, created on first use.
pub fn ensure_vault_id(vault: &Path) -> Result<String, AppError> {
    if let Some(identity) = read_json::<VaultIdentity>(&identity_path(vault))? {
        if !identity.id.trim().is_empty() {
            return Ok(identity.id);
        }
    }
    let identity = VaultIdentity {
        id: uuid::Uuid::new_v4().to_string(),
        created_at: crate::time::now_rfc3339_millis(),
    };
    write_json(&identity_path(vault), &identity)?;
    Ok(identity.id)
}

/// Adopt a remote store's vault id (first join of an existing remote).
pub fn set_vault_id(vault: &Path, id: &str) -> Result<(), AppError> {
    write_json(
        &identity_path(vault),
        &VaultIdentity {
            id: id.to_string(),
            created_at: crate::time::now_rfc3339_millis(),
        },
    )
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceIdentity {
    id: String,
    created_at: String,
}

/// Device id for the degraded-mode publish lock (its only use).
///
/// Derived from an installation id kept in the machine-local app data
/// directory (`%LOCALAPPDATA%\agentero\sync\install.json` on Windows, so it
/// never roams with a profile; the usual data directory elsewhere) and the
/// vault id, so a vault copied to another machine or installation gets a
/// different id. The old per-vault `.agentero/sync/device.json` travelled
/// with copies; it is never read or written. A lock written under an old id
/// is not cleaned up here and simply expires after `PUBLISH_LOCK_TTL_SECS`.
/// Two copies of one vault opened by the same installation share an id; the
/// lock itself keeps them apart (see `WebdavClient::try_acquire_publish_lock`).
pub fn ensure_device_id(vault: &Path) -> Result<String, AppError> {
    device_id_with(&crate::paths::agentero_local_data_dir().join("sync"), vault)
}

/// [`ensure_device_id`] with an explicit installation state directory.
pub(super) fn device_id_with(install_dir: &Path, vault: &Path) -> Result<String, AppError> {
    let install = ensure_install_id(install_dir)?;
    let vault_id = ensure_vault_id(vault)?;
    let digest = crate::features::sync::snapshot::hash_bytes(
        format!("agentero-sync-device\n{install}\n{vault_id}").as_bytes(),
    );
    // 32 lowercase hex characters: within the lock-key alphabet and length.
    Ok(digest[..32].to_owned())
}

/// Random per-installation id in `install_dir/install.json`, created on first
/// use. Creation never clobbers a file another process created first; an
/// unreadable file is replaced with a fresh id.
fn ensure_install_id(install_dir: &Path) -> Result<String, AppError> {
    use std::io::Write as _;
    let path = install_dir.join("install.json");
    let write_failed = |e: &dyn std::fmt::Display| {
        AppError::message(format!(
            "could not write sync install id {}: {e}",
            path.display()
        ))
    };
    let fresh = || DeviceIdentity {
        id: uuid::Uuid::new_v4().simple().to_string(),
        created_at: crate::time::now_rfc3339_millis(),
    };
    match read_json::<DeviceIdentity>(&path) {
        Ok(Some(identity)) if !identity.id.trim().is_empty() => return Ok(identity.id),
        Ok(None) => {
            let identity = fresh();
            fs::create_dir_all(install_dir).map_err(|e| write_failed(&e))?;
            let mut staged =
                tempfile::NamedTempFile::new_in(install_dir).map_err(|e| write_failed(&e))?;
            staged
                .write_all(&serde_json::to_vec(&identity)?)
                .map_err(|e| write_failed(&e))?;
            match staged.persist_noclobber(&path) {
                Ok(_) => return Ok(identity.id),
                // Another process created it first: adopt its id.
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Ok(Some(identity)) = read_json::<DeviceIdentity>(&path) {
                        if !identity.id.trim().is_empty() {
                            return Ok(identity.id);
                        }
                    }
                }
                Err(e) => return Err(write_failed(&e.error)),
            }
        }
        Ok(Some(_)) => log::warn!(
            target: "agentero::sync",
            "{} has an empty install id; generating a new one",
            path.display()
        ),
        Err(e) => log::warn!(
            target: "agentero::sync",
            "{e}; generating a new sync install id"
        ),
    }
    let identity = fresh();
    write_json(&path, &identity).map_err(|e| write_failed(&e))?;
    Ok(identity.id)
}

pub fn read_base(vault: &Path) -> Result<Manifest, AppError> {
    read_base_at(&sync_dir(vault))
}

pub fn write_base(vault: &Path, manifest: &Manifest) -> Result<(), AppError> {
    write_base_at(&sync_dir(vault), manifest)
}

pub fn read_meta(vault: &Path) -> Result<SyncMeta, AppError> {
    read_meta_at(&sync_dir(vault))
}

pub fn write_meta(vault: &Path, meta: &SyncMeta) -> Result<(), AppError> {
    write_meta_at(&sync_dir(vault), meta)
}

/// State directory of one mirror. The primary keeps its files directly in
/// [`sync_dir`] (existing vaults need no migration); mirrors are namespaced by
/// backend id so their base/state can never be read as the primary's.
pub(super) fn mirror_dir(vault: &Path, backend_id: &str) -> PathBuf {
    sync_dir(vault).join("mirrors").join(backend_id)
}

pub(super) fn read_base_at(dir: &Path) -> Result<Manifest, AppError> {
    Ok(read_json(&dir.join("base.json"))?.unwrap_or_default())
}

pub(super) fn write_base_at(dir: &Path, manifest: &Manifest) -> Result<(), AppError> {
    write_json(&dir.join("base.json"), manifest)
}

pub(super) fn read_meta_at(dir: &Path) -> Result<SyncMeta, AppError> {
    Ok(read_json(&dir.join("state.json"))?.unwrap_or_default())
}

pub(super) fn write_meta_at(dir: &Path, meta: &SyncMeta) -> Result<(), AppError> {
    write_json(&dir.join("state.json"), meta)
}

/// Record a failed mirror pass in that mirror's own state file, so one failing
/// mirror cannot overwrite the primary's `lastError` (or another mirror's).
pub(super) fn record_error_at(dir: &Path, error: &str) {
    let Ok(mut meta) = read_meta_at(dir) else {
        return;
    };
    meta.last_error = Some(error.to_string());
    let _ = write_meta_at(dir, &meta);
}

/// Forget local sync state (disconnect). Keeps the vault identity.
pub(super) fn clear(lock: &super::lock::SyncLock) -> Result<(), AppError> {
    let vault = lock.vault();
    clear_staged(vault)?;
    for name in [
        "base.json",
        "state.json",
        "pushed.jsonl",
        "pending.json",
        "accepted.json",
        "webdav-journal.json",
    ] {
        match fs::remove_file(sync_dir(vault).join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
    }
    // Mirror state lives in nested directories; the primary's files are flat.
    match fs::remove_dir_all(sync_dir(vault).join("mirrors")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => (),
    }
    Ok(())
}

const STAGE_PREFIX: &str = "download-";

pub(super) fn stage_file(vault: &Path) -> Result<tempfile::NamedTempFile, AppError> {
    Ok(tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .suffix(".tmp")
        .tempfile_in(sync_dir(vault))?)
}

pub(super) fn clear_staged(vault: &Path) -> Result<(), AppError> {
    let dir = sync_dir(vault);
    fs::create_dir_all(&dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(STAGE_PREFIX) && name.ends_with(".tmp"))
            && entry.file_type()?.is_file()
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub(super) fn mark_catalog_dirty(vault: &Path) -> Result<(), AppError> {
    let dir = sync_dir(vault);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("catalog.dirty"), [])?;
    Ok(())
}

// ---- Pushed-blob log -------------------------------------------------------
//
// Blobs a pass uploaded but never got to publish, so the next pass can skip
// them instead of re-sending every byte on a conditional PUT. Appended per
// blob rather than written once at the
// end: a rate-limit error, a quit or an aborted task must not lose the record.
// The first line pins the remote store, because skipping an upload a different
// store never received would publish a manifest referencing missing blobs.

fn pushed_path(vault: &Path) -> PathBuf {
    sync_dir(vault).join("pushed.jsonl")
}

fn pushed_header(store_id: &str) -> String {
    format!("#{store_id}")
}

/// Hashes already uploaded to `store_id`. A log left by a different store is
/// removed rather than kept: appending under a header that no longer matches
/// would strand it, and the records are worthless for the new store anyway.
pub fn read_pushed(vault: &Path, store_id: &str) -> HashSet<String> {
    let path = pushed_path(vault);
    let Ok(raw) = fs::read_to_string(&path) else {
        return HashSet::new();
    };
    let mut lines = raw.lines();
    if lines.next() == Some(pushed_header(store_id).as_str()) {
        return lines
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
    }
    let _ = fs::remove_file(&path);
    HashSet::new()
}

/// Record one uploaded blob. Best-effort: a lost record only costs a redundant
/// upload, so a write failure must not fail the pass it is bookkeeping for.
pub fn record_pushed(vault: &Path, store_id: &str, hash: &str) {
    let path = pushed_path(vault);
    let result = (|| -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if file.metadata()?.len() == 0 {
            writeln!(file, "{}", pushed_header(store_id))?;
        }
        writeln!(file, "{hash}")
    })();
    if let Err(e) = result {
        log::warn!(target: "agentero::sync", "record pushed blob {hash}: {e}");
    }
}

/// Forget the log: a published manifest now covers those blobs, and it is the
/// authority every device consults.
pub fn clear_pushed(vault: &Path) {
    let _ = fs::remove_file(pushed_path(vault));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushed_log_appends_dedupes_and_is_scoped_to_one_store() {
        let vault =
            std::env::temp_dir().join(format!("agentero-sync-local-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&vault).unwrap();

        assert!(read_pushed(&vault, "store-a").is_empty());
        record_pushed(&vault, "store-a", "h1");
        record_pushed(&vault, "store-a", "h2");
        // The same hash again after a second aborted pass.
        record_pushed(&vault, "store-a", "h1");
        assert_eq!(
            read_pushed(&vault, "store-a"),
            HashSet::from(["h1".to_string(), "h2".to_string()])
        );

        // Another store inherits nothing, and recording for it retires the
        // old log so the two cannot end up interleaved under one header.
        assert!(read_pushed(&vault, "store-b").is_empty());
        record_pushed(&vault, "store-b", "h3");
        assert_eq!(
            read_pushed(&vault, "store-b"),
            HashSet::from(["h3".to_string()])
        );
        assert!(read_pushed(&vault, "store-a").is_empty());

        clear_pushed(&vault);
        assert!(read_pushed(&vault, "store-b").is_empty());

        let _ = fs::remove_dir_all(&vault);
    }

    #[test]
    fn disconnect_also_forgets_the_pushed_log() {
        let vault =
            std::env::temp_dir().join(format!("agentero-sync-local-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&vault).unwrap();
        record_pushed(&vault, "store-a", "h1");
        let lock = super::super::lock::SyncLock::acquire(&vault).unwrap();
        clear(&lock).unwrap();
        assert!(super::super::lock::SyncLock::try_acquire(&vault)
            .unwrap()
            .is_none());
        drop(lock);
        assert!(read_pushed(&vault, "store-a").is_empty());
        let _ = fs::remove_dir_all(&vault);
    }

    #[test]
    fn copied_vault_gets_a_different_device_id_per_installation() {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        fs::create_dir_all(&vault).unwrap();
        let install_a = root.path().join("install-a");
        let install_b = root.path().join("install-b");

        let a = device_id_with(&install_a, &vault).unwrap();
        // Same installation again (a restart): the id is stable.
        assert_eq!(device_id_with(&install_a, &vault).unwrap(), a);

        // The vault copied byte for byte, opened by another installation.
        let copy = root.path().join("copy");
        fs::create_dir_all(copy.join(".agentero")).unwrap();
        fs::copy(identity_path(&vault), identity_path(&copy)).unwrap();
        assert_eq!(
            ensure_vault_id(&copy).unwrap(),
            ensure_vault_id(&vault).unwrap()
        );
        let b = device_id_with(&install_b, &copy).unwrap();
        assert_ne!(a, b);

        // Both ids are valid lock-key names.
        for id in [&a, &b] {
            assert_eq!(id.len(), 32);
            assert!(id
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        }
    }

    #[test]
    fn legacy_device_json_is_left_alone_and_not_used() {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        let legacy = sync_dir(&vault).join("device.json");
        write_json(
            &legacy,
            &DeviceIdentity {
                id: "legacyid0000000000000000000000ab".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
            },
        )
        .unwrap();
        let before = fs::read(&legacy).unwrap();
        let id = device_id_with(&root.path().join("install"), &vault).unwrap();
        assert_ne!(id, "legacyid0000000000000000000000ab");
        assert_eq!(fs::read(&legacy).unwrap(), before);
    }

    #[test]
    fn corrupt_install_id_is_replaced_not_fatal() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("install");
        fs::create_dir_all(&install).unwrap();
        let path = install.join("install.json");
        for corrupt in [&b"{not json"[..], b"", br#"{"id":"  ","createdAt":"x"}"#] {
            fs::write(&path, corrupt).unwrap();
            let id = ensure_install_id(&install).unwrap();
            assert_eq!(id.len(), 32);
            // The replacement is durable: the next call reads the same id.
            assert_eq!(ensure_install_id(&install).unwrap(), id);
        }
    }

    #[test]
    fn install_id_is_created_once_and_reused() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("nested").join("install");
        let first = ensure_install_id(&install).unwrap();
        let raw = fs::read(install.join("install.json")).unwrap();
        assert_eq!(ensure_install_id(&install).unwrap(), first);
        assert_eq!(fs::read(install.join("install.json")).unwrap(), raw);
    }

    #[test]
    fn unwritable_install_dir_names_install_json() {
        let root = tempfile::tempdir().unwrap();
        // A file where the directory should be: nothing can be created.
        let install = root.path().join("install");
        fs::write(&install, b"not a dir").unwrap();
        let error = ensure_install_id(&install).unwrap_err().to_string();
        assert!(error.contains("install.json"), "{error}");
    }
}
