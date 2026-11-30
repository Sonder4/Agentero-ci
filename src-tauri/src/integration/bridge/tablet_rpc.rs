//! Vault-scoped services for an authenticated Bridge peer.

#[path = "tablet_fs.rs"]
mod files;
#[path = "tablet_marks.rs"]
mod marks;
#[path = "tablet_paper_ops.rs"]
mod paper_ops;

use crate::core::error::{ApiResult, AppError};
use crate::features::writing::remote::{self, WriteArgs, WriteOutcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tokio::sync::broadcast;

pub(super) type Changes = broadcast::Sender<(&'static str, Value)>;
const FILE_CHANGED: &str = "vault:file-changed";
const METHODS: &[&str] = &[
    "vault_read_text_versioned",
    "vault_write_text_versioned",
    "vault_write_bytes_versioned",
    "vault_mkdir",
    "wiki_move",
    "paper_marks_list",
    "paper_mark_get",
    "paper_mark_apply",
    "paper_import_local_pdf",
    "paper_update_meta",
    "path_list_trash",
    "path_trash",
    "path_restore_item",
    "path_purge_item",
    "writing_compile_status",
    "latex_clean",
    "latex_synctex_forward",
    "latex_synctex_backward",
];

#[derive(Deserialize)]
struct FilePath {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveText {
    path: String,
    content: String,
    expected_version: Option<String>,
}

pub(super) fn add_capabilities(info: &mut Value) {
    if let Some(capabilities) = info.get_mut("capabilities").and_then(Value::as_array_mut) {
        capabilities.extend(METHODS.iter().map(|method| Value::from(*method)));
    }
}

pub(super) async fn dispatch(
    app: &AppHandle,
    root: &Path,
    method: &str,
    params: &Value,
    changes: &Changes,
) -> Result<Option<Value>, AppError> {
    refuse_unsupported(method)?;
    let result = match method {
        "vault_read_text_versioned" => {
            let args: FilePath = args(params)?;
            let (path, rel) = editable_path(root, &args.path, false)?;
            let text = remote::read_resolved_text(&path, rel)?;
            let data = json!({"content": text.content, "version": text.sha256});
            if serde_json::to_vec(&data)?.len() > 12 * 1024 * 1024 {
                return Err(AppError::domain(
                    "writing_too_large",
                    "Text exceeds the Bridge message limit",
                ));
            }
            data
        }
        "vault_write_text_versioned" => {
            let args: SaveText = args(params)?;
            let kind = if args.expected_version.is_some() {
                "modify"
            } else {
                "create"
            };
            let outcome = remote::write_versioned(
                root,
                WriteArgs {
                    path: args.path,
                    content: args.content,
                    base_sha256: args.expected_version,
                    operation_id: None,
                },
                editable_path,
            )?;
            let WriteOutcome::Written { path, sha256, .. } = outcome else {
                return Err(write_conflict());
            };
            notify_files(changes, vec![path], kind);
            json!({"version": sha256})
        }
        "vault_write_bytes_versioned" => files::write(root, args(params)?, changes)?,
        "vault_mkdir" => files::mkdir(root, &args::<FilePath>(params)?.path, changes)?,
        "wiki_move" => files::move_file(app, root, args(params)?, changes).await?,
        "paper_marks_list" => json_data(marks::list(root, args(params)?)?)?,
        "paper_mark_get" => json_data(marks::get(root, args(params)?)?)?,
        "paper_mark_apply" => {
            let outcome = marks::apply(root, args(params)?)?;
            if outcome.changed {
                let _ = changes.send((
                    "paper:marks-changed",
                    json!({"paperPath": outcome.paper_path, "kind": outcome.kind, "id": outcome.id}),
                ));
            }
            json_data(outcome)?
        }
        "paper_import_local_pdf" => {
            paper_ops::import_pdf(app, root, args(params)?, changes).await?
        }
        "paper_update_meta" => paper_ops::update_meta(root, args(params)?, changes)?,
        "path_list_trash" => paper_ops::list_trash(root)?,
        "path_trash" => paper_ops::trash(app, root, args(params)?, changes).await?,
        "path_restore_item" => paper_ops::restore(root, args(params)?, changes).await?,
        "path_purge_item" => paper_ops::purge_item(root, args(params)?, changes)?,
        "latex_synctex_forward" => paper_ops::synctex_forward(root, args(params)?).await?,
        "latex_synctex_backward" => paper_ops::synctex_backward(root, args(params)?).await?,
        "latex_clean" => {
            use tauri::Manager;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Clean {
                root_path: String,
                build: Option<remote::compile::BuildOptions>,
            }
            let clean: Clean = args(params)?;
            let paths = remote::compile::clean(
                app.state::<crate::features::jobs::JobCenter>().inner(),
                root,
                &clean.root_path,
                clean.build.unwrap_or_default(),
            )
            .await?;
            notify_files(changes, paths, "remove");
            Value::Null
        }
        _ => return Ok(None),
    };
    Ok(Some(result))
}

/// Methods the Bridge deliberately does not serve.
///
/// `path_purge_trash` empties the whole recycle bin. Over the Bridge it would
/// also destroy items trashed on the computer (or another device) after the
/// user pressed "Empty" and before the Host ran it, and a replayed request
/// would do the same. Peers delete exact items with `path_purge_item`; the
/// desktop keeps its own local "Empty recycle bin".
const UNSUPPORTED: &[&str] = &["path_purge_trash"];

fn refuse_unsupported(method: &str) -> Result<(), AppError> {
    if UNSUPPORTED.contains(&method) {
        return Err(AppError::domain(
            "bridge_unsupported",
            "This action is not available over the Bridge",
        ));
    }
    Ok(())
}

fn write_conflict() -> AppError {
    AppError::domain(
        "vault_write_conflict",
        "Vault file changed on the Host; reload its current version before saving",
    )
}

fn args<T: for<'de> Deserialize<'de>>(value: &Value) -> Result<T, AppError> {
    T::deserialize(value)
        .map_err(|error| AppError::domain("bridge_invalid_params", error.to_string()))
}

fn json_data(value: impl Serialize) -> Result<Value, AppError> {
    Ok(serde_json::to_value(value)?)
}

fn api_data<T>(result: ApiResult<T>, error_code: &'static str) -> Result<T, AppError> {
    result.data.filter(|_| result.ok).ok_or_else(|| {
        if let Some(error) = result.error {
            log::warn!("Bridge {error_code}: {}", error.message);
        }
        AppError::domain(error_code, "Host operation failed")
    })
}

fn invalid_path() -> AppError {
    AppError::domain(
        "bridge_path_invalid",
        "Expected a path within the shared Vault",
    )
}

pub(super) fn visible_relative(raw: &str) -> Result<String, AppError> {
    let normalized = raw.replace('\\', "/");
    if normalized.split('/').any(|part| {
        part.is_empty()
            || part.starts_with('.')
            || part.ends_with(['.', ' '])
            || part.contains([':', '<', '>', '"', '|', '?', '*'])
            || part.chars().any(char::is_control)
    }) {
        return Err(invalid_path());
    }
    Ok(normalized)
}

// Check every existing component, including a target about to be replaced.
// This also prevents a hidden or out-of-Vault link from aliasing a public path.
pub(super) fn resolve_relative(
    root: &Path,
    raw: &str,
    allow_missing: bool,
) -> Result<(PathBuf, String), AppError> {
    let relative = visible_relative(raw)?;
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for part in relative.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(invalid_path()),
            Ok(_) => {
                let canonical = path.canonicalize()?;
                if canonical != path || !canonical.starts_with(&root) {
                    return Err(invalid_path());
                }
            }
            Err(error) if allow_missing && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(AppError::domain(
                    "bridge_not_found",
                    "Vault path does not exist",
                ));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok((path, relative))
}

pub(super) fn editable_path(
    root: &Path,
    raw: &str,
    writing: bool,
) -> Result<(PathBuf, String), AppError> {
    let (path, relative) = resolve_relative(root, raw, writing)?;
    if relative.split('/').any(|part| {
        [
            "marks",
            "metadata.json",
            "annotations.json",
            "tablet-ink.json",
        ]
        .iter()
        .any(|special| part.eq_ignore_ascii_case(special))
    }) || (writing && !path.parent().is_some_and(Path::is_dir))
    {
        return Err(invalid_path());
    }
    Ok((path, relative))
}

fn notify_files(changes: &Changes, paths: Vec<String>, kind: &str) {
    if !paths.is_empty() {
        let _ = changes.send((FILE_CHANGED, json!({"paths": paths, "kind": kind})));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versioned_write_refuses_a_disk_edit_after_reading() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("note.md");
        fs::write(&path, "editor base").unwrap();
        let snap = remote::read_resolved_text(&path, "note.md".into()).unwrap();
        fs::write(&path, "desktop edit").unwrap();
        let outcome = remote::write_versioned(
            root.path(),
            WriteArgs {
                path: "note.md".into(),
                content: "tablet edit".into(),
                base_sha256: Some(snap.sha256),
                operation_id: None,
            },
            editable_path,
        )
        .unwrap();
        assert!(
            matches!(outcome, WriteOutcome::Conflict { current_content: Some(text), .. } if text == "desktop edit")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "desktop edit");
        for inaccessible in [
            "../note.md",
            "C:note.md",
            ".agentero/catalog.sqlite",
            "papers/p/marks/annotations.json",
        ] {
            assert!(editable_path(root.path(), inaccessible, true).is_err());
        }
    }

    #[test]
    fn purging_the_whole_trash_is_refused_and_keeps_its_contents() {
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        fs::write(root.join("note.md"), "recycled").unwrap();
        crate::features::vault::trash::trash_paths(root, &["note.md".into()]).unwrap();
        let before = crate::features::vault::trash::list_trash(root).unwrap();
        assert_eq!(before.len(), 1);

        // Refused before any argument parsing, even with the old confirmation.
        let error = refuse_unsupported("path_purge_trash").unwrap_err();
        assert_eq!(error.code(), "bridge_unsupported");
        assert!(!METHODS.contains(&"path_purge_trash"));

        let after = crate::features::vault::trash::list_trash(root).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after[0].batch_id, before[0].batch_id);
        // Exact item deletion stays available.
        assert!(refuse_unsupported("path_purge_item").is_ok());
        assert!(METHODS.contains(&"path_purge_item"));
    }

    #[test]
    fn file_change_is_sent_to_each_subscribed_peer() {
        let (changes, mut first) = broadcast::channel(4);
        let mut second = changes.subscribe();
        notify_files(&changes, vec!["note.md".into()], "modify");
        let body = json!({"kind": "modify", "paths": ["note.md"]});
        assert_eq!(first.try_recv().unwrap(), (FILE_CHANGED, body.clone()));
        assert_eq!(second.try_recv().unwrap(), (FILE_CHANGED, body));
    }
}
