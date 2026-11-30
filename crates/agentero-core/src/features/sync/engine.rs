//! Sync engine: content-addressed blobs + immutable manifests + one mutable
//! `HEAD` pointer advanced with compare-and-swap.
//!
//! Remote layout under the configured prefix:
//!
//! ```text
//! vault.json                  { vaultId, formatVersion, encryption }
//! HEAD                        { version, manifestKey, updatedAt }   ← CAS
//! manifests/<v>-<nonce>.json.gz
//! blobs/<aa>/<sha256>         gzip(file content)
//! ```
//!
//! One pass = scan → three-way merge against the last synced manifest →
//! stage verified bytes → upload blobs and manifest → CAS `HEAD` → apply locally. A lost CAS re-runs the merge against the winner's manifest.
//!
//! Passes that would change nothing stop early: an up-to-date vault returns
//! after the single `HEAD` read, and a pass whose merged manifest matches the
//! remote one adopts it instead of publishing. Request-metered backends
//! (Nutstore: 600 per 30 min on a free plan) make the idle cost the dominant
//! one, and republishing mtime drift used to advance `HEAD` forever.
//!
//! A pass interrupted mid-upload resumes instead of starting over:
//! `.agentero/sync/pushed.jsonl` records the blobs it already sent, which no
//! manifest can vouch for until `HEAD` moves.

use crate::error::AppError;
use crate::features::sync::config::{self, SyncBackendConfig, SyncBackendKind};
use crate::features::sync::local::{self, SyncMeta};
use crate::features::sync::scope;
use crate::features::sync::snapshot::{self, FileEntry, Manifest, SyncScope};
use crate::features::sync::store::{PutCondition, PutOutcome, RemoteStore, SyncStore};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

mod apply;
mod journal;
mod recovery;
use apply::prepare_local;
pub use journal::configure_webdav_journal;

pub const FORMAT_VERSION: u32 = 1;
const HEAD_KEY: &str = "HEAD";
const VAULT_KEY: &str = "vault.json";
const MAX_CAS_RETRIES: usize = 5;
/// Decompressed manifest cap; a vault of 1M files serializes to ~150MB.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteVaultInfo {
    vault_id: String,
    format_version: u32,
    encryption: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HeadPointer {
    pub(super) version: u64,
    pub(super) manifest_key: String,
    pub(super) updated_at: String,
}

pub(super) fn validate_drive_vault(bytes: &[u8]) -> Result<(), AppError> {
    let info: RemoteVaultInfo = serde_json::from_slice(bytes)?;
    if info.format_version != FORMAT_VERSION
        || info.encryption != "none"
        || uuid::Uuid::parse_str(&info.vault_id).is_err()
    {
        return Err(AppError::message("invalid Google Drive vault identity"));
    }
    Ok(())
}

#[derive(Debug, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    pub version: u64,
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted_local: usize,
    pub removed_remote: usize,
    pub conflict_copies: Vec<String>,
    /// Remote files skipped because this device cannot store their names
    /// (Windows only); they keep syncing between the other devices. Every
    /// pass lists all of them.
    pub unstorable: Vec<String>,
    /// Local files never synced because their names end with a dot or space
    /// and read as an ignored name once that is trimmed (`node_modules.`,
    /// `x.tmp.`). Every pass lists all of them.
    pub ignored_names: Vec<String>,
    /// Whether `unstorable` and `ignored_names` together differ from the list
    /// whose notice was last shown on this device (`acknowledge_skipped`).
    /// The desktop shows the notice only then. A pass never records it, so a
    /// background pass or the CLI cannot swallow the notice.
    pub skipped_changed: bool,
    /// Remote entries a local-to-remote overwrite removed because no device
    /// may hold their names (`sync_remote_unsafe_path`); not part of
    /// `removed_remote`. A count only: the names are untrusted remote input.
    /// Zero for every other pass.
    pub dropped_unsafe: usize,
}

/// `(phase, current, total)` — totals of 0 mean indeterminate.
pub type Progress<'a> = &'a (dyn Fn(&str, usize, usize) + Send + Sync);

/// Test the configured endpoint and its conditional-write semantics.
pub async fn test_connection(vault: &Path, cfg: &SyncBackendConfig) -> Result<bool, AppError> {
    crate::features::sync::ensure_vault_sync_available(vault)?;
    if let Some(state) = journal::binding(vault, cfg)? {
        let client = super::webdav::WebdavClient::new(cfg)?;
        state.verify_remote(&client).await?;
        client.test_journal().await?;
        return Ok(false);
    }
    if cfg.backend == SyncBackendKind::Git {
        crate::features::sync::git::test_connection(vault, cfg).await?;
        return Ok(true);
    }
    // The probe must measure the server, not echo the persisted verdict: a
    // config re-saved with a different address (or after the server's
    // behavior changed) must re-evaluate conditional-write support instead
    // of preserving a stale `conditional_writes = false`.
    let mut probe = cfg.clone();
    crate::features::sync::config::hydrate_agentero(&mut probe);
    let client = SyncStore::new(&probe, vault)?;
    client.ensure_root().await?;
    client.probe_conditional_writes().await
}

async fn sync_vault(
    vault: &Path,
    cfg: &SyncBackendConfig,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    crate::features::sync::ensure_vault_sync_available(vault)?;
    if let Some(state) = journal::binding(vault, cfg)? {
        return journal::run(vault, cfg, state, progress).await;
    }
    if cfg.backend == SyncBackendKind::Git {
        if recovery::unfinished(vault)? {
            return Err(AppError::message(
                "unfinished object sync; restore its binding or disconnect explicitly",
            ));
        }
        return crate::features::sync::git::sync_vault(vault, cfg, progress).await;
    }
    let mut cfg = cfg.clone();
    crate::features::sync::config::hydrate_agentero(&mut cfg);
    let client = SyncStore::new(&cfg, vault)?;
    run_sync(vault, &cfg, &client, progress).await
}

/// One sync pass under the cross-process vault lock: the desktop Host, the
/// CLI and cron jobs on the same machine serialize here. Fails with the
/// `sync_busy` domain code while another process is mid-pass, and records
/// any failure into `.agentero/sync/state.json` (`last_error`) so
/// `sync status` can explain the last failed pass.
pub async fn sync_vault_locked(
    lock: &super::lock::SyncLock,
    cfg: &SyncBackendConfig,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let vault = lock.vault();
    match sync_vault(vault, cfg, progress).await {
        Ok(outcome) => Ok(outcome),
        Err(e) => {
            local::record_error(vault, &e.to_string());
            Err(e)
        }
    }
}

/// Engine core, generic over the storage contract: `sync_vault` plugs in the
/// configured backend; tests can plug in an in-memory store instead.
async fn run_sync<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    run_sync_with(vault, cfg, client, NameRules::HOST, progress).await
}

/// [`run_sync`] under explicit file-name rules, so tests can drive the
/// Windows skip path on any platform.
async fn run_sync_with<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    names: NameRules,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    progress("scan", 0, 0);
    // Pin both the merge baseline and the pushed-blob log to this store.
    let store_id = snapshot::hash_bytes(cfg.remote_identity().as_bytes());
    local::clear_staged(vault)?;
    recovery::resume(vault, &store_id, client).await?;
    let meta = local::read_meta(vault)?;
    let repointed = meta.store_id.as_deref().is_some_and(|id| id != store_id);
    let base = if repointed {
        Manifest::default()
    } else {
        local::read_base(vault)?
    };
    if !repointed
        && (meta.store_id.is_some() || meta.last_sync_at.is_none())
        && base.version != meta.last_version
    {
        return Err(AppError::message(
            "incomplete sync checkpoint; back up the vault before rebinding",
        ));
    }
    let base_scope = base.scope;
    let base_version = base.version;
    let mut base_files = visible_files(base.files.clone(), &cfg.scope);
    let scan_cache = if meta.needs_merge {
        Manifest::default()
    } else {
        base
    };
    let (local_files, ignored) = scan_local(vault, scan_cache, cfg.scope).await?;

    let mut outcome = SyncOutcome::default();
    // Opt-in degraded protocol (WebDAV only, phase 1): resolved from the live
    // probe on the first attempt, then stable across CAS retries.
    let mut degraded = false;
    for attempt in 0..MAX_CAS_RETRIES {
        progress("pull", 0, 0);
        let head = client.get(HEAD_KEY).await?;
        let (head_ptr, head_etag) = match &head {
            Some((bytes, etag)) => (
                Some(serde_json::from_slice::<HeadPointer>(bytes)?),
                Some(etag.clone()),
            ),
            None => (None, None),
        };

        if !repointed
            && meta.manifest_key.is_some()
            && !head_ptr.as_ref().is_some_and(|head| {
                head.version > meta.last_version
                    || (head.version == meta.last_version
                        && Some(&head.manifest_key) == meta.manifest_key.as_ref())
            })
        {
            return Err(AppError::message(
                "remote HEAD diverged from the last sync; refusing to infer deletions",
            ));
        }

        // A later attempt is a CAS retry, which always has work in flight.
        if attempt == 0 {
            // Up to date: HEAD still points at the manifest this vault last
            // agreed on, no local file changed content since, and this
            // device is using the same scope as before. One request
            // instead of a full pull/merge/publish pass — backends meter
            // requests per account (Nutstore allows 600 per 30 min on a free
            // plan), so the steady state has to be cheap. Sync history is
            // required because a first pass must establish the remote
            // identity; a no-op pass writes nothing, so skipping the
            // handshake below is what makes the single request possible.
            let up_to_date = !meta.needs_merge
                && meta.last_sync_at.is_some()
                && meta.store_id.as_deref() == Some(store_id.as_str())
                && head_ptr.as_ref().is_some_and(|p| {
                    p.version == meta.last_version
                        && p.version == base_version
                        && meta.manifest_key.as_deref() == Some(p.manifest_key.as_str())
                })
                && base_scope == cfg.scope
                // Skipped remote entries sit in the base but can never be
                // scanned here; they must not defeat the idle pass.
                && same_storable_content(&local_files, &base_files, names);
            if up_to_date {
                outcome.version = meta.last_version;
                // The pass succeeded (nothing to do); a stale failure note
                // from an earlier pass must not survive it.
                if meta.last_error.is_some() {
                    let mut cleared = meta.clone();
                    cleared.last_error = None;
                    local::write_meta(vault, &cleared)?;
                }
                // Still report what is skipped: a file renamed to `x.tmp.`
                // leaves the scan unchanged, so only this pass can notice it.
                // The base already holds the remote entries this device
                // cannot store, so neither list costs a request.
                outcome.unstorable = base_files
                    .keys()
                    .filter(|path| !names.storable(path))
                    .cloned()
                    .collect();
                fill_skipped(vault, &mut outcome, ignored);
                return Ok(outcome);
            }
            degraded = resolve_degraded(cfg, client).await?;
            ensure_remote_identity(vault, client, degraded).await?;
            // A new or reset store has no baseline against which it could
            // have deleted local files. Start by publishing the local scan.
            if head_ptr.is_none() {
                base_files.clear();
            }
        }

        // Conditional publication needs a usable strong ETag; the degraded
        // protocol takes the publish lock instead and ignores ETags entirely.
        if !degraded {
            if let Some(tag) = &head_etag {
                PutCondition::IfMatch(tag.clone()).header()?;
            }
        }
        // Keep the authoritative remote manifest intact. A device that skips
        // an asset carries its remote entry forward without transferring it.
        let remote_manifest = match &head_ptr {
            Some(ptr) => Some(load_manifest(client, ptr).await?),
            None => None,
        };
        let remote_scope = remote_manifest
            .as_ref()
            .map(|m| m.scope)
            .unwrap_or_default();
        let empty = BTreeMap::new();
        let remote_files = remote_manifest.as_ref().map_or(&empty, |m| &m.files);

        let plan = merge_with(
            &base_files,
            &local_files,
            remote_files,
            &cfg.scope,
            &remote_scope,
            names,
        );
        let merged = &plan.merged;
        validate_tree(merged)?;
        check_publishable(merged, remote_files)?;
        let prepared = prepare_local(vault, client, &plan, &local_files, progress).await?;

        let adopt = head_ptr
            .as_ref()
            .filter(|_| same_content(merged, remote_files));
        let accepted = if let Some(head) = adopt {
            recovery::save(
                vault,
                &store_id,
                head,
                &cfg.scope,
                &plan,
                &local_files,
                true,
            )?;
            head.clone()
        } else {
            outcome.uploaded += plan
                .upload_missing(vault, &store_id, client, remote_files, progress)
                .await?;
            progress("finalize", 0, 0);
            let new_version = head_ptr
                .as_ref()
                .map_or(0, |p| p.version)
                .checked_add(1)
                .ok_or_else(|| AppError::message("sync version exhausted"))?;
            let nonce = uuid::Uuid::new_v4().simple().to_string();
            let nonce = if cfg.backend == SyncBackendKind::GoogleDrive {
                nonce.as_str()
            } else {
                &nonce[..8]
            };
            let manifest_key = format!("manifests/{new_version:010}-{nonce}.json.gz");
            let manifest = Manifest {
                version: new_version,
                files: merged.clone(),
                // Old clients could omit entries entirely. Keep that ambiguity
                // for absent paths while preserving every explicit remote entry.
                scope: remote_scope,
            };
            validate_manifest(&manifest)?;
            if client
                .put(
                    &manifest_key,
                    gzip(&serde_json::to_vec(&manifest)?)?,
                    PutCondition::IfNoneMatch,
                )
                .await?
                != PutOutcome::Ok
            {
                continue;
            }
            let next_head = HeadPointer {
                version: new_version,
                manifest_key,
                updated_at: now(),
            };
            let head_bytes = serde_json::to_vec(&next_head)?;
            recovery::save(
                vault,
                &store_id,
                &next_head,
                &cfg.scope,
                &plan,
                &local_files,
                false,
            )?;
            let lost_race = if degraded {
                !publish_head_locked(vault, client, &head_bytes, head_ptr.as_ref()).await?
            } else {
                let condition = match head_etag {
                    Some(etag) => PutCondition::IfMatch(etag),
                    None => PutCondition::IfNoneMatch,
                };
                client.put(HEAD_KEY, head_bytes, condition).await? == PutOutcome::PreconditionFailed
            };
            if lost_race {
                recovery::discard(vault)?;
                continue;
            }
            recovery::accept(vault)?;
            next_head
        };
        prepared.apply(vault, &plan, &local_files, &mut outcome)?;
        outcome.removed_remote = remote_files
            .keys()
            .filter(|path| !merged.contains_key(*path))
            .count();
        record_sync(vault, &store_id, &accepted, &cfg.scope, plan.merged, false)?;
        recovery::finish(vault)?;
        local::clear_pushed(vault);
        refresh_catalog_if_needed(vault)?;
        fill_skipped(vault, &mut outcome, ignored);
        outcome.version = accepted.version;
        return Ok(outcome);
    }
    Err(AppError::message(
        "sync contention: too many concurrent updates, try again",
    ))
}

async fn scan_local(
    vault: &Path,
    cache: Manifest,
    scope: SyncScope,
) -> Result<(BTreeMap<String, FileEntry>, Vec<String>), AppError> {
    let dir = vault.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::features::paper::catalog::sidecar::flush_pending(&dir)?;
        refresh_catalog_if_needed(&dir)?;
        snapshot::scan_vault_reporting(&dir, &cache, &scope)
    })
    .await
    .map_err(|e| AppError::message(format!("scan task: {e}")))?
}

/// Read-only impact preview for both overwrite directions.
pub async fn overwrite_preview(
    vault: &Path,
    cfg: &SyncBackendConfig,
    direction: OverwriteDirection,
) -> Result<OverwritePreview, AppError> {
    crate::features::sync::ensure_vault_sync_available(vault)?;
    ensure_webdav_overwrite(cfg)?;
    let client = SyncStore::new(cfg, vault)?;
    overwrite_preview_with(vault, cfg, &client, direction, NameRules::HOST).await
}

fn ensure_webdav_overwrite(cfg: &SyncBackendConfig) -> Result<(), AppError> {
    if cfg.backend != SyncBackendKind::Webdav {
        return Err(AppError::message(
            "manual overwrite is only supported for WebDAV sync",
        ));
    }
    Ok(())
}

