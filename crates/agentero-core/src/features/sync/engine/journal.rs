//! Experimental WebDAV format. Each record adds file versions and explicitly
//! retires observed versions. Concurrent adds survive even if their author
//! never reconnects. A directory omission is never a removal operation.
use super::*;
use crate::features::sync::{
    lock::SyncLock,
    webdav::{WebdavClient, JOURNAL_LIST_LIMIT},
};
use std::collections::BTreeSet;

type Files = BTreeMap<String, FileEntry>;
type Records = BTreeMap<String, Record>;
type Version = (String, String); // record hash, original path

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    parents: BTreeSet<String>,
    adds: Files,
    removes: BTreeSet<Version>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Journal {
    store: String,
    vault_id: String,
    records: Records,
    scope: SyncScope,
    // While applying a published view, either the before or the target
    // bytes can legitimately be on disk after interruption.
    before: BTreeMap<String, Option<String>>,
}

fn state_path(vault: &Path) -> std::path::PathBuf {
    local::sync_dir(vault).join("webdav-journal.json")
}

pub(super) fn binding(vault: &Path, cfg: &SyncBackendConfig) -> Result<Option<Journal>, AppError> {
    let journal = local::read_json::<Journal>(&state_path(vault))?;
    if journal
        .as_ref()
        .is_some_and(|j| cfg.backend != SyncBackendKind::Webdav || j.store != cfg.remote_identity())
    {
        return Err(AppError::message(
            "disconnect the WebDAV journal before changing stores",
        ));
    }
    Ok(journal)
}

impl Journal {
    pub(super) async fn verify_remote(&self, client: &WebdavClient) -> Result<(), AppError> {
        let info = remote_info(client).await?;
        if !info.is_some_and(|info| info.format_version == 2 && info.vault_id == self.vault_id) {
            return Err(AppError::message("WebDAV journal identity changed"));
        }
        Ok(())
    }
}

async fn remote_info(client: &WebdavClient) -> Result<Option<RemoteVaultInfo>, AppError> {
    client
        .get(VAULT_KEY)
        .await?
        .map(|(bytes, _)| serde_json::from_slice(&bytes))
        .transpose()
        .map_err(Into::into)
}

/// Explicitly initialize a new journal or join one on another device.
pub async fn configure_webdav_journal(
    lock: &SyncLock,
    cfg: &SyncBackendConfig,
) -> Result<(), AppError> {
    let vault = lock.vault();
    crate::features::sync::ensure_vault_sync_available(vault)?;
    if cfg.backend != SyncBackendKind::Webdav {
        return Err(AppError::message("journal requires a WebDAV binding"));
    }
    cfg.validate()?;
    let client = WebdavClient::new(cfg)?;
    client.ensure_root().await?;
    if let Some(state) = binding(vault, cfg)? {
        state.verify_remote(&client).await?;
        client.test_journal().await?;
        return Ok(());
    }
    if recovery::unfinished(vault)?
        || local::read_meta(vault)?.last_sync_at.is_some()
        || local::read_base(vault)?.version != 0
    {
        return Err(AppError::message(
            "use a fresh test vault or explicitly disconnect its previous sync binding",
        ));
    }
    let vault_id = match remote_info(&client).await? {
        Some(info) if info.format_version == 2 && uuid::Uuid::parse_str(&info.vault_id).is_ok() => {
            info.vault_id
        }
        Some(_) => {
            return Err(AppError::message(
                "use a separate directory for the WebDAV journal",
            ))
        }
        None => {
            client.create_journal().await?;
            let id = local::ensure_vault_id(vault)?;
            let info = RemoteVaultInfo {
                vault_id: id.clone(),
                format_version: 2,
                encryption: "none".into(),
            };
            client
                .journal_put(VAULT_KEY, serde_json::to_vec(&info)?)
                .await?;
            id
        }
    };
    client.test_journal().await?;
    local::set_vault_id(vault, &vault_id)?;
    local::write_json(
        &state_path(vault),
        &Journal {
            store: cfg.remote_identity(),
            vault_id,
            records: Records::new(),
            scope: cfg.scope,
            before: BTreeMap::new(),
        },
    )
}