async fn overwrite_preview_with<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    direction: OverwriteDirection,
    names: NameRules,
) -> Result<OverwritePreview, AppError> {
    let local_files = visible_files(scan_local_read_only(vault, cfg.scope).await?, &cfg.scope);
    let head = client.get(HEAD_KEY).await?;
    let head_ptr = match &head {
        Some((bytes, _)) => Some(serde_json::from_slice::<HeadPointer>(bytes)?),
        None => None,
    };
    if direction == OverwriteDirection::RemoteToLocal && head_ptr.is_none() {
        return Err(AppError::domain(
            "sync_remote_history_missing",
            "Remote sync history is missing; local files were left untouched",
        ));
    }
    let mut dropped_unsafe = 0;
    let remote_manifest = match &head_ptr {
        // The overwrite that would replace an unreadable manifest must still
        // be previewable; see `load_manifest_for_overwrite`.
        Some(ptr) if direction == OverwriteDirection::LocalToRemote => {
            let (manifest, dropped) = load_manifest_for_overwrite(client, ptr).await?;
            dropped_unsafe = dropped;
            Some(manifest)
        }
        Some(ptr) => Some(load_manifest(client, ptr).await?),
        None => None,
    };
    let empty = BTreeMap::new();
    let remote_files = remote_manifest.as_ref().map_or(&empty, |m| &m.files);
    let mut preview = OverwritePreview {
        remote_version: head_ptr.as_ref().map_or(0, |p| p.version),
        dropped_unsafe,
        ..Default::default()
    };
    match direction {
        OverwriteDirection::RemoteToLocal => {
            let plan = plan_remote_mirror(&local_files, remote_files, &cfg.scope, names);
            preview.will_delete_local = plan.delete_local.len();
            preview.will_download = plan.downloads.len();
        }
        OverwriteDirection::LocalToRemote => {
            let remote_hashes: HashSet<&str> =
                remote_files.values().map(|e| e.hash.as_str()).collect();
            preview.will_upload = local_files
                .values()
                .filter(|e| !remote_hashes.contains(e.hash.as_str()))
                .count();
            preview.will_remove_remote = remote_files
                .keys()
                .filter(|path| names.storable(path) && !local_files.contains_key(*path))
                .count();
        }
    }
    Ok(preview)
}

/// Manual overwrite under the caller's SyncLock; failures are recorded into
/// `last_error` exactly like an ordinary pass.
pub async fn overwrite_locked(
    lock: &super::lock::SyncLock,
    cfg: &SyncBackendConfig,
    direction: OverwriteDirection,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let vault = lock.vault();
    let result = async {
        crate::features::sync::ensure_vault_sync_available(vault)?;
        ensure_webdav_overwrite(cfg)?;
        if recovery::unfinished(vault)? {
            return Err(AppError::message(
                "unfinished object sync; restore its binding or disconnect explicitly",
            ));
        }
        let client = SyncStore::new(cfg, vault)?;
        match direction {
            OverwriteDirection::RemoteToLocal => {
                force_pull(vault, cfg, &client, NameRules::HOST, progress).await
            }
            OverwriteDirection::LocalToRemote => {
                force_push(vault, cfg, &client, NameRules::HOST, progress).await
            }
        }
    }
    .await;
    match result {
        Ok(outcome) => Ok(outcome),
        Err(e) => {
            local::record_error(vault, &e.to_string());
            Err(e)
        }
    }
}

/// Remote overwrites local: mirror the remote HEAD manifest onto disk and
/// adopt it as the base. No new version is published. Divergent local
/// content is discarded by explicit user choice (confirmation dialog upstream).
async fn force_pull<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    names: NameRules,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let store_id = snapshot::hash_bytes(cfg.remote_identity().as_bytes());
    local::clear_staged(vault)?;
    ensure_remote_identity(vault, client, false).await?;
    progress("pull", 0, 0);
    let Some((head_bytes, _)) = client.get(HEAD_KEY).await? else {
        return Err(AppError::domain(
            "sync_remote_history_missing",
            "Remote sync history is missing; local files were left untouched",
        ));
    };
    let head_ptr: HeadPointer = serde_json::from_slice(&head_bytes)?;
    let remote_manifest = load_manifest(client, &head_ptr).await?;
    let (scanned, ignored) = scan_local(vault, Manifest::default(), cfg.scope).await?;
    let local_files = visible_files(scanned.clone(), &cfg.scope);
    let plan = plan_remote_mirror(&local_files, &remote_manifest.files, &cfg.scope, names);
    validate_tree(&plan.merged)?;
    let prepared = prepare_local(vault, client, &plan, &scanned, progress).await?;
    let mut outcome = SyncOutcome::default();
    recovery::save(
        vault, &store_id, &head_ptr, &cfg.scope, &plan, &scanned, true,
    )?;
    prepared.apply(vault, &plan, &scanned, &mut outcome)?;
    record_sync(vault, &store_id, &head_ptr, &cfg.scope, plan.merged, false)?;
    recovery::finish(vault)?;
    local::clear_pushed(vault);
    refresh_catalog_if_needed(vault)?;
    report_overwrite_skips(&mut outcome, ignored);
    outcome.version = head_ptr.version;
    Ok(outcome)
}

/// Local overwrites remote: publish the local scan as HEAD version + 1.
/// Remote-only entries drop out of the manifest; peers infer the deletions
/// through their ordinary three-way merge. Old manifests and blobs stay on
/// the store, so the superseded remote state remains recoverable until GC.
/// No local mutation happens, hence no staged apply or recovery journal.
async fn force_push<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    names: NameRules,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let store_id = snapshot::hash_bytes(cfg.remote_identity().as_bytes());
    local::clear_staged(vault)?;
    let degraded = resolve_degraded(cfg, client).await?;
    ensure_remote_identity(vault, client, degraded).await?;
    let (scanned, ignored) = scan_local(vault, Manifest::default(), cfg.scope).await?;
    let merged = visible_files(scanned, &cfg.scope);
    validate_tree(&merged)?;
    let plan = MergePlan {
        merged: merged.clone(),
        ..Default::default()
    };
    let mut outcome = SyncOutcome::default();
    let empty = BTreeMap::new();
    for attempt in 0..MAX_CAS_RETRIES {
        if attempt > 0 {
            progress("pull", 0, 0);
        }
        let head = client.get(HEAD_KEY).await?;
        let head_ptr = match &head {
            Some((bytes, _)) => Some(serde_json::from_slice::<HeadPointer>(bytes)?),
            None => None,
        };
        let (remote_manifest, dropped_unsafe) = match &head_ptr {
            Some(ptr) => {
                let (manifest, dropped) = load_manifest_for_overwrite(client, ptr).await?;
                (Some(manifest), dropped)
            }
            None => (None, 0),
        };
        let remote_files = remote_manifest.as_ref().map_or(&empty, |m| &m.files);
        let remote_scope = remote_manifest
            .as_ref()
            .map(|m| m.scope)
            .unwrap_or_default();
        // Remote names this device cannot store were never scanned here; an
        // overwrite from this side must not drop them for everyone else.
        let mut merged = merged.clone();
        outcome.unstorable.clear();
        for (path, entry) in remote_files {
            if !names.storable(path) && !merged.contains_key(path) {
                merged.insert(path.clone(), entry.clone());
                outcome.unstorable.push(path.clone());
            }
        }
        check_publishable(&merged, remote_files)?;
        outcome.uploaded += plan
            .upload_missing(vault, &store_id, client, remote_files, progress)
            .await?;
        let new_version = head_ptr
            .as_ref()
            .map_or(0, |p| p.version)
            .checked_add(1)
            .ok_or_else(|| AppError::message("sync version exhausted"))?;
        let manifest_key = format!(
            "manifests/{new_version:010}-{}.json.gz",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        let next_head = HeadPointer {
            version: new_version,
            manifest_key: manifest_key.clone(),
            updated_at: now(),
        };
        let manifest = Manifest {
            version: new_version,
            files: merged.clone(),
            // Keep the remote's scope declaration; this pass has no new
            // exclusions to announce beyond what the store already carries.
            scope: remote_scope,
        };
        validate_manifest(&manifest)?;
        if client
            .put(
                &manifest_key,
                gzip(&serde_json::to_vec(&manifest)?)?,
                PutCondition::IfNoneMatch,
            )
            .await?
            != PutOutcome::Ok
        {
            continue;
        }
        let head_bytes = serde_json::to_vec(&next_head)?;
        let lost_race = if degraded {
            !publish_head_locked(vault, client, &head_bytes, head_ptr.as_ref()).await?
        } else {
            let condition = match &head {
                Some((_, etag)) => PutCondition::IfMatch(etag.clone()),
                None => PutCondition::IfNoneMatch,
            };
            client.put(HEAD_KEY, head_bytes, condition).await? == PutOutcome::PreconditionFailed
        };
        if lost_race {
            continue;
        }
        outcome.removed_remote = remote_files
            .keys()
            .filter(|path| !merged.contains_key(*path))
            .count();
        record_sync(
            vault,
            &store_id,
            &next_head,
            &cfg.scope,
            merged.clone(),
            false,
        )?;
        local::clear_pushed(vault);
        report_overwrite_skips(&mut outcome, ignored);
        outcome.dropped_unsafe = dropped_unsafe;
        outcome.version = new_version;
        return Ok(outcome);
    }
    Err(AppError::message(
        "sync contention: too many concurrent updates, try again",
    ))
}

/// Degraded-mode HEAD publication: acquire the publish lock, re-read HEAD
/// (a changed pointer rebases like a lost CAS), plain-PUT, read back, release.
/// `Ok(false)` means "lost the race or could not hold the lock" — the caller
/// rebases and retries; transport failures propagate as errors.
async fn publish_head_locked<S: RemoteStore>(
    vault: &Path,
    client: &S,
    head_bytes: &[u8],
    expected_head: Option<&HeadPointer>,
) -> Result<bool, AppError> {
    use crate::features::sync::store::LockOutcome;
    let device_id = local::ensure_device_id(vault)?;
    for attempt in 0..MAX_CAS_RETRIES {
        if attempt > 0 {
            // Jitter keeps two devices whose locks tied from retrying in
            // lockstep and tying again.
            let jitter = u64::from(uuid::Uuid::new_v4().as_bytes()[0]) * 2;
            tokio::time::sleep(std::time::Duration::from_millis(
                300 * attempt as u64 + jitter,
            ))
            .await;
        }
        let acquired = match client.try_acquire_publish_lock(&device_id).await? {
            LockOutcome::Acquired { since } => since,
            LockOutcome::Busy => continue,
            LockOutcome::Unsupported => {
                return Err(AppError::message(
                    "degraded sync requires the WebDAV backend",
                ));
            }
        };
        let result = async {
            let head = client.get(HEAD_KEY).await?;
            let current = match &head {
                Some((bytes, _)) => Some(serde_json::from_slice::<HeadPointer>(bytes)?),
                None => None,
            };
            let unchanged = match (&current, expected_head) {
                (Some(a), Some(b)) => a.version == b.version && a.manifest_key == b.manifest_key,
                (None, None) => true,
                _ => false,
            };
            if !unchanged {
                return Ok(false);
            }
            // `acquired` predates the lock's PUT and every check around it;
            // abort with half the TTL as margin so an expired lock can never
            // reach the publication (Joplin rule: own lock expired — cancel).
            if acquired.elapsed().as_secs() >= (super::store::PUBLISH_LOCK_TTL_SECS as u64) / 2 {
                return Ok(false);
            }
            client
                .put(HEAD_KEY, head_bytes.to_vec(), PutCondition::Unconditional)
                .await?;
            // Best-effort detection of a concurrent publisher that slipped
            // through arbitration; a mismatch rebases like a lost CAS.
            match client.get(HEAD_KEY).await? {
                Some((bytes, _)) if bytes == head_bytes => Ok(true),
                _ => Ok(false),
            }
        }
        .await;
        let _ = client.release_publish_lock(&device_id).await;
        return result;
    }
    Ok(false)
}

/// Which side wins a manual overwrite. `RemoteToLocal` mirrors the remote
/// HEAD manifest onto disk (discarding divergent local content);
/// `LocalToRemote` publishes the local scan as the new HEAD (superseding
/// remote changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OverwriteDirection {
    RemoteToLocal,
    LocalToRemote,
}

/// Impact preview for the confirmation dialog. Counts only; computed without
/// any local or remote write.
#[derive(Debug, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OverwritePreview {
    /// Local files the remote does not have (force pull deletes them).
    pub will_delete_local: usize,
    /// Remote files force pull downloads or restores over local edits.
    pub will_download: usize,
    /// Remote files absent locally (force push drops them from the manifest).
    pub will_remove_remote: usize,
    /// Blobs force push uploads (local content the remote lacks).
    pub will_upload: usize,
    pub remote_version: u64,
    /// Remote entries force push also removes because no device may hold
    /// their names (`sync_remote_unsafe_path`), counted apart from
    /// `will_remove_remote`. A count only: the names are untrusted remote
    /// input.
    pub dropped_unsafe: usize,
}

/// Resolve the degraded protocol from a live probe: supported store — false;
/// ignoring store + per-device opt-in on WebDAV — true; otherwise the
/// localized hard stop. Phase 1 keeps degraded sync WebDAV-only.
async fn resolve_degraded<S: RemoteStore>(
    cfg: &SyncBackendConfig,
    client: &S,
) -> Result<bool, AppError> {
    if client.probe_conditional_writes().await? {
        return Ok(false);
    }
    if cfg.allow_degraded_sync && cfg.backend == SyncBackendKind::Webdav {
        return Ok(true);
    }
    Err(AppError::domain(
        super::SYNC_NO_CONDITIONAL_WRITES,
        "remote does not enforce conditional writes; sync stopped without changing vault files",
    ))
}

/// Force-pull plan: remote membership wins wholesale within the sync scope.
/// Divergent local bytes are discarded (no conflict copies — the user chose
/// overwrite). `delete_local` is sorted because the staged apply resolves
/// directory replacements with a binary search.
fn plan_remote_mirror(
    local_files: &BTreeMap<String, FileEntry>,
    remote_files: &BTreeMap<String, FileEntry>,
    sync_scope: &SyncScope,
    names: NameRules,
) -> MergePlan {
    let mut plan = MergePlan {
        merged: remote_files.clone(),
        ..Default::default()
    };
    // Scope-excluded categories stay inert: never downloaded, never deleted.
    let visible_remote = visible_files(remote_files.clone(), sync_scope);
    for (path, entry) in &visible_remote {
        if !names.storable(path) {
            plan.unstorable.push(path.clone());
            continue;
        }
        if local_files
            .get(path)
            .is_some_and(|local| local.hash == entry.hash)
        {
            continue;
        }
        plan.downloads.push((path.clone(), entry.clone()));
    }
    for path in local_files.keys() {
        if !remote_files.contains_key(path) {
            plan.delete_local.push(path.clone());
        }
    }
    plan.delete_local.sort();
    plan.delete_local.dedup();
    plan.downloads.sort_by(|a, b| a.0.cmp(&b.0));
    plan
}

/// Read-only scan for the overwrite preview: never flushes pending sidecars
/// or refreshes the catalog.
async fn scan_local_read_only(
    vault: &Path,
    scope: SyncScope,
) -> Result<BTreeMap<String, FileEntry>, AppError> {
    let dir = vault.to_owned();
    let cache = local::read_base(vault)?;
    tokio::task::spawn_blocking(move || snapshot::scan_vault(&dir, &cache, &scope))
        .await
        .map_err(|e| AppError::message(format!("scan task: {e}")))?
}

fn record_sync(
    vault: &Path,
    store_id: &str,
    head: &HeadPointer,
    sync_scope: &SyncScope,
    files: BTreeMap<String, FileEntry>,
    needs_merge: bool,
) -> Result<(), AppError> {
    let skipped_names = local::read_meta(vault)
        .map(|meta| meta.skipped_names)
        .unwrap_or_default();
    local::write_base(
        vault,
        &Manifest {
            version: head.version,
            files: visible_files(files, sync_scope),
            scope: *sync_scope,
        },
    )?;
    local::write_meta(
        vault,
        &SyncMeta {
            needs_merge,
            last_sync_at: Some(now()),
            last_version: head.version,
            store_id: Some(store_id.to_owned()),
            manifest_key: Some(head.manifest_key.clone()),
            last_error: None,
            skipped_names,
        },
    )
}

async fn load_manifest(client: &impl RemoteStore, ptr: &HeadPointer) -> Result<Manifest, AppError> {
    let manifest = fetch_manifest(client, ptr).await?;
    validate_manifest(&manifest)?;
    check_manifest_version(&manifest, ptr)?;
    Ok(manifest)
}

/// Download and parse the manifest HEAD points at, without checking its
/// entries.
async fn fetch_manifest(
    client: &impl RemoteStore,
    ptr: &HeadPointer,
) -> Result<Manifest, AppError> {
    let name = ptr.manifest_key.strip_prefix("manifests/").filter(|name| {
        !name.is_empty() && !name.contains(['/', '\\', '?', '#', '%']) && name.ends_with(".json.gz")
    });
    if name.is_none() {
        return Err(AppError::message("invalid manifest key"));
    }
    let Some((bytes, _)) = client.get(&ptr.manifest_key).await? else {
        // The key is remote input: escaped, and kept out of the error text
        // that `last_error` stores and the settings pane shows.
        log::debug!(
            target: "agentero::sync",
            "HEAD names a missing manifest {:?}",
            ptr.manifest_key
        );
        return Err(AppError::message(
            "the remote manifest HEAD names is missing",
        ));
    };
    Ok(serde_json::from_slice(&gunzip_limited(
        &bytes,
        MAX_MANIFEST_BYTES,
    )?)?)
}

fn check_manifest_version(manifest: &Manifest, ptr: &HeadPointer) -> Result<(), AppError> {
    if manifest.version != ptr.version {
        return Err(AppError::message(
            "HEAD version does not match its manifest",
        ));
    }
    Ok(())
}

/// The manifest a local-to-remote overwrite replaces, and how many of its
/// entries were dropped. One that names a path no device may hold
/// (`sync_remote_unsafe_path`) stops every other pass, so republishing over
/// it is the way out: its unsafe entries are dropped and the rest still
/// counts. They are dropped before the tree is checked, so a file/directory
/// clash that only an unsafe entry causes (`x.tmp.` beside `x.tmp./b`) does
/// not stop the overwrite either. The preview and the result report what the
/// overwrite removes, entries this device cannot store are carried into the
/// new manifest, names it published before stay publishable, and uploads are
/// deduplicated against it. Any other error (a missing manifest, a bad hash,
/// a clash between safe entries, a version mismatch) still stops the
/// overwrite. The manifest is downloaded once.
async fn load_manifest_for_overwrite(
    client: &impl RemoteStore,
    ptr: &HeadPointer,
) -> Result<(Manifest, usize), AppError> {
    let mut manifest = fetch_manifest(client, ptr).await?;
    let before = manifest.files.len();
    manifest.files.retain(|rel, _| remote_path_is_safe(rel));
    let dropped = before - manifest.files.len();
    if dropped > 0 {
        // A count only: the dropped names are untrusted remote input.
        log::warn!(
            target: "agentero::sync",
            "overwriting a remote manifest: dropped {dropped} unsafe entries"
        );
    }
    validate_manifest(&manifest)?;
    check_manifest_version(&manifest, ptr)?;
    Ok((manifest, dropped))
}

/// First contact: create or verify the remote store identity.
/// A vault that never synced adopts an existing remote id (joining a store);
/// a vault with sync history refuses a foreign store.
async fn ensure_remote_identity<S: RemoteStore>(
    vault: &Path,
    client: &S,
    degraded: bool,
) -> Result<String, AppError> {
    let vault_id = local::ensure_vault_id(vault)?;
    match client.get(VAULT_KEY).await? {
        Some((bytes, _)) => {
            let info: RemoteVaultInfo = serde_json::from_slice(&bytes)
                .map_err(|_| AppError::message("remote vault.json is not a sync store"))?;
            if info.format_version > FORMAT_VERSION {
                return Err(AppError::message(
                    "remote sync store uses a newer format; update the app",
                ));
            }
            if info.vault_id == vault_id {
                return Ok(vault_id);
            }
            if local::read_base(vault)?.version == 0
                && local::read_meta(vault)?.last_sync_at.is_none()
            {
                local::set_vault_id(vault, &info.vault_id)?;
                return Ok(info.vault_id);
            }
            Err(AppError::message(
                "remote sync store belongs to a different vault",
            ))
        }
        None => {
            let info = RemoteVaultInfo {
                vault_id: vault_id.clone(),
                format_version: FORMAT_VERSION,
                encryption: "none".into(),
            };
            // Lost create race → re-verify against the winner.
            if degraded {
                // No create-if-absent guarantee on this store: plain PUT, then
                // read back so a foreign vault id is detected instead of
                // silently adopted.
                client
                    .put(
                        VAULT_KEY,
                        serde_json::to_vec_pretty(&info)?,
                        PutCondition::Unconditional,
                    )
                    .await?;
                let Some((bytes, _)) = client.get(VAULT_KEY).await? else {
                    return Err(AppError::message(
                        "remote vault.json vanished after creation",
                    ));
                };
                let stored: RemoteVaultInfo = serde_json::from_slice(&bytes)
                    .map_err(|_| AppError::message("remote vault.json is not a sync store"))?;
                if stored.vault_id != vault_id {
                    return Err(AppError::message(
                        "remote sync store belongs to a different vault",
                    ));
                }
                return Ok(vault_id);
            }
            match client
                .put(
                    VAULT_KEY,
                    serde_json::to_vec_pretty(&info)?,
                    PutCondition::IfNoneMatch,
                )
                .await?
            {
                PutOutcome::Ok => {
                    // Stores that ignore If-None-Match (Nutstore) let two
                    // concurrent creators both succeed; read back so a foreign
                    // vault id is detected instead of silently adopted.
                    let Some((bytes, _)) = client.get(VAULT_KEY).await? else {
                        return Err(AppError::message(
                            "remote vault.json vanished after creation",
                        ));
                    };
                    let stored: RemoteVaultInfo = serde_json::from_slice(&bytes)
                        .map_err(|_| AppError::message("remote vault.json is not a sync store"))?;
                    if stored.vault_id != vault_id {
                        return Err(AppError::message(
                            "remote sync store belongs to a different vault",
                        ));
                    }
                    Ok(vault_id)
                }
                PutOutcome::PreconditionFailed => {
                    Box::pin(ensure_remote_identity(vault, client, degraded)).await
                }
            }
        }
    }
}

/// Remote manifests are untrusted input: paths feed `vault.join` for
/// write/delete and hashes feed `blob_key`, so reject anything that could
/// escape the vault or index outside `blobs/`.
fn validate_manifest(manifest: &Manifest) -> Result<(), AppError> {
    let unsafe_paths: Vec<&String> = manifest
        .files
        .keys()
        .filter(|rel| !remote_path_is_safe(rel))
        .collect();
    if !unsafe_paths.is_empty() {
        for rel in unsafe_paths.iter().take(UNSAFE_NAMES_LOGGED) {
            log::debug!(target: "agentero::sync", "unsafe remote file name {rel:?}");
        }
        return Err(unsafe_remote_paths(unsafe_paths.len()));
    }
    // Every path is safe from here on, so the messages below may name them.
    validate_tree(&manifest.files)?;
    for (rel, entry) in &manifest.files {
        if entry.hash.len() != 64
            || !entry
                .hash
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(AppError::message(format!(
                "remote manifest has an invalid hash for {rel}"
            )));
        }
    }
    Ok(())
}

/// How many unsafe remote names one refusal writes to the debug log.
const UNSAFE_NAMES_LOGGED: usize = 16;

/// Reject a remote vault-relative path that could escape the vault or name a
/// file sync never touches. Shared by manifest entries and journal retires.
fn validate_remote_path(rel: &str) -> Result<(), AppError> {
    if remote_path_is_safe(rel) {
        return Ok(());
    }
    log::debug!(target: "agentero::sync", "unsafe remote file name {rel:?}");
    Err(unsafe_remote_paths(1))
}

/// Whether a remote vault-relative path stays inside the vault and names a
/// file sync touches (see `unsafe_remote_segment`).
fn remote_path_is_safe(rel: &str) -> bool {
    !(rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.split('/').any(unsafe_remote_segment))
}

/// The refusal of `count` unsafe remote names. It names none of them: they
/// are untrusted remote input (control characters included), and the text
/// reaches `last_error` and the settings pane. The debug log has them,
/// escaped.
fn unsafe_remote_paths(count: usize) -> AppError {
    AppError::domain(
        "sync_remote_unsafe_path",
        format!(
            "remote has {count} unsafe file name(s): republish from one device with a \
             local-to-remote overwrite, or point sync at an empty store"
        ),
    )
}

/// Whether one segment of a remote path marks the whole remote record as
/// untrusted.
///
/// Windows strips trailing dots and spaces from every segment, so `.. `,
/// `...` and `.git.` would resolve to `..` or `.git`. Those are refused on
/// every platform, because a manifest published anywhere can reach a Windows
/// device. Names that only Windows cannot hold as-is (a plain trailing dot or
/// space, reserved device names like `CON`, a drive prefix like `C:x`) are
/// valid remote entries: a Windows device skips just that entry
/// ([`storable_here`]) and keeps syncing the rest.
fn unsafe_remote_segment(segment: &str) -> bool {
    segment.trim_end_matches(['.', ' ']).is_empty()
        || snapshot::is_ignored_name(segment)
        || segment.chars().any(char::is_control)
}

/// Which file system's naming rules the planners apply. Production uses this
/// host's ([`NameRules::HOST`]); tests pass Windows rules on every platform,
/// so the skip path also runs on Linux CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NameRules {
    pub(super) windows: bool,
}

impl NameRules {
    pub(super) const HOST: Self = Self {
        windows: cfg!(windows),
    };
    #[cfg(test)]
    pub(super) const WINDOWS: Self = Self { windows: true };
    #[cfg(test)]
    pub(super) const POSIX: Self = Self { windows: false };

    /// Whether a file system following these rules can hold `path` under
    /// exactly that name.
    pub(super) fn storable(self, path: &str) -> bool {
        storable_on(path, self.windows)
    }
}

/// Whether `path` can be stored under exactly that name on Windows
/// (`windows`) or elsewhere. Only Windows rewrites or aliases names (trailing
/// dots and spaces, device names, `:` drive prefixes and streams); elsewhere
/// every remote-valid path is storable.
pub(super) fn storable_on(path: &str, windows: bool) -> bool {
    !windows || unportable_segment(path).is_none()
}

/// [`storable_on`] for this host. Only the last check before touching the
/// disk uses it; the planners take [`NameRules`].
pub(super) fn storable_here(path: &str) -> bool {
    NameRules::HOST.storable(path)
}

/// [`same_content`] over the entries `names` can store. Skipped remote
/// entries stay in the base but can never be scanned, so comparing them would
/// make every pass on Windows a full pull and merge.
fn same_storable_content(
    a: &BTreeMap<String, FileEntry>,
    b: &BTreeMap<String, FileEntry>,
    names: NameRules,
) -> bool {
    if !names.windows {
        return same_content(a, b);
    }
    let mut a = a.iter().filter(|(path, _)| names.storable(path));
    let mut b = b.iter().filter(|(path, _)| names.storable(path));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((pa, ea)), Some((pb, eb))) if pa == pb && ea.hash == eb.hash => {}
            _ => return false,
        }
    }
}

/// Fill the skip lists of `outcome` and flag whether they differ from the
/// list whose notice this device last showed. Writes nothing: whoever shows
/// the notice records it ([`acknowledge_skipped`]), so an unseen background
/// pass or a CLI run on the same vault cannot swallow it, and a pass that
/// already published cannot fail on this bookkeeping.
///
/// The flag compares one merged list, so a name that moves from `unstorable`
/// to `ignored_names` (or back) counts as unchanged. That is accepted: the
/// file is skipped either way and the user was already told about it.
fn fill_skipped(vault: &Path, outcome: &mut SyncOutcome, mut ignored: Vec<String>) {
    outcome.unstorable.sort();
    outcome.unstorable.dedup();
    ignored.sort();
    ignored.dedup();
    let mut skipped: Vec<String> = outcome.unstorable.iter().chain(&ignored).cloned().collect();
    skipped.sort();
    skipped.dedup();
    // An unreadable state file reads as "nothing shown yet": at worst the
    // notice repeats.
    let shown = local::read_meta(vault)
        .map(|meta| meta.skipped_names)
        .unwrap_or_default();
    outcome.skipped_changed = shown != skipped;
    if outcome.skipped_changed {
        // Background passes never acknowledge, so `skipped_changed` stays true
        // on every pass of an auto-sync-only vault. Warn once per distinct
        // list in this process; repeats go to debug.
        let first_time = remember_warned_ignored(vault, &ignored);
        for path in &ignored {
            if first_time {
                log::warn!(
                    target: "agentero::sync",
                    "not syncing {path}: its name ends with a dot or space and reads as an \
                     ignored name; rename it"
                );
            } else {
                log::debug!(
                    target: "agentero::sync",
                    "still not syncing {path}: its name reads as an ignored name"
                );
            }
        }
    }
    outcome.ignored_names = ignored;
}

/// The ignored-name list last warned about, per vault, in this process.
static WARNED_IGNORED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Vec<String>>>,
> = std::sync::LazyLock::new(Default::default);

/// Record `ignored` as warned for `vault`; true when it differs from the list
/// warned last time (so this pass should warn).
fn remember_warned_ignored(vault: &Path, ignored: &[String]) -> bool {
    // One vault can be reached under several spellings (letter case, a
    // trailing separator, a `\\?\` prefix): key it by its canonical path.
    let key = crate::fs::canonicalize_best_effort(vault);
    let mut warned = WARNED_IGNORED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if warned.get(&key).is_some_and(|last| last == ignored) {
        return false;
    }
    warned.insert(key, ignored.to_vec());
    true
}

/// Record that the skip notice for `names` was shown, so later passes with
/// the same list report `skipped_changed = false`. Called by the desktop after
/// it displays the notice, under the vault's sync lock.
pub fn acknowledge_skipped(
    lock: &super::lock::SyncLock,
    mut names: Vec<String>,
) -> Result<(), AppError> {
    names.sort();
    names.dedup();
    let vault = lock.vault();
    let mut meta = local::read_meta(vault)?;
    if meta.skipped_names == names {
        return Ok(());
    }
    meta.skipped_names = names;
    local::write_meta(vault, &meta)
}

/// Skip lists of a manual overwrite: always reported in full and never
/// recorded, since the user asked for this pass and sees its result.
fn report_overwrite_skips(outcome: &mut SyncOutcome, mut ignored: Vec<String>) {
    outcome.unstorable.sort();
    outcome.unstorable.dedup();
    ignored.sort();
    ignored.dedup();
    outcome.ignored_names = ignored;
}

/// Shape check shared by remote manifests and every tree this device
/// publishes. Names that only some devices can store are deliberately not
/// rejected here: a remote entry is never refused or rewritten for them (a
/// case-sensitive device keeps syncing both twins). This device instead
/// refuses to newly publish such a name ([`check_publishable`]) and to write
/// twins its file system would merge (`apply::check_name_collisions`).
fn validate_tree<T>(files: &BTreeMap<String, T>) -> Result<(), AppError> {
    for path in files.keys() {
        if path
            .match_indices('/')
            .any(|(offset, _)| files.contains_key(&path[..offset]))
        {
            return Err(AppError::message(format!(
                "file/directory conflict at {path}; preserve both versions and rename one"
            )));
        }
    }
    Ok(())
}

/// Identity of a path on a file system that folds names as `folding` says:
/// two paths with the same key are one file there.
pub(super) fn collision_key(path: &str, folding: local::NameFolding) -> String {
    use unicode_normalization::UnicodeNormalization;
    let path: String = if folding.unicode {
        path.nfc().collect()
    } else {
        path.to_owned()
    };
    if folding.case {
        path.to_lowercase()
    } else {
        path
    }
}

/// Two sync paths this device's file system would store as one file.
/// `sync_name_collision`: the settings pane localizes it and reads both paths
/// back from the leading "sync paths {a} and {b} differ" words.
pub(super) fn name_collision_error(first: &str, second: &str) -> AppError {
    AppError::domain(
        "sync_name_collision",
        format!(
            "sync paths {first} and {second} differ only in letter case or Unicode form, \
             and this device's file system stores them as one file; rename one on a \
             device that keeps both"
        ),
    )
}

/// The first segment of `path` that some supported device cannot create.
pub(super) fn unportable_segment(path: &str) -> Option<&str> {
    path.split('/').find(|segment| !portable_segment(segment))
}

/// A sync path some supported device cannot create.
/// `sync_unportable_name`: the settings pane localizes it and reads the path
/// back from the leading "sync path {path} cannot be stored" words.
pub(super) fn unportable_name_error(path: &str, segment: &str) -> AppError {
    AppError::domain(
        "sync_unportable_name",
        format!(
            "sync path {path} cannot be stored on every device: {segment:?} is a reserved \
             Windows name, ends with a dot or space, or contains a control character or \
             one of < > : \" | ? * \\; rename it"
        ),
    )
}

/// Refuse to publish a local name that some supported device cannot create.
/// Only what this pass would newly publish is checked: an entry identical to
/// the one `reference` (the remote side) already holds was published
/// elsewhere and is carried through untouched, so a device that received
/// such a file keeps syncing instead of being blocked by it.
fn check_publishable(
    published: &BTreeMap<String, FileEntry>,
    reference: &BTreeMap<String, FileEntry>,
) -> Result<(), AppError> {
    for (path, entry) in published {
        let Some(segment) = unportable_segment(path) else {
            continue;
        };
        if reference
            .get(path)
            .is_some_and(|old| old.hash == entry.hash)
        {
            continue;
        }
        return Err(unportable_name_error(path, segment));
    }
    Ok(())
}