struct Value {
    versions: BTreeSet<Version>,
    entry: FileEntry,
}

/// Give concurrent versions stable filenames on every device, reserving
/// real user paths before assigning any conflict name.
fn view(records: &Records, seen: &BTreeSet<String>) -> Result<BTreeMap<String, Value>, AppError> {
    let mut removed = BTreeSet::new();
    for id in seen {
        let record = &records[id];
        if !record.parents.is_subset(seen) {
            return Err(AppError::message(
                "WebDAV journal is missing parent records",
            ));
        }
        for (source, path) in &record.removes {
            if !seen.contains(source) || !records[source].adds.contains_key(path) {
                return Err(AppError::message(
                    "WebDAV journal is missing a retired file version",
                ));
            }
        }
        removed.extend(&record.removes);
    }
    let mut paths = BTreeMap::<&String, BTreeMap<&String, Value>>::new();
    for id in seen {
        for (path, entry) in &records[id].adds {
            let version = (id.clone(), path.clone());
            if removed.contains(&version) {
                continue;
            }
            paths
                .entry(path)
                .or_default()
                .entry(&entry.hash)
                .or_insert_with(|| Value {
                    versions: BTreeSet::new(),
                    entry: entry.clone(),
                })
                .versions
                .insert(version);
        }
    }
    let mut reserved: BTreeSet<String> = paths.keys().map(|p| (**p).clone()).collect();
    let mut result = BTreeMap::new();
    for (path, variants) in paths {
        for (index, (hash, value)) in variants.into_iter().enumerate() {
            let name = if index == 0 {
                path.clone()
            } else {
                (1..)
                    .map(|n| conflict_name(path, hash, n))
                    .find(|name| reserved.insert(name.clone()))
                    .expect("unbounded conflict names")
            };
            result.insert(name, value);
        }
    }
    validate_tree(&result)?;
    Ok(result)
}

/// Plan installing `target` over the scanned `local` files.
///
/// The merge base holds only local files whose exact bytes the journal has
/// recorded at that path. A local file the journal never saw (skipped for
/// scope, or not yet published) has no base, so its absence from `target`
/// reads as a local addition and is kept. A recorded version that `target`
/// lacks was retired by every record that added it, which is the only case
/// that deletes a local file.
#[cfg(test)]
fn plan_install(records: &Records, local: &Files, target: &Files, scope: &SyncScope) -> MergePlan {
    plan_install_with(records, local, target, scope, NameRules::HOST)
}

/// [`plan_install`] under explicit file-name rules ([`NameRules`]).
fn plan_install_with(
    records: &Records,
    local: &Files,
    target: &Files,
    scope: &SyncScope,
    names: NameRules,
) -> MergePlan {
    let base: Files = local
        .iter()
        .filter(|(path, file)| {
            records.values().any(|record| {
                record
                    .adds
                    .get(*path)
                    .is_some_and(|added| added.hash == file.hash)
            })
        })
        .map(|(path, file)| (path.clone(), file.clone()))
        .collect();
    merge_with(&base, local, target, scope, &SyncScope::all(), names)
}

fn same_file(entry: Option<&FileEntry>, other: Option<&FileEntry>) -> bool {
    entry.map(|f| &f.hash) == other.map(|f| &f.hash)
}

fn record_key(id: &str) -> String {
    format!("manifests/{}/{id}.json", &id[..1])
}

/// Shape check for one remote journal record: every added path and hash, and
/// every retired path, must be a safe vault-relative path.
fn validate_record(record: &Record) -> Result<(), AppError> {
    validate_manifest(&Manifest {
        files: record.adds.clone(),
        ..Default::default()
    })?;
    for (_, path) in &record.removes {
        validate_remote_path(path)?;
    }
    Ok(())
}