/// Whether one path segment can be created as-is on Windows, macOS and Linux.
fn portable_segment(segment: &str) -> bool {
    if segment.ends_with(['.', ' '])
        || segment
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\'))
    {
        return false;
    }
    // Windows reserves device names with any extension: `CON`, `nul.md`.
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    !device
}

#[derive(Default)]
struct MergePlan {
    merged: BTreeMap<String, FileEntry>,
    downloads: Vec<(String, FileEntry)>,
    delete_local: Vec<String>,
    /// `(original rel, conflict-copy rel)` — copy the local file aside before
    /// the remote version overwrites it.
    preserve_local: Vec<(String, String)>,
    conflict_copies: Vec<String>,
    /// Remote paths this file system cannot store as named; left untouched.
    unstorable: Vec<String>,
}

impl MergePlan {
    async fn upload_missing(
        &self,
        vault: &Path,
        store_id: &str,
        client: &impl RemoteStore,
        remote_files: &BTreeMap<String, FileEntry>,
        progress: Progress<'_>,
    ) -> Result<usize, AppError> {
        let mut uploaded = 0;
        let remote_hashes: HashSet<&str> = remote_files.values().map(|e| e.hash.as_str()).collect();
        let mut pushed = local::read_pushed(vault, store_id);
        let uploads: Vec<(&String, &FileEntry)> = self
            .merged
            .iter()
            .filter(|(_, e)| !remote_hashes.contains(e.hash.as_str()))
            .collect();
        let total = uploads.len();
        for (i, (rel, entry)) in uploads.into_iter().enumerate() {
            progress("upload", i + 1, total);
            // Also covers two paths with identical content in one pass.
            if pushed.contains(&entry.hash) {
                continue;
            }
            // A preserved conflict copy is staged by `prepare_local` and applied only
            // after publication, so upload from the original file it is taken
            // from; `read_blob` verifies the content hash either way.
            let source = self
                .preserve_local
                .iter()
                .find(|(_, copy)| copy == rel)
                .map_or(rel, |(from, _)| from);
            client
                .put(
                    &blob_key(&entry.hash),
                    read_blob(vault, source, entry)?,
                    PutCondition::IfNoneMatch,
                )
                .await?;
            pushed.insert(entry.hash.clone());
            local::record_pushed(vault, store_id, &entry.hash);
            uploaded += 1;
        }

        Ok(uploaded)
    }
}

fn visible_files(
    mut files: BTreeMap<String, FileEntry>,
    sync_scope: &SyncScope,
) -> BTreeMap<String, FileEntry> {
    if !sync_scope.is_all() {
        let roots = scope::paper_roots(files.keys().map(String::as_str));
        files.retain(|path, _| !scope::excluded(sync_scope, path, &roots));
    }
    files
}

/// Three-way merge per path. Only-one-side changes win outright; both-changed
/// Markdown keeps the newer version and saves the loser as a conflict copy;
/// everything else (sidecars, marks, binaries) is last-writer-wins by mtime.
/// Delete-vs-modify keeps the modification.
///
/// A local exclusion preserves the remote entry without transferring bytes.
/// A legacy remote omission in a filtered category cannot delete local data.
///
/// Tests only, under this host's name rules: use it only where the result
/// does not depend on which names this device can store; anything about
/// names goes through [`merge_with`] with explicit [`NameRules`].
#[cfg(test)]
fn merge(
    base: &BTreeMap<String, FileEntry>,
    local: &BTreeMap<String, FileEntry>,
    remote: &BTreeMap<String, FileEntry>,
    local_scope: &SyncScope,
    remote_scope: &SyncScope,
) -> MergePlan {
    merge_with(
        base,
        local,
        remote,
        local_scope,
        remote_scope,
        NameRules::HOST,
    )
}

/// [`merge`] under explicit file-name rules ([`NameRules`]).
fn merge_with(
    base: &BTreeMap<String, FileEntry>,
    local: &BTreeMap<String, FileEntry>,
    remote: &BTreeMap<String, FileEntry>,
    local_scope: &SyncScope,
    remote_scope: &SyncScope,
    names: NameRules,
) -> MergePlan {
    let mut plan = MergePlan::default();
    let mut paths: Vec<&String> = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect();
    paths.sort();
    paths.dedup();
    let roots = if local_scope.is_all() && remote_scope.is_all() {
        Default::default()
    } else {
        scope::paper_roots(paths.iter().map(|path| path.as_str()))
    };

    for path in paths {
        let b = base.get(path);
        let l = local.get(path);
        let r = remote.get(path);

        // A name this file system cannot hold stays inert here, like a
        // scope-excluded path: the remote entry is carried through, never
        // downloaded, and its absence locally never reads as a delete.
        if !names.storable(path) {
            if let Some(entry) = r.or(l) {
                plan.merged.insert(path.clone(), entry.clone());
            }
            if r.is_some() {
                plan.unstorable.push(path.clone());
            }
            continue;
        }
        if scope::excluded(local_scope, path, &roots) {
            if let Some(entry) = r {
                plan.merged.insert(path.clone(), entry.clone());
            }
            continue;
        }
        if r.is_none() && scope::excluded(remote_scope, path, &roots) {
            if let Some(entry) = l {
                plan.merged.insert(path.clone(), entry.clone());
            }
            continue;
        }

        let same = |a: Option<&FileEntry>, b: Option<&FileEntry>| match (a, b) {
            (Some(x), Some(y)) => x.hash == y.hash,
            (None, None) => true,
            _ => false,
        };

        if same(l, r) {
            if let Some(entry) = l {
                plan.merged.insert(path.clone(), entry.clone());
            }
        } else if same(r, b) {
            // Local-only change (edit or delete) wins; deletion = omit.
            if let Some(entry) = l {
                plan.merged.insert(path.clone(), entry.clone());
            }
        } else if same(l, b) {
            // Remote-only change wins.
            match r {
                Some(entry) => {
                    plan.downloads.push((path.clone(), entry.clone()));
                    plan.merged.insert(path.clone(), entry.clone());
                }
                None => plan.delete_local.push(path.clone()),
            }
        } else {
            match (l, r) {
                // Divergent edits.
                (Some(le), Some(re)) => {
                    let remote_newer = re.mtime_ms >= le.mtime_ms;
                    let lower = path.to_ascii_lowercase();
                    if lower.ends_with(".md") || lower.ends_with(".table.json") {
                        let loser = if remote_newer { le } else { re };
                        let copy = (1..)
                            .map(|index| conflict_name(path, &loser.hash, index))
                            .find(|name| {
                                ![base, local, remote, &plan.merged]
                                    .iter()
                                    .any(|files| files.contains_key(name))
                            })
                            .expect("unbounded conflict names");
                        plan.conflict_copies.push(copy.clone());
                        if remote_newer {
                            plan.preserve_local.push((path.clone(), copy.clone()));
                            plan.merged.insert(copy, le.clone());
                            plan.downloads.push((path.clone(), re.clone()));
                            plan.merged.insert(path.clone(), re.clone());
                        } else {
                            plan.downloads.push((copy.clone(), re.clone()));
                            plan.merged.insert(copy, re.clone());
                            plan.merged.insert(path.clone(), le.clone());
                        }
                    } else if remote_newer {
                        plan.downloads.push((path.clone(), re.clone()));
                        plan.merged.insert(path.clone(), re.clone());
                    } else {
                        plan.merged.insert(path.clone(), le.clone());
                    }
                }
                // Delete vs modify → keep the modification.
                (Some(le), None) => {
                    plan.merged.insert(path.clone(), le.clone());
                }
                (None, Some(re)) => {
                    plan.downloads.push((path.clone(), re.clone()));
                    plan.merged.insert(path.clone(), re.clone());
                }
                (None, None) => {}
            }
        }
    }
    plan
}

/// Whether two manifests carry identical content, ignoring mtime: a download
/// rewrites the file with a fresh local mtime, so mtime drift alone must never
/// read as a change worth publishing.
fn same_content(a: &BTreeMap<String, FileEntry>, b: &BTreeMap<String, FileEntry>) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(path, entry)| b.get(path).is_some_and(|o| o.hash == entry.hash))
}

/// Downloaded sidecars / deleted paper folders must be reflected in catalog.
pub(super) fn refresh_catalog_if_needed(vault: &Path) -> Result<(), AppError> {
    let marker = local::sync_dir(vault).join("catalog.dirty");
    if marker.try_exists()? {
        crate::features::paper::catalog::papers::rebuild_from_disk(vault)?;
        crate::features::paper::catalog::papers::prune_missing(vault)?;
        fs::remove_file(marker)?;
    }
    Ok(())
}

fn blob_key(hash: &str) -> String {
    format!("blobs/{}/{hash}", &hash[..2])
}

fn read_blob(vault: &Path, rel: &str, entry: &FileEntry) -> Result<Vec<u8>, AppError> {
    let raw = fs::read(vault.join(rel))?;
    if snapshot::hash_bytes(&raw) != entry.hash {
        return Err(AppError::message(format!(
            "{rel} changed during sync; run sync again"
        )));
    }
    gzip(&raw)
}

fn conflict_name(path: &str, hash: &str, index: u64) -> String {
    let stamp = &hash[..hash.len().min(12)];
    let stamp = if index == 1 {
        stamp.to_string()
    } else {
        format!("{stamp}-{index}")
    };
    if path.to_ascii_lowercase().ends_with(".table.json") {
        let stem = &path[..path.len() - ".table.json".len()];
        return format!("{stem} (conflict {stamp}).table.json");
    }
    match path.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem} (conflict {stamp}).{ext}"),
        None => format!("{path} (conflict {stamp})"),
    }
}

// ---- Read-only mirrors -----------------------------------------------------
//
// A mirror is an output target, never an input: a pass publishes the vault's
// local state and never merges the mirror's manifest back. Two bidirectional
// backends would each carry their own merge base and fight over deletions, so
// the authoritative side stays singular by construction.

/// Test a mirror binding. Unlike [`test_connection`], the primary's rules do
/// not apply: a Git mirror branch is only a push target (the vault's own branch
/// and `origin` stay untouched), and object-store mirrors just need a usable
/// root with conditional writes for the HEAD CAS.
pub async fn test_mirror_connection(
    vault: &Path,
    cfg: &SyncBackendConfig,
) -> Result<bool, AppError> {
    crate::features::sync::ensure_vault_sync_available(vault)?;
    if cfg.backend == SyncBackendKind::Git {
        crate::features::sync::git::test_mirror_connection(vault, cfg).await?;
        return Ok(true);
    }
    let client = SyncStore::new(cfg, vault)?;
    client.ensure_root().await?;
    client.probe_conditional_writes().await
}

/// One pass that publishes `cfg` as a read-only mirror of `vault`.
///
/// The remote layout matches the primary's, so another Agentero can still open
/// the mirror as a normal store; this device just never reads it back.
pub async fn publish_mirror(
    vault: &Path,
    cfg: &SyncBackendConfig,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    crate::features::sync::ensure_vault_sync_available(vault)?;
    if cfg.backend == SyncBackendKind::Git {
        return crate::features::sync::git::publish_mirror(vault, cfg, progress).await;
    }
    let client = SyncStore::new(cfg, vault)?;
    client.ensure_root().await?;
    run_mirror(vault, cfg, &client, NameRules::HOST, progress).await
}

async fn run_mirror<S: RemoteStore>(
    vault: &Path,
    cfg: &SyncBackendConfig,
    client: &S,
    names: NameRules,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let store_id = config::backend_identity(cfg);
    let state_dir = local::mirror_dir(vault, &store_id);
    progress("scan", 0, 0);
    let base = local::read_base_at(&state_dir)?;
    // The base doubles as the scan cache: unchanged files keep their mtime/hash.
    let files = visible_files(
        scan_local(vault, base.clone(), cfg.scope).await?.0,
        &cfg.scope,
    );
    validate_tree(&files)?;
    check_publishable(&files, &base.files)?;
    // Names this file system cannot hold were published from a copy of the
    // vault elsewhere (say, before it moved from Linux to Windows) and are
    // never scanned here. Carry them like a force push does, so the mirror
    // does not publish them as deleted.
    //
    // Below they travel whenever the mirror has a HEAD, without checking that
    // the HEAD is this vault's own last publication. That is safe only
    // because the sync directory has no GC: the blobs they name are never
    // deleted, so nothing dangling is published, and at worst one update
    // made elsewhere is lost. Adding GC requires tightening the check to
    // `head.version == base.version` with a matching `manifest_key`.
    let carried: BTreeMap<String, FileEntry> = base
        .files
        .iter()
        .filter(|(path, _)| !names.storable(path) && !files.contains_key(*path))
        .map(|(path, entry)| (path.clone(), entry.clone()))
        .collect();
    let mut outcome = SyncOutcome::default();
    // Idle pass: the last published manifest still matches the local tree, so
    // nothing is uploaded and no request is made.
    if base.version > 0 && same_storable_content(&files, &base.files, names) {
        outcome.version = base.version;
        return Ok(outcome);
    }
    ensure_mirror_identity(vault, client).await?;

    for _ in 0..MAX_CAS_RETRIES {
        progress("pull", 0, 0);
        let head = client.get(HEAD_KEY).await?;
        let (head_ptr, head_etag) = match &head {
            Some((bytes, etag)) => (
                Some(serde_json::from_slice::<HeadPointer>(bytes)?),
                Some(etag.clone()),
            ),
            None => (None, None),
        };
        // A mirror has no degraded protocol, so a HEAD without a strong
        // ETag can never be replaced. Stop here instead of uploading blobs
        // and a manifest that no HEAD would reference.
        if let Some(tag) = &head_etag {
            PutCondition::IfMatch(tag.clone()).header()?;
        }
        // Carried entries reference blobs of the last publication, so they
        // only travel while the mirror still has it.
        let files = if head_ptr.is_some() && !carried.is_empty() {
            let mut published = files.clone();
            published.extend(carried.clone());
            published
        } else {
            files.clone()
        };
        // What the mirror can already have. Without a HEAD (fresh, wiped, or
        // hand-edited mirror) nothing can be assumed and everything is re-sent.
        let known: HashSet<&str> = if head_ptr.is_some() {
            base.files
                .values()
                .map(|entry| entry.hash.as_str())
                .collect()
        } else {
            HashSet::new()
        };
        let mut uploaded = 0;
        let total = files.len();
        for (i, (rel, entry)) in files.iter().enumerate() {
            if known.contains(entry.hash.as_str()) {
                continue;
            }
            progress("upload", i + 1, total);
            match client
                .put(
                    &blob_key(&entry.hash),
                    read_blob(vault, rel, entry)?,
                    PutCondition::IfNoneMatch,
                )
                .await?
            {
                PutOutcome::Ok => uploaded += 1,
                // Already present (a previous pass uploaded it before publishing).
                PutOutcome::PreconditionFailed => {}
            }
        }
        outcome.uploaded += uploaded;

        progress("finalize", 0, 0);
        let new_version = head_ptr
            .as_ref()
            .map_or(0, |pointer| pointer.version)
            .checked_add(1)
            .ok_or_else(|| AppError::message("sync version exhausted"))?;
        let manifest_key = format!(
            "manifests/{new_version:010}-{}.json.gz",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        // Keep the scope the mirror was first published with; changing the
        // primary's scope must not silently reinterpret an existing mirror.
        let scope = head_ptr.as_ref().map_or(cfg.scope, |_| base.scope);
        let manifest = Manifest {
            version: new_version,
            files: files.clone(),
            scope,
        };
        validate_manifest(&manifest)?;
        if client
            .put(
                &manifest_key,
                gzip(&serde_json::to_vec(&manifest)?)?,
                PutCondition::IfNoneMatch,
            )
            .await?
            != PutOutcome::Ok
        {
            continue;
        }
        let next_head = HeadPointer {
            version: new_version,
            manifest_key,
            updated_at: now(),
        };
        let condition = match head_etag {
            Some(etag) => PutCondition::IfMatch(etag),
            None => PutCondition::IfNoneMatch,
        };
        if client
            .put(HEAD_KEY, serde_json::to_vec(&next_head)?, condition)
            .await?
            == PutOutcome::PreconditionFailed
        {
            continue;
        }
        local::write_base_at(
            &state_dir,
            &Manifest {
                version: next_head.version,
                files: visible_files(files.clone(), &scope),
                scope,
            },
        )?;
        local::write_meta_at(
            &state_dir,
            &SyncMeta {
                needs_merge: false,
                last_sync_at: Some(now()),
                last_version: next_head.version,
                store_id: Some(store_id.clone()),
                manifest_key: Some(next_head.manifest_key.clone()),
                last_error: None,
                skipped_names: Vec::new(),
            },
        )?;
        outcome.removed_remote = base
            .files
            .keys()
            .filter(|path| !files.contains_key(*path))
            .count();
        outcome.version = next_head.version;
        return Ok(outcome);
    }
    Err(AppError::message(
        "mirror contention: too many concurrent updates, try again",
    ))
}

/// Bind a mirror store to this vault. A mirror that already holds another
/// vault's id is refused instead of being overwritten: pointing two vaults at
/// one mirror would make the second pass silently erase the first one.
async fn ensure_mirror_identity<S: RemoteStore>(vault: &Path, client: &S) -> Result<(), AppError> {
    let vault_id = local::ensure_vault_id(vault)?;
    match client.get(VAULT_KEY).await? {
        Some((bytes, _)) => {
            let info: RemoteVaultInfo = serde_json::from_slice(&bytes)
                .map_err(|_| AppError::message("mirror store is not an Agentero sync store"))?;
            if info.format_version > FORMAT_VERSION {
                return Err(AppError::message(
                    "mirror sync store uses a newer format; update the app",
                ));
            }
            if info.vault_id != vault_id {
                return Err(AppError::message(
                    "mirror store belongs to a different vault; pick an empty prefix",
                ));
            }
        }
        None => {
            client
                .put(
                    VAULT_KEY,
                    serde_json::to_vec(&RemoteVaultInfo {
                        vault_id,
                        format_version: FORMAT_VERSION,
                        encryption: "none".into(),
                    })?,
                    PutCondition::IfNoneMatch,
                )
                .await?;
        }
    }
    Ok(())
}

/// Per-mirror pass state. Progress phases stay vault-level (both passes share
/// them), so the host gets one event per mirror instead of a phase stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorPhase {
    Started,
    Published,
    Failed,
}