async fn fetch_records(
    client: &WebdavClient,
    records: &mut Records,
    previous: &BTreeSet<String>,
) -> Result<BTreeSet<String>, AppError> {
    let seen = client.list_journal_records().await?;
    if !previous.is_subset(&seen) {
        return Err(AppError::message(
            "WebDAV listing omitted previously observed journal records",
        ));
    }
    for (id, cached) in records.iter() {
        if snapshot::hash_bytes(&serde_json::to_vec(cached)?) != *id {
            return Err(AppError::message("invalid local WebDAV journal checkpoint"));
        }
    }
    for id in seen.difference(previous) {
        let bytes = client
            .journal_record(&record_key(id), MAX_MANIFEST_BYTES as usize)
            .await?;
        let record: Record = serde_json::from_slice(&bytes)?;
        if snapshot::hash_bytes(&bytes) != *id || serde_json::to_vec(&record)? != bytes {
            return Err(AppError::message("WebDAV journal record checksum mismatch"));
        }
        validate_record(&record)?;
        records.insert(id.clone(), record);
    }
    Ok(seen)
}

#[cfg(test)]
fn local_changes(
    state: &Journal,
    scope: SyncScope,
    local: &Files,
    base: &BTreeMap<String, Value>,
    remote: &BTreeMap<String, Value>,
) -> Record {
    local_changes_with(state, scope, local, base, remote, NameRules::HOST)
}

/// [`local_changes`] under explicit file-name rules ([`NameRules`]).
fn local_changes_with(
    state: &Journal,
    scope: SyncScope,
    local: &Files,
    base: &BTreeMap<String, Value>,
    remote: &BTreeMap<String, Value>,
    names: NameRules,
) -> Record {
    let paths: BTreeSet<_> = base.keys().chain(local.keys()).collect();
    let roots = scope::paper_roots(paths.iter().map(|p| p.as_str()));
    let mut change = Record::default();
    for path in paths {
        let current = local.get(path);
        // A recorded name this file system cannot store is absent locally by
        // necessity, not deleted: never retire it from here.
        if scope::excluded(&scope, path, &roots) || !names.storable(path) {
            continue;
        }
        let old = base
            .get(path)
            .filter(|_| !scope::excluded(&state.scope, path, &roots));
        if same_file(current, old.map(|old| &old.entry))
            || state
                .before
                .get(path)
                .is_some_and(|hash| hash.as_ref() == current.map(|f| &f.hash))
        {
            continue;
        }
        if old.is_none() && same_file(current, remote.get(path).map(|value| &value.entry)) {
            continue;
        }
        // A third value during interrupted apply may be an edit of the
        // pre-download file. Preserve the incoming version in that case.
        if let Some(old) = old.filter(|_| !state.before.contains_key(path)) {
            change.removes.extend(old.versions.iter().cloned());
        }
        if let Some(file) = current {
            change.adds.insert(path.clone(), file.clone());
        }
    }
    change
}