/// Called once per mirror pass: `(index, mirror, phase, error)`. The error
/// carries its domain code so the host can localize it.
pub type MirrorWatch<'a> =
    &'a (dyn Fn(usize, &SyncBackendConfig, MirrorPhase, Option<&AppError>) + Send + Sync);

/// One pass under the vault lock: the authoritative primary, then every
/// configured mirror in order.
///
/// A mirror failure never fails the pass — the primary already succeeded and
/// the mirror records its own `lastError` for the next attempt. A primary
/// failure stops before the mirrors, because publishing a half-applied local
/// tree would only spread it.
pub async fn sync_all_locked(
    lock: &super::lock::SyncLock,
    cfg: &config::VaultSyncConfig,
    progress: Progress<'_>,
    watch: Option<MirrorWatch<'_>>,
) -> Result<SyncOutcome, AppError> {
    let outcome = sync_vault_locked(lock, &cfg.primary, progress).await?;
    let vault = lock.vault();
    for (index, mirror) in cfg.mirrors.iter().enumerate() {
        // Scope is a whole-vault policy: a mirror always publishes exactly what
        // the primary does, so a stale mirror binding cannot shrink the copy.
        let mut mirror_cfg = mirror.clone();
        mirror_cfg.scope = cfg.primary.scope;
        if let Some(watch) = watch {
            watch(index, &mirror_cfg, MirrorPhase::Started, None);
        }
        if let Err(error) = publish_mirror(vault, &mirror_cfg, progress).await {
            let state_dir = local::mirror_dir(vault, &config::backend_identity(&mirror_cfg));
            let message = error.to_string();
            local::record_error_at(&state_dir, &message);
            log::warn!(
                target: "agentero::sync",
                "mirror pass failed backend={:?}: {error}",
                mirror.backend
            );
            if let Some(watch) = watch {
                watch(index, &mirror_cfg, MirrorPhase::Failed, Some(&error));
            }
        } else if let Some(watch) = watch {
            watch(index, &mirror_cfg, MirrorPhase::Published, None);
        }
    }
    Ok(outcome)
}

/// Last pass result for one mirror (settings pane / CLI status).
#[derive(Debug, Default, Clone)]
pub struct MirrorState {
    pub last_sync_at: Option<String>,
    pub last_version: u64,
    pub last_error: Option<String>,
}

pub fn mirror_state(vault: &Path, cfg: &SyncBackendConfig) -> MirrorState {
    let dir = local::mirror_dir(vault, &config::backend_identity(cfg));
    let meta = local::read_meta_at(&dir).unwrap_or_default();
    MirrorState {
        last_sync_at: meta.last_sync_at,
        last_version: meta.last_version,
        last_error: meta.last_error,
    }
}

fn gzip(raw: &[u8]) -> Result<Vec<u8>, AppError> {
    let mut enc = GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(raw)?;
    Ok(enc.finish()?)
}

/// Decompress with an output cap; reading `limit + 1` bytes detects overflow
/// without allocating it.
fn gunzip_limited(bytes: &[u8], limit: u64) -> Result<Vec<u8>, AppError> {
    let mut out = Vec::new();
    let n = GzDecoder::new(bytes)
        .take(limit.saturating_add(1))
        .read_to_end(&mut out)?;
    if n as u64 > limit {
        return Err(AppError::message(format!(
            "decompressed data exceeds the {limit} byte limit"
        )));
    }
    Ok(out)
}

fn now() -> String {
    crate::time::now_rfc3339_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn entry(hash: &str, mtime: i64) -> FileEntry {
        FileEntry {
            hash: hash.into(),
            size: 1,
            mtime_ms: mtime,
        }
    }

    fn map(pairs: &[(&str, FileEntry)]) -> BTreeMap<String, FileEntry> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    /// In-memory `RemoteStore` that counts requests, so a test can assert what
    /// a pass costs and not only what it produces.
    struct MemStore {
        objects: Mutex<BTreeMap<String, (Vec<u8>, String)>>,
        revisions: AtomicUsize,
        gets: AtomicUsize,
        puts: AtomicUsize,
        /// PUTs allowed before the store starts refusing — models a rate limit
        /// landing partway through a pass.
        put_budget: AtomicUsize,
    }

    impl Default for MemStore {
        fn default() -> Self {
            Self {
                objects: Mutex::new(BTreeMap::new()),
                revisions: AtomicUsize::new(0),
                gets: AtomicUsize::new(0),
                puts: AtomicUsize::new(0),
                put_budget: AtomicUsize::new(usize::MAX),
            }
        }
    }

    impl MemStore {
        fn counts(&self) -> (usize, usize) {
            (
                self.gets.load(Ordering::Relaxed),
                self.puts.load(Ordering::Relaxed),
            )
        }

        /// Store `body` unconditionally, as another device's upload would.
        fn insert(&self, key: &str, body: Vec<u8>) {
            let etag = format!("\"r{}\"", self.revisions.fetch_add(1, Ordering::Relaxed));
            self.objects
                .lock()
                .unwrap()
                .insert(key.to_string(), (body, etag));
        }

        /// The manifest HEAD currently points at.
        fn head_manifest(&self) -> Manifest {
            let objects = self.objects.lock().unwrap();
            let head: HeadPointer = serde_json::from_slice(&objects[HEAD_KEY].0).unwrap();
            let bytes = gunzip_limited(&objects[&head.manifest_key].0, MAX_MANIFEST_BYTES).unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }
    }

    impl RemoteStore for MemStore {
        async fn ensure_root(&self) -> Result<(), AppError> {
            Ok(())
        }

        async fn get(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, AppError> {
            self.gets.fetch_add(1, Ordering::Relaxed);
            Ok(self.objects.lock().unwrap().get(key).cloned())
        }

        async fn put(
            &self,
            key: &str,
            body: Vec<u8>,
            condition: PutCondition,
        ) -> Result<PutOutcome, AppError> {
            let attempt = self.puts.fetch_add(1, Ordering::Relaxed) + 1;
            if attempt > self.put_budget.load(Ordering::Relaxed) {
                return Err(AppError::message("PUT {key}: 429 Too Many Requests"));
            }
            let mut objects = self.objects.lock().unwrap();
            let current = objects.get(key).map(|(_, etag)| etag.clone());
            match (&current, condition) {
                (Some(_), PutCondition::IfNoneMatch) => return Ok(PutOutcome::PreconditionFailed),
                (None, PutCondition::IfMatch(_)) => return Ok(PutOutcome::PreconditionFailed),
                (Some(etag), PutCondition::IfMatch(want)) if *etag != want => {
                    return Ok(PutOutcome::PreconditionFailed)
                }
                _ => {}
            }
            let etag = format!("\"r{}\"", self.revisions.fetch_add(1, Ordering::Relaxed));
            objects.insert(key.to_string(), (body, etag));
            Ok(PutOutcome::Ok)
        }

        async fn probe_conditional_writes(&self) -> Result<bool, AppError> {
            Ok(true)
        }
    }

    fn temp_vault(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("agentero-sync-{tag}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn noop_progress() -> &'static (dyn Fn(&str, usize, usize) + Send + Sync) {
        &|_, _, _| {}
    }

    /// The point of the up-to-date check: an idle vault costs one request per
    /// pass instead of a full pull/merge/publish round trip.
    #[tokio::test]
    async fn idle_pass_costs_one_request() {
        let store = MemStore::default();
        let cfg = SyncBackendConfig::default();
        let vault = temp_vault("idle");
        fs::create_dir_all(vault.join("papers/x")).unwrap();
        fs::write(vault.join("papers/x/NOTES.md"), "# x\n").unwrap();

        let first = run_sync(&vault, &cfg, &store, noop_progress())
            .await
            .unwrap();
        assert_eq!((first.version, first.uploaded), (1, 1));

        let before = store.counts();
        let second = run_sync(&vault, &cfg, &store, noop_progress())
            .await
            .unwrap();
        assert_eq!(second.version, 1);
        let (gets, puts) = store.counts();
        assert_eq!((gets - before.0, puts - before.1), (1, 0));

        let _ = fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn projection_failure_stops_sync_before_remote_io() {
        use crate::features::paper::catalog::papers::{self, PaperRecord};
        let vault = tempfile::tempdir().unwrap();
        fs::create_dir_all(vault.path().join("papers/x/metadata.json")).unwrap();
        papers::upsert_paper(
            vault.path(),
            &PaperRecord::local_pdf("x".into(), "X".into()).at_path("papers/x"),
        )
        .unwrap();
        let store = MemStore::default();
        assert!(run_sync(
            vault.path(),
            &SyncBackendConfig::default(),
            &store,
            noop_progress()
        )
        .await
        .is_err());
        assert_eq!(store.counts(), (0, 0));
    }

    /// Two idle devices must not advance HEAD. A download rewrites the file
    /// with a fresh local mtime, and republishing that difference used to make
    /// each device outbid the other forever.
    #[tokio::test]
    async fn idle_devices_do_not_ping_pong_head() {
        let store = MemStore::default();
        let cfg = SyncBackendConfig::default();
        let (a, b) = (temp_vault("ping-a"), temp_vault("ping-b"));
        fs::create_dir_all(a.join("papers/x")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("papers/x/NOTES.md"), "# x\n").unwrap();

        let published = run_sync(&a, &cfg, &store, noop_progress()).await.unwrap();
        assert_eq!(published.version, 1);
        // B joins by download only: it adopts the remote manifest instead of
        // publishing a content-identical one.
        let joined = run_sync(&b, &cfg, &store, noop_progress()).await.unwrap();
        assert_eq!((joined.version, joined.downloaded), (1, 1));

        for round in 0..2 {
            let before = store.counts();
            let again_a = run_sync(&a, &cfg, &store, noop_progress()).await.unwrap();
            let again_b = run_sync(&b, &cfg, &store, noop_progress()).await.unwrap();
            assert_eq!((again_a.version, again_b.version), (1, 1), "round {round}");
            let (gets, puts) = store.counts();
            assert_eq!(puts - before.1, 0, "round {round} republished");
            assert_eq!(gets - before.0, 2, "round {round}: one HEAD read each");
        }

        // A real edit still publishes, and B still picks it up.
        fs::write(a.join("papers/x/NOTES.md"), "# x\nedited\n").unwrap();
        let edited = run_sync(&a, &cfg, &store, noop_progress()).await.unwrap();
        assert_eq!((edited.version, edited.uploaded), (2, 1));
        let pulled = run_sync(&b, &cfg, &store, noop_progress()).await.unwrap();
        assert_eq!((pulled.version, pulled.downloaded), (2, 1));
        assert!(fs::read_to_string(b.join("papers/x/NOTES.md"))
            .unwrap()
            .contains("edited"));

        for dir in [a, b] {
            let _ = fs::remove_dir_all(dir);
        }
    }

    /// An interrupted upload must not be re-sent. The remote manifest still
    /// describes the pre-pass state, so without the pushed log the next pass
    /// recomputes the same upload list and re-sends the request bodies.
    #[tokio::test]
    async fn interrupted_upload_resumes_without_resending() {
        let store = MemStore::default();
        let cfg = SyncBackendConfig::default();
        let vault = temp_vault("resume");
        fs::create_dir_all(vault.join("notes")).unwrap();
        for name in ["a", "b", "c", "d"] {
            fs::write(
                vault.join("notes").join(format!("{name}.md")),
                format!("# {name}\n"),
            )
            .unwrap();
        }

        // The budget covers vault.json plus the first two blobs; the third is
        // refused, so HEAD never advances and nothing is published.
        store.put_budget.store(3, Ordering::Relaxed);
        assert!(run_sync(&vault, &cfg, &store, noop_progress())
            .await
            .is_err());

        store.put_budget.store(usize::MAX, Ordering::Relaxed);
        let before = store.counts();
        let resumed = run_sync(&vault, &cfg, &store, noop_progress())
            .await
            .unwrap();
        let (gets, puts) = store.counts();
        assert_eq!((resumed.version, resumed.uploaded), (1, 2));
        assert_eq!(puts - before.1, 4, "2 remaining blobs + manifest + HEAD");
        assert_eq!(gets - before.0, 2, "vault.json + HEAD");

        // The published manifest covers every blob, so the log is spent and
        // the next pass short-circuits.
        let before = store.counts();
        run_sync(&vault, &cfg, &store, noop_progress())
            .await
            .unwrap();
        let (gets, puts) = store.counts();
        assert_eq!((gets - before.0, puts - before.1), (1, 0));

        let _ = fs::remove_dir_all(&vault);
    }

    #[test]
    fn merge_one_sided_changes() {
        let base = map(&[("a.md", entry("h1", 1)), ("b.pdf", entry("h2", 1))]);
        let local = map(&[("a.md", entry("h1-local", 2)), ("b.pdf", entry("h2", 1))]);
        let remote = map(&[("a.md", entry("h1", 1))]); // remote deleted b.pdf

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &snapshot::SyncScope::all(),
        );
        assert_eq!(plan.merged["a.md"].hash, "h1-local");
        assert!(!plan.merged.contains_key("b.pdf"));
        assert_eq!(plan.delete_local, vec!["b.pdf"]);
        assert!(plan.downloads.is_empty());
    }

    #[test]
    fn merge_divergent_md_keeps_both_versions() {
        let base = map(&[("n.md", entry("h0", 1))]);
        let local = map(&[("n.md", entry("hl", 10))]);
        let remote = map(&[("n.md", entry("hr", 20))]);

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &snapshot::SyncScope::all(),
        );
        // Remote newer: it takes the path, local survives as conflict copy.
        assert_eq!(plan.merged["n.md"].hash, "hr");
        assert_eq!(plan.preserve_local.len(), 1);
        let copy = &plan.preserve_local[0].1;
        assert!(copy.contains("(conflict"));
        assert_eq!(plan.merged[copy].hash, "hl");
    }

    #[test]
    fn merge_divergent_research_tables_preserves_both_readable_files() {
        for (local_time, remote_time) in [(10, 20), (20, 10)] {
            let path = "data/results.table.json";
            let plan = merge(
                &map(&[(path, entry("base", 1))]),
                &map(&[(path, entry("local", local_time))]),
                &map(&[(path, entry("remote", remote_time))]),
                &snapshot::SyncScope::all(),
                &snapshot::SyncScope::all(),
            );
            assert_eq!(plan.merged.len(), 2);
            let copy = plan.merged.keys().find(|key| key.as_str() != path).unwrap();
            assert!(copy.ends_with(".table.json"));
            assert!(copy.contains(" (conflict "));
            assert_ne!(plan.merged[path].hash, plan.merged[copy].hash);
        }
    }

    #[test]
    fn merge_divergent_binary_is_lww() {
        let base = map(&[("m.json", entry("h0", 1))]);
        let local = map(&[("m.json", entry("hl", 30))]);
        let remote = map(&[("m.json", entry("hr", 20))]);

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &snapshot::SyncScope::all(),
        );
        assert_eq!(plan.merged["m.json"].hash, "hl");
        assert!(plan.downloads.is_empty());
        assert!(plan.preserve_local.is_empty());
    }

    #[test]
    fn merge_delete_vs_modify_keeps_modification() {
        let base = map(&[("k.md", entry("h0", 1))]);
        let local = map(&[]); // deleted locally
        let remote = map(&[("k.md", entry("hr", 5))]); // modified remotely

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &snapshot::SyncScope::all(),
        );
        assert_eq!(plan.merged["k.md"].hash, "hr");
        assert_eq!(plan.downloads.len(), 1);
    }

    fn no_pdf_scope() -> snapshot::SyncScope {
        snapshot::SyncScope {
            pdf: false,
            source: true,
            attachments: true,
        }
    }

    #[test]
    fn merge_remote_filtered_path_is_not_a_delete() {
        // The remote publisher syncs without PDFs: its manifest lacks the
        // entry, but that absence must not delete the local file.
        let base = map(&[("papers/x/x.pdf", entry("h0", 1))]);
        let local = map(&[("papers/x/x.pdf", entry("h0", 1))]);
        let remote = map(&[]);

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &no_pdf_scope(),
        );
        assert_eq!(plan.merged["papers/x/x.pdf"].hash, "h0");
        assert!(plan.delete_local.is_empty());
        assert!(plan.downloads.is_empty());
    }

    #[test]
    fn merge_locally_filtered_path_is_inert() {
        // This device skips PDFs: the remote entry must not be downloaded,
        // and the base entry survives in the merged manifest.
        let base = map(&[("papers/x/x.pdf", entry("h0", 1))]);
        let local = map(&[]); // filtered out of the scan
        let remote = map(&[("papers/x/x.pdf", entry("h0", 1))]);

        let plan = merge(
            &base,
            &local,
            &remote,
            &no_pdf_scope(),
            &snapshot::SyncScope::all(),
        );
        assert_eq!(plan.merged["papers/x/x.pdf"].hash, "h0");
        assert!(plan.downloads.is_empty());
        assert!(plan.delete_local.is_empty());
    }

    #[test]
    fn merge_local_delete_wins_over_blind_remote() {
        // This device sees PDFs and deleted one; the remote publisher was
        // blind to the category, so the delete propagates (entry dropped).
        let base = map(&[("papers/x/x.pdf", entry("h0", 1))]);
        let local = map(&[]); // genuinely deleted
        let remote = map(&[]); // blind publisher

        let plan = merge(
            &base,
            &local,
            &remote,
            &snapshot::SyncScope::all(),
            &no_pdf_scope(),
        );
        assert!(!plan.merged.contains_key("papers/x/x.pdf"));
        assert!(plan.downloads.is_empty());
        assert!(plan.delete_local.is_empty());
    }

    /// Review 62: segments Windows would rewrite into `..`, `.agentero` or
    /// `.git` reject the whole remote record everywhere; names only Windows
    /// cannot hold are valid entries that a Windows device skips one by one.
    #[test]
    fn remote_segments_windows_would_rewrite_are_refused() {
        for path in [
            ".. ",
            "...",
            "a/.. /b",
            "a/. /b",
            ".agentero.",
            "notes/.agentero /x.md",
            ".git ",
            "notes/.GIT./config",
            "//srv/x",
            "/abs.md",
            "a\\b",
            "a/b\u{0}c.md",
            "a/tab\tname.md",
            "a/bell\u{7}.md",
        ] {
            assert!(
                validate_remote_path(path).is_err(),
                "{path:?} must be rejected"
            );
        }
        // Encoded or full-width dots are plain names, never `..`.
        for path in [
            "%2e%2e",
            "notes/%2e%2e/x.md",
            "\u{ff0e}\u{ff0e}",
            "a/\u{ff0e}\u{ff0e}/b.md",
        ] {
            assert!(validate_remote_path(path).is_ok(), "{path:?}");
            assert!(
                storable_on(path, true) && storable_on(path, false),
                "{path:?}"
            );
        }
        // Valid remote entries everywhere; only a Windows device skips them.
        for path in [
            "CON",
            "notes/CON.md",
            "nul.txt",
            "LPT1/x.md",
            "C:x",
            "notes/a:b.md",
            "notes/foo.",
            "notes/a ",
            "dir./b.md",
        ] {
            assert!(validate_remote_path(path).is_ok(), "{path:?}");
            assert!(!storable_on(path, true), "{path:?}");
            assert!(storable_on(path, false), "{path:?}");
        }
        assert!(snapshot::is_ignored_name(".git."));
        assert!(snapshot::is_ignored_name(".Agentero "));
        assert!(!snapshot::is_ignored_name(".gitignore"));
        // Names that only trimming makes ignored are reported, not dropped.
        for name in ["node_modules.", "x.tmp.", ".git ", "notes.tmp "] {
            assert!(snapshot::ignored_after_trim(name), "{name:?}");
        }
        for name in [".git", "node_modules", "notes.md", "a.", "b "] {
            assert!(!snapshot::ignored_after_trim(name), "{name:?}");
        }
    }

    /// A remote name this device cannot store is carried through untouched:
    /// never downloaded, never treated as a local delete. Elsewhere it is an
    /// ordinary file.
    #[test]
    fn merge_skips_only_names_this_device_cannot_store() {
        let h = "a".repeat(64);
        let all = snapshot::SyncScope::all();
        let remote = map(&[
            ("notes/CON.md", entry(&h, 1)),
            ("notes/ok.md", entry(&h, 1)),
        ]);
        for names in [NameRules::WINDOWS, NameRules::POSIX] {
            let windows = names.windows;
            // New on the remote.
            let plan = merge_with(&map(&[]), &map(&[]), &remote, &all, &all, names);
            assert_eq!(plan.merged.len(), 2);
            let downloads: Vec<&str> = plan.downloads.iter().map(|(p, _)| p.as_str()).collect();
            if windows {
                assert_eq!(downloads, ["notes/ok.md"]);
                assert_eq!(plan.unstorable, ["notes/CON.md"]);
            } else {
                assert_eq!(downloads, ["notes/CON.md", "notes/ok.md"]);
                assert!(plan.unstorable.is_empty());
            }
            // Already synced: absent locally on Windows by necessity, not deleted.
            let base = remote.clone();
            let local = map(&[("notes/ok.md", entry(&h, 1))]);
            let plan = merge_with(&base, &local, &remote, &all, &all, names);
            assert!(plan.delete_local.is_empty());
            assert_eq!(plan.merged.contains_key("notes/CON.md"), windows);
            // Force pull leaves it alone too.
            let plan = plan_remote_mirror(&local, &remote, &all, names);
            assert!(plan.downloads.iter().all(|(p, _)| names.storable(p)));
            assert_eq!(plan.unstorable.len(), usize::from(windows));
        }
    }

    /// Write `files` into a fresh vault directory.
    fn vault_with(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let vault = temp_vault(tag);
        for (path, body) in files {
            let target = vault.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, body).unwrap();
        }
        vault
    }

    /// R62-1 / T106: a skipped remote entry keeps the idle pass at one
    /// request. Every pass lists it, and only acknowledging the notice (what
    /// the settings pane does once it shows it) quiets later passes, so a
    /// background pass nobody sees cannot swallow it.
    #[tokio::test]
    async fn skipped_entry_keeps_the_idle_pass_cheap_until_its_notice_is_shown() {
        let store = MemStore::default();
        seed_remote(
            &store,
            &[("notes/CON.md", "con\n"), ("notes/ok.md", "ok\n")],
        );
        let cfg = SyncBackendConfig::default();
        let vault = temp_vault("skip-idle");
        let windows = NameRules::WINDOWS;
        // A background pass lists the skip and records nothing.
        let first = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        assert_eq!(first.downloaded, 1);
        assert_eq!(first.unstorable, ["notes/CON.md"]);
        assert!(first.skipped_changed);
        assert!(local::read_meta(&vault).unwrap().skipped_names.is_empty());

        // The next pass is idle (one request) and still reports it as new.
        let before = store.counts();
        let second = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        let (gets, puts) = store.counts();
        assert_eq!((gets - before.0, puts - before.1), (1, 0));
        assert_eq!(second.unstorable, ["notes/CON.md"]);
        assert!(second.skipped_changed);

        // Once shown, the same list stays quiet, idle or not.
        {
            let lock = crate::features::sync::lock::SyncLock::acquire(&vault).unwrap();
            acknowledge_skipped(&lock, second.unstorable.clone()).unwrap();
        }
        let third = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        assert_eq!(third.unstorable, ["notes/CON.md"]);
        assert!(!third.skipped_changed);
        fs::write(vault.join("notes/ok.md"), "edited\n").unwrap();
        let fourth = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        assert_eq!(fourth.version, 2);
        assert_eq!(fourth.unstorable, ["notes/CON.md"]);
        assert!(!fourth.skipped_changed);
        // What it publishes still carries the skipped entry.
        assert!(store.head_manifest().files.contains_key("notes/CON.md"));
        let _ = fs::remove_dir_all(&vault);
    }

    /// Write a file under a name this platform's ordinary APIs would rewrite:
    /// Windows strips a trailing dot or space unless the path is verbatim.
    fn write_raw(vault: &std::path::Path, rel: &str, body: &str) {
        let target = vault.join(rel);
        #[cfg(windows)]
        let target = PathBuf::from(format!(
            r"\\?\{}",
            target.display().to_string().replace('/', "\\")
        ));
        fs::write(target, body).unwrap();
    }

    /// T107: a file renamed to `x.tmp.` leaves the scan unchanged, so the idle
    /// pass has to report it, still at one request and no upload.
    #[tokio::test]
    async fn idle_pass_reports_a_new_trailing_dot_name() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        let cfg = SyncBackendConfig::default();
        let vault = temp_vault("idle-trailing-dot");
        let names = NameRules::POSIX;
        let first = run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert!(!first.skipped_changed);
        write_raw(&vault, "notes/x.tmp.", "scratch\n");

        let before = store.counts();
        let idle = run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        let (gets, puts) = store.counts();
        assert_eq!((gets - before.0, puts - before.1), (1, 0));
        assert_eq!(idle.ignored_names, ["notes/x.tmp."]);
        assert!(idle.skipped_changed);
        let _ = fs::remove_dir_all(&vault);
    }

    /// R62-2: a force push under Windows rules keeps the remote entries it
    /// cannot store, and its preview does not count them as removals.
    #[tokio::test]
    async fn force_push_carries_names_this_device_cannot_store() {
        for names in [NameRules::WINDOWS, NameRules::POSIX] {
            let store = MemStore::default();
            seed_remote(
                &store,
                &[
                    ("notes/CON.md", "con\n"),
                    ("notes/ok.md", "ok\n"),
                    ("notes/gone.md", "gone\n"),
                ],
            );
            let cfg = SyncBackendConfig::default();
            let vault = vault_with("force-push-skip", &[("notes/ok.md", "ok\n")]);
            let preview = overwrite_preview_with(
                &vault,
                &cfg,
                &store,
                OverwriteDirection::LocalToRemote,
                names,
            )
            .await
            .unwrap();
            let removed = if names.windows { 1 } else { 2 };
            assert_eq!(preview.will_remove_remote, removed, "{names:?}");
            let outcome = force_push(&vault, &cfg, &store, names, noop_progress())
                .await
                .unwrap();
            let published = store.head_manifest().files;
            assert_eq!(published.contains_key("notes/CON.md"), names.windows);
            assert!(!published.contains_key("notes/gone.md"));
            assert_eq!(outcome.removed_remote, removed, "{names:?}");
            assert_eq!(outcome.unstorable.len(), usize::from(names.windows));
            let _ = fs::remove_dir_all(&vault);
        }
    }

    /// SR-S2: a remote name with a newline and an ESC is refused without
    /// putting the name (or any control character) in the error text, which
    /// `last_error` keeps and the settings pane shows.
    #[tokio::test]
    async fn an_unsafe_remote_name_stays_out_of_the_error_text() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        let mut manifest = store.head_manifest();
        let entry = manifest.files["notes/ok.md"].clone();
        let hostile = "notes/evil\nline\u{1b}[31m.md";
        manifest.files.insert(hostile.into(), entry.clone());
        // The clash only the unsafe entry causes is reported as unsafe too.
        manifest.files.insert("notes/ok.md/evil\u{7}".into(), entry);
        store.insert(
            "manifests/0000000001-deadbeef.json.gz",
            gzip(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
        );
        let cfg = SyncBackendConfig::default();
        let vault = vault_with("unsafe-text", &[("notes/ok.md", "ok\n")]);
        let refused = run_sync_with(&vault, &cfg, &store, NameRules::POSIX, noop_progress())
            .await
            .expect_err("an unsafe remote name stops the pass");
        assert_eq!(refused.code(), "sync_remote_unsafe_path");
        let text = refused.to_string();
        assert!(
            text.contains("remote has 2 unsafe file name(s)"),
            "{text:?}"
        );
        assert!(!text.contains("evil"), "{text:?}");
        assert!(!text.chars().any(char::is_control), "{text:?}");
        // What the failed pass stores for `sync status` and the pane.
        local::record_error(&vault, &text);
        let stored = local::read_meta(&vault).unwrap().last_error.unwrap();
        assert!(!stored.contains("evil"), "{stored:?}");
        assert!(!stored.chars().any(char::is_control), "{stored:?}");
        // A journal retire of such a name is refused the same way.
        let retired = validate_remote_path(hostile).expect_err("unsafe");
        assert_eq!(retired.code(), "sync_remote_unsafe_path");
        assert!(!retired.to_string().chars().any(char::is_control));
        let _ = fs::remove_dir_all(&vault);
    }

    /// SR-S2: a missing manifest's key is remote input too.
    #[tokio::test]
    async fn a_missing_manifest_key_stays_out_of_the_error_text() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        let ptr = HeadPointer {
            version: 1,
            manifest_key: "manifests/evil\u{1b}[2J\n.json.gz".into(),
            updated_at: "2026-11-28T00:00:00Z".into(),
        };
        let error = fetch_manifest(&store, &ptr).await.expect_err("missing");
        let text = error.to_string();
        assert_eq!(text, "the remote manifest HEAD names is missing");
        assert!(!text.chars().any(char::is_control));
    }

    /// T108: a remote manifest naming `x.tmp.` stops every pass, so a
    /// local-to-remote overwrite republishes over it instead of reading it.
    #[tokio::test]
    async fn force_push_republishes_over_a_remote_unsafe_name() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        // Some other build published a name no device may hold.
        let mut manifest = store.head_manifest();
        let entry = manifest.files["notes/ok.md"].clone();
        manifest.files.insert("notes/x.tmp.".into(), entry);
        store.insert(
            "manifests/0000000001-deadbeef.json.gz",
            gzip(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
        );
        let cfg = SyncBackendConfig::default();
        let vault = vault_with(
            "unsafe-remote",
            &[("notes/ok.md", "ok\n"), ("notes/new.md", "new\n")],
        );
        let names = NameRules::POSIX;
        let refused = run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .expect_err("an unsafe remote name stops the pass");
        assert_eq!(refused.code(), "sync_remote_unsafe_path");
        let preview = overwrite_preview_with(
            &vault,
            &cfg,
            &store,
            OverwriteDirection::LocalToRemote,
            names,
        )
        .await
        .unwrap();
        assert_eq!(preview.remote_version, 1);
        // The other direction would install it, so it still refuses.
        let pull = overwrite_preview_with(
            &vault,
            &cfg,
            &store,
            OverwriteDirection::RemoteToLocal,
            names,
        )
        .await
        .expect_err("remote-to-local still refuses the manifest");
        assert_eq!(pull.code(), "sync_remote_unsafe_path");

        let outcome = force_push(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(outcome.version, 2);
        let published = store.head_manifest().files;
        assert!(!published.contains_key("notes/x.tmp."));
        assert!(published.contains_key("notes/new.md"));
        // Ordinary passes work again.
        run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        let _ = fs::remove_dir_all(&vault);
    }

    /// S-1: a force push over a manifest with an unsafe name drops only that
    /// entry. The rest still drives the preview, the reported removals, the
    /// carried names this device cannot store, and upload dedupe.
    #[tokio::test]
    async fn force_push_over_an_unsafe_manifest_still_counts_the_rest() {
        for names in [NameRules::WINDOWS, NameRules::POSIX] {
            let store = MemStore::default();
            seed_remote(
                &store,
                &[
                    ("notes/CON.md", "con\n"),
                    ("notes/ok.md", "ok\n"),
                    ("notes/gone.md", "gone\n"),
                ],
            );
            let mut manifest = store.head_manifest();
            let entry = manifest.files["notes/ok.md"].clone();
            manifest.files.insert("notes/x.tmp.".into(), entry);
            store.insert(
                "manifests/0000000001-deadbeef.json.gz",
                gzip(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
            );
            let cfg = SyncBackendConfig::default();
            let vault = vault_with(
                "unsafe-remote-rest",
                &[("notes/ok.md", "ok\n"), ("notes/new.md", "new\n")],
            );
            // Windows keeps CON.md (it cannot store it, so it carries it);
            // POSIX publishes only what it holds, so CON.md goes too.
            let removed = if names.windows { 1 } else { 2 };
            let preview = overwrite_preview_with(
                &vault,
                &cfg,
                &store,
                OverwriteDirection::LocalToRemote,
                names,
            )
            .await
            .unwrap();
            assert_eq!(preview.will_remove_remote, removed, "{names:?}");
            assert_eq!(preview.will_upload, 1, "{names:?}");

            let outcome = force_push(&vault, &cfg, &store, names, noop_progress())
                .await
                .unwrap();
            assert_eq!(outcome.version, 2);
            assert_eq!(
                outcome.removed_remote, preview.will_remove_remote,
                "{names:?}"
            );
            // ok.md's blob is already remote: only new.md is uploaded.
            assert_eq!(outcome.uploaded, 1, "{names:?}");
            let published = store.head_manifest().files;
            assert_eq!(published.contains_key("notes/CON.md"), names.windows);
            assert!(!published.contains_key("notes/x.tmp."));
            assert!(!published.contains_key("notes/gone.md"));
            assert!(published.contains_key("notes/new.md"));
            let _ = fs::remove_dir_all(&vault);
        }
    }

    /// S-5: while a pass holds the vault the acknowledgement cannot take the
    /// lock; nothing is recorded and the notice still counts as new.
    #[tokio::test]
    async fn acknowledging_while_a_pass_holds_the_vault_changes_nothing() {
        let store = MemStore::default();
        seed_remote(
            &store,
            &[("notes/CON.md", "con\n"), ("notes/ok.md", "ok\n")],
        );
        let cfg = SyncBackendConfig::default();
        let vault = temp_vault("skip-busy");
        let windows = NameRules::WINDOWS;
        let first = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        assert!(first.skipped_changed);
        {
            let _pass = crate::features::sync::lock::SyncLock::acquire(&vault).unwrap();
            // What `sync_acknowledge_skipped` does first.
            let busy = crate::features::sync::lock::SyncLock::acquire(&vault)
                .map(|lock| acknowledge_skipped(&lock, first.unstorable.clone()))
                .expect_err("the vault is held");
            assert_eq!(busy.code(), "sync_busy");
        }
        assert!(local::read_meta(&vault).unwrap().skipped_names.is_empty());
        let next = run_sync_with(&vault, &cfg, &store, windows, noop_progress())
            .await
            .unwrap();
        assert!(next.skipped_changed);
        let _ = fs::remove_dir_all(&vault);
    }

    /// S-2: the ignored-name warning repeats only when the list changes.
    #[test]
    fn the_ignored_name_warning_is_deduplicated_per_list() {
        let vault = std::env::temp_dir().join(format!("warn-dedupe-{}", uuid::Uuid::new_v4()));
        let other = std::env::temp_dir().join(format!("warn-dedupe-{}", uuid::Uuid::new_v4()));
        let list = vec!["notes/x.tmp.".to_owned()];
        assert!(remember_warned_ignored(&vault, &list));
        assert!(!remember_warned_ignored(&vault, &list));
        assert!(remember_warned_ignored(&other, &list));
        let changed = vec!["notes/x.tmp.".to_owned(), "notes/y. ".to_owned()];
        assert!(remember_warned_ignored(&vault, &changed));
        assert!(!remember_warned_ignored(&vault, &changed));
        assert!(remember_warned_ignored(&vault, &list));
    }

    /// Add `extra` entries to the seeded remote manifest the way another build
    /// could publish them: unchecked, sharing `notes/ok.md`'s blob.
    fn add_unchecked_remote_entries(store: &MemStore, extra: &[&str]) {
        let mut manifest = store.head_manifest();
        let entry = manifest.files["notes/ok.md"].clone();
        for path in extra {
            manifest.files.insert((*path).into(), entry.clone());
        }
        store.insert(
            "manifests/0000000001-deadbeef.json.gz",
            gzip(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
        );
    }

    /// S-R1: a file/directory clash that only unsafe entries cause does not
    /// stop the overwrite that removes them.
    #[tokio::test]
    async fn force_push_republishes_over_an_unsafe_file_directory_clash() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        add_unchecked_remote_entries(&store, &["notes/x.tmp.", "notes/x.tmp./b.md"]);
        let cfg = SyncBackendConfig::default();
        let vault = vault_with("unsafe-clash", &[("notes/ok.md", "ok\n")]);
        let names = NameRules::POSIX;
        let preview = overwrite_preview_with(
            &vault,
            &cfg,
            &store,
            OverwriteDirection::LocalToRemote,
            names,
        )
        .await
        .unwrap();
        assert_eq!(preview.dropped_unsafe, 2);
        let outcome = force_push(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(outcome.version, 2);
        assert_eq!(outcome.dropped_unsafe, 2);
        let published = store.head_manifest().files;
        assert_eq!(published.len(), 1);
        assert!(published.contains_key("notes/ok.md"));
        // Ordinary passes work again.
        run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        let _ = fs::remove_dir_all(&vault);
    }

    /// S-R1: an overwrite reads an unsafe manifest once, not again after the
    /// first check fails.
    #[tokio::test]
    async fn an_overwrite_downloads_an_unsafe_manifest_once() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        add_unchecked_remote_entries(&store, &["notes/x.tmp."]);
        let cfg = SyncBackendConfig::default();
        let vault = vault_with("unsafe-once", &[("notes/ok.md", "ok\n")]);
        let before = store.counts();
        overwrite_preview_with(
            &vault,
            &cfg,
            &store,
            OverwriteDirection::LocalToRemote,
            NameRules::POSIX,
        )
        .await
        .unwrap();
        let (gets, _) = store.counts();
        // HEAD, then the manifest it points at.
        assert_eq!(gets - before.0, 2);
        let _ = fs::remove_dir_all(&vault);
    }

    /// S-R2: the preview and the result count the unsafe entries an overwrite
    /// removes, apart from the ordinary removals; a clean manifest and every
    /// other pass report none.
    #[tokio::test]
    async fn an_overwrite_counts_the_unsafe_entries_it_removes() {
        let store = MemStore::default();
        seed_remote(
            &store,
            &[("notes/ok.md", "ok\n"), ("notes/gone.md", "gone\n")],
        );
        add_unchecked_remote_entries(&store, &["notes/x.tmp.", "node_modules./a.md"]);
        let cfg = SyncBackendConfig::default();
        let vault = vault_with("unsafe-count", &[("notes/ok.md", "ok\n")]);
        let names = NameRules::POSIX;
        let preview = || {
            overwrite_preview_with(
                &vault,
                &cfg,
                &store,
                OverwriteDirection::LocalToRemote,
                names,
            )
        };
        let first = preview().await.unwrap();
        assert_eq!(first.dropped_unsafe, 2);
        assert_eq!(first.will_remove_remote, 1);
        let outcome = force_push(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(outcome.dropped_unsafe, first.dropped_unsafe);
        assert_eq!(outcome.removed_remote, first.will_remove_remote);
        // The republished manifest is clean.
        assert_eq!(preview().await.unwrap().dropped_unsafe, 0);
        let pass = run_sync_with(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(pass.dropped_unsafe, 0);
        let _ = fs::remove_dir_all(&vault);
    }

    /// S-R3: one vault reached under two spellings is warned about once.
    #[test]
    fn the_ignored_name_warning_keys_the_vault_by_its_canonical_path() {
        let vault = temp_vault("warn-canonical");
        fs::create_dir_all(vault.join("sub")).unwrap();
        let list = vec!["notes/x.tmp.".to_owned()];
        assert!(remember_warned_ignored(&vault, &list));
        assert!(!remember_warned_ignored(
            &vault.join("sub").join(".."),
            &list
        ));
        assert!(!remember_warned_ignored(&vault.join("."), &list));
        let _ = fs::remove_dir_all(&vault);
    }

    /// T108: only the unsafe-name refusal is waived; a missing manifest still
    /// stops the overwrite before anything is published.
    #[tokio::test]
    async fn force_push_still_stops_on_a_missing_remote_manifest() {
        let store = MemStore::default();
        seed_remote(&store, &[("notes/ok.md", "ok\n")]);
        store
            .objects
            .lock()
            .unwrap()
            .remove("manifests/0000000001-deadbeef.json.gz");
        let cfg = SyncBackendConfig::default();
        let vault = vault_with("missing-remote", &[("notes/ok.md", "ok\n")]);
        let result = force_push(&vault, &cfg, &store, NameRules::POSIX, noop_progress()).await;
        assert!(result.is_err());
        let head: HeadPointer =
            serde_json::from_slice(&store.objects.lock().unwrap()[HEAD_KEY].0).unwrap();
        assert_eq!(head.version, 1);
        let _ = fs::remove_dir_all(&vault);
    }

    /// T110: both overwrite directions list every skipped name, local
    /// trailing-dot files included, and record none of them.
    #[tokio::test]
    async fn overwrites_report_every_skipped_name() {
        let names = NameRules::WINDOWS;
        let cfg = SyncBackendConfig::default();
        let remote = [("notes/CON.md", "con\n"), ("notes/ok.md", "ok\n")];

        let store = MemStore::default();
        seed_remote(&store, &remote);
        let vault = vault_with("overwrite-skips-push", &[("notes/ok.md", "ok\n")]);
        write_raw(&vault, "notes/x.tmp.", "scratch\n");
        let pushed = force_push(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(pushed.unstorable, ["notes/CON.md"]);
        assert_eq!(pushed.ignored_names, ["notes/x.tmp."]);
        assert!(!store.head_manifest().files.contains_key("notes/x.tmp."));
        assert!(local::read_meta(&vault).unwrap().skipped_names.is_empty());
        let _ = fs::remove_dir_all(&vault);

        let store = MemStore::default();
        seed_remote(&store, &remote);
        let vault = vault_with("overwrite-skips-pull", &[("notes/ok.md", "ok\n")]);
        write_raw(&vault, "notes/x.tmp.", "scratch\n");
        let pulled = force_pull(&vault, &cfg, &store, names, noop_progress())
            .await
            .unwrap();
        assert_eq!(pulled.unstorable, ["notes/CON.md"]);
        assert_eq!(pulled.ignored_names, ["notes/x.tmp."]);
        assert!(local::read_meta(&vault).unwrap().skipped_names.is_empty());
        let _ = fs::remove_dir_all(&vault);
    }

    /// R62-5: a mirror published under Windows rules keeps the entries its
    /// last publication held under names Windows cannot store.
    #[tokio::test]
    async fn mirror_carries_names_this_device_cannot_store() {
        for names in [NameRules::WINDOWS, NameRules::POSIX] {
            let store = MemStore::default();
            let cfg = SyncBackendConfig::default();
            let vault = vault_with("mirror-skip", &[("notes/ok.md", "edited\n")]);
            let info = RemoteVaultInfo {
                vault_id: local::ensure_vault_id(&vault).unwrap(),
                format_version: FORMAT_VERSION,
                encryption: "none".into(),
            };
            store.insert(VAULT_KEY, serde_json::to_vec(&info).unwrap());
            let mut files = BTreeMap::new();
            for (path, body) in [("notes/CON.md", "con\n"), ("notes/ok.md", "ok\n")] {
                let hash = snapshot::hash_bytes(body.as_bytes());
                store.insert(&blob_key(&hash), gzip(body.as_bytes()).unwrap());
                let entry = FileEntry {
                    hash,
                    size: body.len() as u64,
                    mtime_ms: 1,
                };
                files.insert(path.to_string(), entry);
            }
            let base = Manifest {
                version: 1,
                files,
                scope: snapshot::SyncScope::all(),
            };
            let manifest_key = "manifests/0000000001-deadbeef.json.gz";
            store.insert(
                manifest_key,
                gzip(&serde_json::to_vec(&base).unwrap()).unwrap(),
            );
            let head = HeadPointer {
                version: 1,
                manifest_key: manifest_key.into(),
                updated_at: now(),
            };
            store.insert(HEAD_KEY, serde_json::to_vec(&head).unwrap());
            let state_dir = local::mirror_dir(&vault, &config::backend_identity(&cfg));
            fs::create_dir_all(&state_dir).unwrap();
            local::write_base_at(&state_dir, &base).unwrap();

            let outcome = run_mirror(&vault, &cfg, &store, names, noop_progress())
                .await
                .unwrap();
            assert_eq!(outcome.version, 2);
            let published = store.head_manifest().files;
            assert_eq!(published.contains_key("notes/CON.md"), names.windows);
            assert_eq!(outcome.removed_remote, usize::from(!names.windows));
            let _ = fs::remove_dir_all(&vault);
        }
    }

    #[test]
    fn validate_manifest_rejects_unsafe_paths_and_hashes() {
        let ok_hash = "a".repeat(64);
        let valid = Manifest {
            version: 1,
            files: map(&[("papers/x/NOTES.md", entry(&ok_hash, 1))]),
            scope: snapshot::SyncScope::all(),
        };
        assert!(validate_manifest(&valid).is_ok());

        for bad in [
            "../evil.md",
            "/abs.md",
            "a\\b.md",
            "a//b.md",
            "a/./b.md",
            "a/../b.md",
            "",
        ] {
            let m = Manifest {
                version: 1,
                files: map(&[(bad, entry(&ok_hash, 1))]),
                scope: snapshot::SyncScope::all(),
            };
            assert!(
                validate_manifest(&m).is_err(),
                "path {bad:?} must be rejected"
            );
        }

        for bad_hash in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"a".repeat(63)] {
            let m = Manifest {
                version: 1,
                files: map(&[("n.md", entry(bad_hash, 1))]),
                scope: snapshot::SyncScope::all(),
            };
            assert!(
                validate_manifest(&m).is_err(),
                "hash {bad_hash:?} must be rejected"
            );
        }
    }

    /// Remote trees are only checked for shape: case-only twins and names a
    /// Windows device cannot create pass, so a case-sensitive device keeps
    /// syncing them. What this device would newly publish is checked instead.
    #[test]
    fn remote_names_pass_and_only_new_unportable_publications_are_refused() {
        let ok_hash = "a".repeat(64);
        let other_hash = "b".repeat(64);
        let tree = |paths: &[&str]| -> BTreeMap<String, FileEntry> {
            paths
                .iter()
                .map(|path| (path.to_string(), entry(&ok_hash, 1)))
                .collect()
        };
        for paths in [
            &["notes/a.md", "notes/A.md"][..],
            &["Notes/a.md", "notes/b.md", "notes/A.md"],
            &["notes/\u{e9}.md", "notes/e\u{301}.md"],
        ] {
            assert!(validate_tree(&tree(paths)).is_ok(), "{paths:?}");
            assert!(
                check_publishable(&tree(paths), &BTreeMap::new()).is_ok(),
                "{paths:?}"
            );
        }
        let unportable = [
            "notes/dir./b.md",
            "notes/b.md ",
            "notes/trailing ./c.md",
            "notes/CON.md",
            "notes/nul",
            "notes/com1.txt",
            "LPT9/x.md",
            "notes/a<b.md",
            "notes/a>b.md",
            "notes/a\"b.md",
            "notes/a|b.md",
            "notes/a?b.md",
            "notes/a*b.md",
            "notes/a:b.md",
        ];
        for path in unportable {
            let files = tree(&[path]);
            assert!(validate_tree(&files).is_ok(), "{path:?}");
            // A valid remote entry on every platform; a Windows device skips
            // just this entry instead of rejecting the manifest.
            let manifest = Manifest {
                version: 1,
                files: files.clone(),
                scope: snapshot::SyncScope::all(),
            };
            assert!(validate_manifest(&manifest).is_ok(), "{path:?}");
            assert!(!storable_on(path, true), "{path:?}");
            assert!(storable_on(path, false), "{path:?}");
            let error = check_publishable(&files, &BTreeMap::new())
                .expect_err(&format!("{path:?} must not be published"));
            assert!(error.to_string().contains("rename"), "{path:?}: {error}");
            assert_eq!(error.code(), "sync_unportable_name", "{path:?}");
            // The pane reads the path back from this prefix.
            assert!(
                error
                    .to_string()
                    .starts_with(&format!("sync path {path} cannot be stored")),
                "{path:?}: {error}"
            );
            // Carried through unchanged from the remote: not a new publication.
            assert!(check_publishable(&files, &files).is_ok(), "{path:?}");
            // An edit is a new publication.
            let edited = map(&[(path, entry(&other_hash, 2))]);
            assert!(check_publishable(&edited, &files).is_err(), "{path:?}");
        }
        // Names that only resemble reserved ones stay publishable.
        for paths in [
            &["notes/a.md", "notes/b.md"][..],
            &[
                "notes/CONSOLE.md",
                "notes/com0.md",
                "notes/COM10.md",
                "notes/lpt.md",
            ],
            &["notes/.hidden.md", "notes/v1.2/readme.md"],
            &["notes/\u{e9}.md", "notes/e.md"],
        ] {
            assert!(
                check_publishable(&tree(paths), &BTreeMap::new()).is_ok(),
                "{paths:?}"
            );
        }
    }

    #[test]
    fn collision_key_follows_the_file_system() {
        use local::NameFolding;
        let none = NameFolding::default();
        let case = NameFolding {
            case: true,
            unicode: false,
        };
        let both = NameFolding {
            case: true,
            unicode: true,
        };
        assert_ne!(
            collision_key("notes/a.md", none),
            collision_key("notes/A.md", none)
        );
        assert_eq!(
            collision_key("notes/a.md", case),
            collision_key("notes/A.md", case)
        );
        assert_ne!(
            collision_key("notes/\u{e9}.md", case),
            collision_key("notes/e\u{301}.md", case)
        );
        assert_eq!(
            collision_key("notes/\u{c9}.md", both),
            collision_key("notes/e\u{301}.md", both)
        );
    }

    /// The default Linux vault: a remote written by a case-sensitive device
    /// with case-only twins syncs both, and the next pass keeps both.
    #[tokio::test]
    async fn case_only_twins_sync_on_a_case_sensitive_vault() {
        let vault = tempfile::tempdir().unwrap();
        let folding = local::name_folding(vault.path()).unwrap();
        if folding.case {
            // Covered by `case_only_twins_are_refused_on_a_case_insensitive_vault`.
            return;
        }
        let store = MemStore::default();
        seed_remote(
            &store,
            &[("notes/a.md", "lower\n"), ("notes/A.md", "UPPER\n")],
        );
        let cfg = SyncBackendConfig::default();
        let progress: Progress<'_> = &|_, _, _| {};
        for _ in 0..2 {
            run_sync(vault.path(), &cfg, &store, progress)
                .await
                .unwrap();
            let remote = store.head_manifest();
            assert!(remote.files.contains_key("notes/a.md"));
            assert!(remote.files.contains_key("notes/A.md"));
        }
        assert_eq!(
            fs::read_to_string(vault.path().join("notes/a.md")).unwrap(),
            "lower\n"
        );
        assert_eq!(
            fs::read_to_string(vault.path().join("notes/A.md")).unwrap(),
            "UPPER\n"
        );
    }

    /// Windows and default macOS: installing both twins would merge them into
    /// one file, so the pass stops before touching anything and the remote
    /// keeps both.
    #[tokio::test]
    async fn case_only_twins_are_refused_on_a_case_insensitive_vault() {
        let vault = tempfile::tempdir().unwrap();
        let folding = local::name_folding(vault.path()).unwrap();
        if !folding.case {
            return;
        }
        let store = MemStore::default();
        seed_remote(
            &store,
            &[("notes/a.md", "lower\n"), ("notes/A.md", "UPPER\n")],
        );
        let cfg = SyncBackendConfig::default();
        let progress: Progress<'_> = &|_, _, _| {};
        let error = run_sync(vault.path(), &cfg, &store, progress)
            .await
            .expect_err("twins must be refused");
        assert!(error.to_string().contains("letter case"), "{error}");
        assert_eq!(error.code(), "sync_name_collision");
        assert!(
            error.to_string().starts_with("sync paths notes/")
                && error.to_string().contains(" differ "),
            "{error}"
        );
        assert!(!vault.path().join("notes").exists());
        let remote = store.head_manifest();
        assert_eq!(remote.version, 1);
        assert!(remote.files.contains_key("notes/a.md"));
        assert!(remote.files.contains_key("notes/A.md"));
    }

    /// A remote entry another device published under a name this device's
    /// file system can still create is installed and carried through, not
    /// refused for being unportable elsewhere.
    #[tokio::test]
    async fn received_unportable_name_keeps_syncing() {
        if cfg!(windows) {
            // Windows cannot create the name at all.
            return;
        }
        let vault = tempfile::tempdir().unwrap();
        let store = MemStore::default();
        seed_remote(&store, &[("notes/a?b.md", "body\n")]);
        let cfg = SyncBackendConfig::default();
        let progress: Progress<'_> = &|_, _, _| {};
        for _ in 0..2 {
            run_sync(vault.path(), &cfg, &store, progress)
                .await
                .unwrap();
        }
        assert!(store.head_manifest().files.contains_key("notes/a?b.md"));
        // Editing it would publish a new version under that name: refused.
        fs::write(vault.path().join("notes/a?b.md"), "edited\n").unwrap();
        let error = run_sync(vault.path(), &cfg, &store, progress)
            .await
            .expect_err("edit must not be published");
        assert!(error.to_string().contains("rename"), "{error}");
    }

    /// Publish `files` as remote version 1 on an empty store.
    fn seed_remote(store: &MemStore, files: &[(&str, &str)]) {
        let info = RemoteVaultInfo {
            vault_id: uuid::Uuid::new_v4().to_string(),
            format_version: FORMAT_VERSION,
            encryption: "none".into(),
        };
        store.insert(VAULT_KEY, serde_json::to_vec(&info).unwrap());
        let mut remote_files = BTreeMap::new();
        for (path, body) in files {
            let hash = snapshot::hash_bytes(body.as_bytes());
            store.insert(&blob_key(&hash), gzip(body.as_bytes()).unwrap());
            remote_files.insert(
                path.to_string(),
                FileEntry {
                    hash,
                    size: body.len() as u64,
                    mtime_ms: 1,
                },
            );
        }
        let manifest = Manifest {
            version: 1,
            files: remote_files,
            scope: snapshot::SyncScope::all(),
        };
        validate_manifest(&manifest).unwrap();
        let manifest_key = "manifests/0000000001-deadbeef.json.gz";
        store.insert(
            manifest_key,
            gzip(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
        );
        let head = HeadPointer {
            version: 1,
            manifest_key: manifest_key.into(),
            updated_at: now(),
        };
        store.insert(HEAD_KEY, serde_json::to_vec(&head).unwrap());
    }

    /// `README.MD` edited on both sides must keep a conflict copy like any
    /// other Markdown file instead of last-writer-wins.
    #[test]
    fn upper_case_markdown_extension_gets_a_conflict_copy() {
        let base = map(&[("README.MD", entry(&"a".repeat(64), 1))]);
        let local = map(&[("README.MD", entry(&"b".repeat(64), 2))]);
        let remote = map(&[("README.MD", entry(&"c".repeat(64), 3))]);
        let all = snapshot::SyncScope::all();
        let plan = merge(&base, &local, &remote, &all, &all);
        assert_eq!(plan.conflict_copies.len(), 1, "{:?}", plan.conflict_copies);
        assert!(plan.merged.contains_key(&plan.conflict_copies[0]));
        assert_eq!(plan.merged["README.MD"].hash, "c".repeat(64));
    }

    #[test]
    fn gunzip_limited_enforces_cap() {
        let packed = gzip(&vec![0u8; 4096]).unwrap();
        assert_eq!(gunzip_limited(&packed, 4096).unwrap().len(), 4096);
        assert!(gunzip_limited(&packed, 4095).is_err());
    }

    /// The remote layout's artifact names must stay covered by the shared
    /// ignore list, or a mirrored store would leak back into the blob store.
    #[test]
    fn store_artifact_names_cover_the_remote_layout() {
        use crate::features::vault::tree::SYNC_STORE_ARTIFACT_NAMES;
        for key in [HEAD_KEY, VAULT_KEY, "blobs", "manifests"] {
            assert!(
                SYNC_STORE_ARTIFACT_NAMES.contains(&key),
                "{key} missing from SYNC_STORE_ARTIFACT_NAMES"
            );
        }
    }

    /// Full two-device round trip against a live S3 endpoint.
    ///
    /// ```sh
    /// docker run -d --rm --name minio -p 19000:9000 \
    ///   -e MINIO_ROOT_USER=testkey -e MINIO_ROOT_PASSWORD=testsecret \
    ///   minio/minio server /data
    /// docker exec minio mc alias set local http://127.0.0.1:9000 testkey testsecret
    /// docker exec minio mc mb local/vault-test
    /// cargo test -p agentero --lib features::sync::engine -- --ignored
    /// ```
    #[tokio::test]
    #[ignore = "requires a local MinIO (see doc comment)"]
    async fn two_device_roundtrip_against_minio() {
        use crate::features::sync::config::SyncBackendConfig;
        use uuid::Uuid;

        let cfg = SyncBackendConfig {
            endpoint: std::env::var("AGENTERO_SYNC_TEST_ENDPOINT")
                .unwrap_or_else(|_| "http://127.0.0.1:19000".into()),
            region: "us-east-1".into(),
            bucket: "vault-test".into(),
            prefix: format!("it-{}", Uuid::new_v4()),
            access_key: "testkey".into(),
            secret_key: "testsecret".into(),
            force_path_style: true,
            auto_sync: false,
            interval_minutes: 30,
            conditional_writes: true,
            scope: snapshot::SyncScope::all(),
            ..SyncBackendConfig::default()
        };
        let noop: &(dyn Fn(&str, usize, usize) + Send + Sync) = &|_, _, _| {};

        let tmp = std::env::temp_dir().join(format!("agentero-sync-it-{}", Uuid::new_v4()));
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        fs::create_dir_all(a.join("papers/x")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("papers/x/NOTES.md"), "# x\n").unwrap();
        fs::write(a.join("papers/x/metadata.json"), r#"{"id":"x"}"#).unwrap();

        // A publishes, empty B joins and receives everything. B adds nothing,
        // so it adopts version 1 rather than republishing it.
        let up = sync_vault(&a, &cfg, noop).await.expect("sync A");
        assert_eq!((up.version, up.uploaded), (1, 2));
        let down = sync_vault(&b, &cfg, noop).await.expect("sync B");
        assert_eq!((down.version, down.downloaded), (1, 2));
        assert_eq!(
            fs::read_to_string(b.join("papers/x/NOTES.md")).unwrap(),
            "# x\n"
        );

        // B edits; A picks it up.
        fs::write(b.join("papers/x/NOTES.md"), "# x\nedited on B\n").unwrap();
        sync_vault(&b, &cfg, noop).await.expect("sync B edit");
        let pull = sync_vault(&a, &cfg, noop).await.expect("sync A pull");
        assert_eq!(pull.downloaded, 1);
        assert!(fs::read_to_string(a.join("papers/x/NOTES.md"))
            .unwrap()
            .contains("edited on B"));

        // Divergent edits on both → conflict copy, then both converge.
        fs::write(a.join("papers/x/NOTES.md"), "# x\nA version\n").unwrap();
        fs::write(b.join("papers/x/NOTES.md"), "# x\nB version\n").unwrap();
        sync_vault(&a, &cfg, noop).await.expect("sync A divergent");
        let conflicted = sync_vault(&b, &cfg, noop).await.expect("sync B divergent");
        assert_eq!(conflicted.conflict_copies.len(), 1);
        sync_vault(&a, &cfg, noop).await.expect("sync A converge");
        // Compare content only: mtimes legitimately differ across devices.
        let hashes = |vault: &Path| -> BTreeMap<String, String> {
            snapshot::scan_vault(vault, &Manifest::default(), &snapshot::SyncScope::all())
                .unwrap()
                .into_iter()
                .map(|(k, v)| (k, v.hash))
                .collect()
        };
        assert_eq!(hashes(&a), hashes(&b), "both devices converge");

        let _ = fs::remove_dir_all(&tmp);
    }

    /// Full two-device round trip against a live WebDAV endpoint.
    ///
    /// ```sh
    /// AGENTERO_SYNC_WEBDAV_TEST_URL=https://dav.jianguoyun.com/dav/ \
    /// AGENTERO_SYNC_WEBDAV_TEST_USERNAME=user@example.com \
    /// AGENTERO_SYNC_WEBDAV_TEST_PASSWORD=app-password \
    /// cargo test -p agentero --lib integration::sync::engine -- --ignored
    /// ```
    ///
    /// Uses a fresh `agentero-it-<hex>` directory per run (created via MKCOL;
    /// Nutstore caps top-level folder name length, so keep it short); clean
    /// it up afterwards by deleting the directory (Nutstore requires deleting
    /// files before their parent collection).
    ///
    /// Set `AGENTERO_SYNC_WEBDAV_TEST_DEGRADED=1` to opt into the degraded
    /// protocol (required for servers that ignore conditional headers, e.g.
    /// fnOS built-in WebDAV; the probe result is printed either way).
    #[tokio::test]
    #[ignore = "requires a live WebDAV server (see doc comment)"]
    async fn two_device_roundtrip_against_webdav() {
        use crate::features::sync::config::SyncBackendKind;
        use uuid::Uuid;

        let base = std::env::var("AGENTERO_SYNC_WEBDAV_TEST_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:9001".into());
        let nonce = &Uuid::new_v4().simple().to_string()[..12];
        let mut cfg = SyncBackendConfig {
            backend: SyncBackendKind::Webdav,
            webdav_url: format!("{}/agentero-it-{nonce}", base.trim_end_matches('/')),
            webdav_username: std::env::var("AGENTERO_SYNC_WEBDAV_TEST_USERNAME")
                .unwrap_or_default(),
            webdav_password: std::env::var("AGENTERO_SYNC_WEBDAV_TEST_PASSWORD")
                .unwrap_or_default(),
            auto_sync: false,
            interval_minutes: 30,
            conditional_writes: true,
            scope: snapshot::SyncScope::all(),
            ..SyncBackendConfig::default()
        };
        // Mirror sync_configure: reachability (creates the directory) plus
        // the conditional-write probe that seeds the persisted flag.
        let probed = test_connection(Path::new("."), &cfg)
            .await
            .expect("webdav test_connection");
        cfg.conditional_writes = probed;
        cfg.allow_degraded_sync = std::env::var("AGENTERO_SYNC_WEBDAV_TEST_DEGRADED")
            .map(|v| v == "1")
            .unwrap_or(false);
        eprintln!("webdav conditional writes: {probed}");

        let noop: &(dyn Fn(&str, usize, usize) + Send + Sync) = &|_, _, _| {};

        let tmp = std::env::temp_dir().join(format!("agentero-sync-it-{}", Uuid::new_v4()));
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        fs::create_dir_all(a.join("papers/x")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("papers/x/NOTES.md"), "# x\n").unwrap();
        fs::write(a.join("papers/x/metadata.json"), r#"{"id":"x"}"#).unwrap();

        // A publishes, empty B joins and receives everything. B adds nothing,
        // so it adopts version 1 rather than republishing it.
        let up = sync_vault(&a, &cfg, noop).await.expect("sync A");
        assert_eq!((up.version, up.uploaded), (1, 2));
        let down = sync_vault(&b, &cfg, noop).await.expect("sync B");
        assert_eq!((down.version, down.downloaded), (1, 2));
        assert_eq!(
            fs::read_to_string(b.join("papers/x/NOTES.md")).unwrap(),
            "# x\n"
        );

        // B edits; A picks it up.
        fs::write(b.join("papers/x/NOTES.md"), "# x\nedited on B\n").unwrap();
        sync_vault(&b, &cfg, noop).await.expect("sync B edit");
        let pull = sync_vault(&a, &cfg, noop).await.expect("sync A pull");
        assert_eq!(pull.downloaded, 1);
        assert!(fs::read_to_string(a.join("papers/x/NOTES.md"))
            .unwrap()
            .contains("edited on B"));

        // Divergent edits on both → conflict copy, then both converge.
        fs::write(a.join("papers/x/NOTES.md"), "# x\nA version\n").unwrap();
        fs::write(b.join("papers/x/NOTES.md"), "# x\nB version\n").unwrap();
        sync_vault(&a, &cfg, noop).await.expect("sync A divergent");
        let conflicted = sync_vault(&b, &cfg, noop).await.expect("sync B divergent");
        assert_eq!(conflicted.conflict_copies.len(), 1);
        sync_vault(&a, &cfg, noop).await.expect("sync A converge");
        // Compare content only: mtimes legitimately differ across devices.
        let hashes = |vault: &Path| -> BTreeMap<String, String> {
            snapshot::scan_vault(vault, &Manifest::default(), &snapshot::SyncScope::all())
                .unwrap()
                .into_iter()
                .map(|(k, v)| (k, v.hash))
                .collect()
        };
        assert_eq!(hashes(&a), hashes(&b), "both devices converge");

        let _ = fs::remove_dir_all(&tmp);
    }
}