pub(super) async fn run(
    vault: &Path,
    cfg: &SyncBackendConfig,
    mut state: Journal,
    progress: Progress<'_>,
) -> Result<SyncOutcome, AppError> {
    let client = WebdavClient::new(cfg)?;
    state.verify_remote(&client).await?;
    progress("pull", 0, 0);
    let mut records = std::mem::take(&mut state.records);
    let previous = records.keys().cloned().collect::<BTreeSet<_>>();
    let mut seen = fetch_records(&client, &mut records, &previous).await?;
    let remote = view(&records, &seen)?;
    let base = view(&records, &previous)?;
    progress("scan", 0, 0);
    local::clear_staged(vault)?;
    let scope = cfg.scope;
    let mut scan_cache = Manifest::default();
    if state.before.is_empty() && state.scope == scope {
        scan_cache.files = base
            .iter()
            .map(|(path, value)| (path.clone(), value.entry.clone()))
            .collect();
    }
    let (local, ignored) = scan_local(vault, scan_cache, scope).await?;
    let mut change = local_changes_with(&state, scope, &local, &base, &remote, NameRules::HOST);
    // Every add is a new publication from this device, so none may carry a
    // name another device cannot create.
    check_publishable(&change.adds, &Files::new())?;
    let mut outcome = SyncOutcome::default();
    let target = if change.adds.is_empty() && change.removes.is_empty() {
        remote
    } else {
        // Parents are the history the local edits were based on. A retry
        // after losing the PUT response must generate the same record ID.
        change.parents = previous.clone();
        for id in &previous {
            for parent in &records[id].parents {
                change.parents.remove(parent);
            }
        }
        let available: HashSet<_> = records
            .values()
            .flat_map(|r| r.adds.values().map(|e| e.hash.clone()))
            .collect();
        // Check every limit before the first upload so a refused record
        // never leaves orphaned blobs behind.
        let bytes = serde_json::to_vec(&change)?;
        if bytes.len() > MAX_MANIFEST_BYTES as usize {
            return Err(AppError::message(
                "WebDAV journal record exceeds size limit",
            ));
        }
        let id = snapshot::hash_bytes(&bytes);
        let unpublished = seen.insert(id.clone());
        if seen.iter().filter(|key| key.starts_with(&id[..1])).count() >= JOURNAL_LIST_LIMIT {
            return Err(AppError::message(
                "WebDAV journal prototype reached the directory listing limit",
            ));
        }
        let uploads: Vec<(String, FileEntry)> = {
            let mut pending = available;
            change
                .adds
                .iter()
                .filter(|(_, entry)| pending.insert(entry.hash.clone()))
                .map(|(path, entry)| (path.clone(), entry.clone()))
                .collect()
        };
        records.insert(id.clone(), change);
        let target = view(&records, &seen)?;
        for (i, (path, entry)) in uploads.iter().enumerate() {
            progress("upload", i + 1, uploads.len());
            client
                .journal_put(&blob_key(&entry.hash), read_blob(vault, path, entry)?)
                .await?;
            outcome.uploaded += 1;
        }
        if unpublished {
            client.journal_put(&record_key(&id), bytes).await?;
        }
        outcome.removed_remote = remote.keys().filter(|p| !target.contains_key(*p)).count();
        target
    };
    let files = target
        .iter()
        .map(|(p, v)| (p.clone(), v.entry.clone()))
        .collect();
    // Reuse the ordinary merge planner to install this view, including scope
    // and shape checks. Only versions the records retire are deleted locally.
    let plan = plan_install_with(&records, &local, &files, &scope, NameRules::HOST);
    outcome
        .conflict_copies
        .extend(plan.downloads.iter().filter_map(|(path, _)| {
            target[path]
                .versions
                .first()
                .filter(|(_, original)| original != path)
                .map(|_| path.clone())
        }));
    let prepared = prepare_local(vault, &client, &plan, &local, progress).await?;
    let checkpoint_changed = scope != state.scope || !state.before.is_empty();
    state.records = records;
    state.scope = scope;
    state.before = plan
        .downloads
        .iter()
        .map(|(p, _)| p)
        .chain(&plan.delete_local)
        .map(|p| (p.clone(), local.get(p).map(|f| f.hash.clone())))
        .collect();
    if previous != seen || !state.before.is_empty() || checkpoint_changed {
        local::write_json(&state_path(vault), &state)?;
    }
    prepared.apply(vault, &plan, &local, &mut outcome)?;
    if !state.before.is_empty() {
        state.before.clear();
        local::write_json(&state_path(vault), &state)?;
    }
    refresh_catalog_if_needed(vault)?;
    outcome.version = state.records.len() as u64;
    let skipped_names = local::read_meta(vault)
        .map(|meta| meta.skipped_names)
        .unwrap_or_default();
    local::write_meta(
        vault,
        &SyncMeta {
            last_sync_at: Some(now()),
            last_version: outcome.version,
            skipped_names,
            ..Default::default()
        },
    )?;
    fill_skipped(vault, &mut outcome, ignored);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(seed: char) -> String {
        seed.to_string().repeat(64)
    }

    fn files(pairs: &[(&str, &str)]) -> Files {
        pairs
            .iter()
            .map(|(path, hash)| {
                let entry = FileEntry {
                    hash: (*hash).into(),
                    size: 1,
                    mtime_ms: 1,
                };
                (path.to_string(), entry)
            })
            .collect()
    }

    fn record(parents: &[&str], adds: &[(&str, &str)], removes: &[(&str, &str)]) -> Record {
        Record {
            parents: parents.iter().map(|id| id.to_string()).collect(),
            adds: files(adds),
            removes: removes
                .iter()
                .map(|(id, path)| (id.to_string(), path.to_string()))
                .collect(),
        }
    }

    fn ids(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn record_retires_must_be_safe_vault_paths() {
        let id = hash('a');
        let add = hash('b');
        assert!(validate_record(&record(
            &[],
            &[("notes/a.md", &add)],
            &[(&id, "notes/old.md")]
        ))
        .is_ok());
        for path in [
            "../outside.md",
            "notes/../../outside.md",
            "./notes.md",
            "/etc/passwd",
            "notes//a.md",
            "notes\\a.md",
            "",
        ] {
            assert!(
                validate_record(&record(&[], &[], &[(&id, path)])).is_err(),
                "accepted retire path {path:?}"
            );
        }
        // A drive letter is a valid record everywhere; only a Windows device,
        // where it would name another drive, skips that one path.
        let drive = validate_record(&record(&[], &[], &[(&id, "C:/Windows/x.md")]));
        assert!(drive.is_ok());
        assert!(!super::super::storable_on("C:/Windows/x.md", true));
        assert!(super::super::storable_on("C:/Windows/x.md", false));
    }

    fn journal(scope: SyncScope, before: &[(&str, Option<&str>)]) -> Journal {
        Journal {
            store: "mem".into(),
            vault_id: "vault".into(),
            records: Records::new(),
            scope,
            before: before
                .iter()
                .map(|(path, hash)| (path.to_string(), hash.map(str::to_owned)))
                .collect(),
        }
    }

    /// The planning half of `run` without WebDAV I/O: publish local changes
    /// as record "local", then plan installing the resulting view.
    fn plan_pass(
        state: &Journal,
        records: &mut Records,
        scope: SyncScope,
        local: &Files,
        previous: &BTreeSet<String>,
        seen: &BTreeSet<String>,
    ) -> MergePlan {
        let remote = view(records, seen).unwrap();
        let base = view(records, previous).unwrap();
        let mut change = local_changes(state, scope, local, &base, &remote);
        let target = if change.adds.is_empty() && change.removes.is_empty() {
            remote
        } else {
            change.parents = previous.clone();
            let mut seen = seen.clone();
            seen.insert("local".into());
            records.insert("local".into(), change);
            view(records, &seen).unwrap()
        };
        let target: Files = target
            .into_iter()
            .map(|(path, value)| (path, value.entry))
            .collect();
        plan_install(records, local, &target, &scope)
    }

    /// R62-2: a recorded name Windows cannot store is absent locally by
    /// necessity, so Windows rules never retire it; other rules do.
    #[test]
    fn local_changes_never_retire_names_this_device_cannot_store() {
        let (a, b) = (hash('a'), hash('b'));
        let mut records = Records::new();
        records.insert(
            "r1".into(),
            record(&[], &[("notes/CON.md", &a), ("notes/ok.md", &b)], &[]),
        );
        let seen = ids(&["r1"]);
        let base = view(&records, &seen).unwrap();
        let remote = view(&records, &seen).unwrap();
        let local = files(&[("notes/ok.md", &b)]);
        let all = SyncScope::all();
        let state = journal(all, &[]);
        let change = local_changes_with(&state, all, &local, &base, &remote, NameRules::WINDOWS);
        assert!(change.removes.is_empty(), "{:?}", change.removes);
        assert!(change.adds.is_empty());
        let change = local_changes_with(&state, all, &local, &base, &remote, NameRules::POSIX);
        assert_eq!(change.removes.len(), 1);
        // Installing the view keeps it, without downloading it on Windows.
        let target: Files = remote
            .iter()
            .map(|(path, value)| (path.clone(), value.entry.clone()))
            .collect();
        let plan = plan_install_with(&records, &local, &target, &all, NameRules::WINDOWS);
        assert!(plan.downloads.is_empty() && plan.delete_local.is_empty());
        assert_eq!(plan.unstorable, ["notes/CON.md"]);
    }

    /// Regression for #57: with PDFs out of scope, a local-only PDF in a
    /// paper whose NOTES.md was deleted is never published. Using `local` as
    /// the merge base deleted it although no record ever retired it.
    #[test]
    fn unpublished_local_file_is_not_deleted() {
        let (notes, pdf) = (hash('a'), hash('b'));
        let mut records = Records::new();
        records.insert(
            "r1".into(),
            record(&[], &[("papers/coll/x/NOTES.md", &notes)], &[]),
        );
        let scope = SyncScope {
            pdf: false,
            source: true,
            attachments: true,
        };
        let local = files(&[("papers/coll/x/supp.pdf", &pdf)]);
        let plan = plan_pass(
            &journal(scope, &[]),
            &mut records,
            scope,
            &local,
            &ids(&["r1"]),
            &ids(&["r1"]),
        );
        assert!(
            plan.delete_local.is_empty(),
            "deleted {:?}",
            plan.delete_local
        );
        // Under the old planner the same inputs delete the file.
        let old = merge(&local, &local, &Files::new(), &scope, &SyncScope::all());
        assert_eq!(old.delete_local, vec!["papers/coll/x/supp.pdf".to_string()]);
    }

    /// Skips through `state.before` keep working: the version another device
    /// retired is still removed, a file whose bytes match the incoming add
    /// stays.
    #[test]
    fn retired_versions_are_still_deleted_after_an_interrupted_apply() {
        let (a, b, c, d) = (hash('a'), hash('b'), hash('c'), hash('d'));
        let mut records = Records::new();
        records.insert(
            "r1".into(),
            record(&[], &[("notes/p.md", &a), ("notes/q.md", &b)], &[]),
        );
        records.insert(
            "r2".into(),
            record(&["r1"], &[("notes/n.md", &d)], &[("r1", "notes/p.md")]),
        );
        let scope = SyncScope::all();
        let state = journal(scope, &[("notes/p.md", Some(a.as_str()))]);
        let local = files(&[("notes/p.md", &a), ("notes/q.md", &c), ("notes/n.md", &d)]);
        let plan = plan_pass(
            &state,
            &mut records,
            scope,
            &local,
            &ids(&["r1"]),
            &ids(&["r1", "r2"]),
        );
        assert_eq!(plan.delete_local, vec!["notes/p.md".to_string()]);
        assert!(plan.downloads.is_empty());
    }

    /// A local file the journal has never recorded is never deleted, even if
    /// the target view lacks its path; a recorded version absent from the
    /// target is.
    #[test]
    fn only_recorded_versions_can_be_deleted() {
        let (a, e) = (hash('a'), hash('e'));
        let mut records = Records::new();
        records.insert("r1".into(), record(&[], &[("notes/p.md", &a)], &[]));
        let local = files(&[("notes/p.md", &a), ("notes/local-only.md", &e)]);
        let plan = plan_install(&records, &local, &Files::new(), &SyncScope::all());
        assert_eq!(plan.delete_local, vec!["notes/p.md".to_string()]);
        assert!(plan.merged.contains_key("notes/local-only.md"));

        // Different bytes at a recorded path count as a local edit: kept.
        let edited = files(&[("notes/p.md", &e)]);
        let plan = plan_install(&records, &edited, &Files::new(), &SyncScope::all());
        assert!(plan.delete_local.is_empty());
        assert!(plan.merged.contains_key("notes/p.md"));
    }
}
