use super::{editable_path, invalid_path, notify_files, resolve_relative, Changes, FILE_CHANGED};
use crate::core::error::AppError;
use crate::features::vault::rename::{commands, WikiIndexState};
use crate::features::writing::remote::{write_versioned_bytes, WriteOutcome};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, path::Path};
use tauri::{AppHandle, Manager};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SaveBytes {
    path: String,
    #[serde(rename = "bytesBase64", alias = "bytesB64")]
    bytes_b64: String,
    expected_version: Option<String>,
}

pub(super) fn write(root: &Path, args: SaveBytes, changes: &Changes) -> Result<Value, AppError> {
    const MAX: usize = 8 * 1024 * 1024;
    let relative = super::visible_relative(&args.path)?;
    let (file, relative) = if let Some((paper, asset)) = relative.rsplit_once("/marks/assets/") {
        if asset.contains('/')
            || !["png", "jpg", "jpeg", "webp"].iter().any(|ext| {
                Path::new(asset)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case(ext))
            })
        {
            return Err(invalid_path());
        }
        let (paper_dir, _) = resolve_relative(root, paper, false)?;
        if !paper.starts_with("papers/") || !paper_dir.is_dir() {
            return Err(invalid_path());
        }
        resolve_relative(root, &relative, true)?
    } else {
        editable_path(root, &relative, true)?
    };
    if args.bytes_b64.len() > MAX.div_ceil(3) * 4 {
        return Err(AppError::domain(
            "bridge_file_too_large",
            "Binary writes are limited to 8 MiB",
        ));
    }
    let bytes = STANDARD
        .decode(args.bytes_b64)
        .map_err(|_| AppError::domain("bridge_invalid_params", "Expected standard Base64 bytes"))?;
    if args.expected_version.is_none() && relative.contains("/marks/assets/") {
        fs::create_dir_all(file.parent().ok_or_else(invalid_path)?)?;
    }
    let WriteOutcome::Written { path, sha256, .. } = write_versioned_bytes(
        &file,
        relative,
        &bytes,
        args.expected_version.as_deref(),
        None,
    )?
    else {
        return Err(super::write_conflict());
    };
    notify_files(
        changes,
        vec![path],
        if args.expected_version.is_some() {
            "modify"
        } else {
            "create"
        },
    );
    Ok(json!({"version": sha256}))
}

pub(super) fn mkdir(root: &Path, raw: &str, changes: &Changes) -> Result<Value, AppError> {
    let (dir, relative) = editable_path(root, raw, true)?;
    if !dir.is_dir() {
        fs::create_dir(&dir)?;
        notify_files(changes, vec![relative.clone()], "create");
    }
    Ok(json!({"path": relative}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MoveArgs {
    from_rel: String,
    to_rel: String,
    #[serde(default)]
    dirty_paths: Vec<String>,
}

fn move_args(root: &Path, args: MoveArgs) -> Result<commands::WikiMoveArgs, AppError> {
    let (from, from_rel) = editable_path(root, &args.from_rel, false)?;
    let (to, to_rel) = editable_path(root, &args.to_rel, true)?;
    if from_rel.eq_ignore_ascii_case("papers")
        || to_rel.eq_ignore_ascii_case("papers")
        || to.starts_with(&from)
        || to.try_exists()?
    {
        return Err(invalid_path());
    }
    let dirty_paths = args
        .dirty_paths
        .iter()
        .map(|path| super::visible_relative(path))
        .collect::<Result<_, _>>()?;
    Ok(commands::WikiMoveArgs {
        vault_path: root.to_string_lossy().into_owned(),
        from_rel,
        to_rel,
        dirty_paths,
    })
}

pub(super) async fn move_file(
    app: &AppHandle,
    root: &Path,
    args: MoveArgs,
    changes: &Changes,
) -> Result<Value, AppError> {
    let args = move_args(root, args)?;
    let from = args.from_rel.clone();
    let to = args.to_rel.clone();
    let result = commands::wiki_move(args, app.state::<WikiIndexState>())
        .await
        .map_err(|_| {
            AppError::domain("bridge_move_failed", "Host could not move the Vault path")
        })?;
    let result = super::api_data(result, "bridge_move_failed")?;
    let _ = changes.send((
        FILE_CHANGED,
        json!({"paths":[from, to], "kind":"other", "rename":{"from":from,"to":to}}),
    ));
    notify_files(changes, result.updated_sources.clone(), "modify");
    super::json_data(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_write_checks_disk_hash_and_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let (changes, mut events) = tokio::sync::broadcast::channel(4);
        let save = |path: &str, version: Option<String>, bytes: &[u8]| {
            write(
                root.path(),
                SaveBytes {
                    path: path.into(),
                    bytes_b64: STANDARD.encode(bytes),
                    expected_version: version,
                },
                &changes,
            )
        };
        let first = save("asset.png", None, &[255, 0]).unwrap();
        let version = first["version"].as_str().unwrap().to_owned();
        assert_eq!(
            events.try_recv().unwrap().1,
            json!({"paths":["asset.png"], "kind":"create"})
        );
        fs::create_dir_all(root.path().join("papers/demo")).unwrap();
        save("papers/demo/marks/assets/trace.png", None, &[1, 2, 3]).unwrap();
        assert_eq!(
            fs::read(root.path().join("papers/demo/marks/assets/trace.png")).unwrap(),
            [1, 2, 3]
        );
        let _ = events.try_recv().unwrap();
        fs::write(root.path().join("asset.png"), [1, 2]).unwrap();
        assert_eq!(
            save("asset.png", Some(version), &[3]).unwrap_err().code(),
            "vault_write_conflict"
        );
        assert_eq!(fs::read(root.path().join("asset.png")).unwrap(), [1, 2]);
        assert!(save("../asset.png", None, &[0]).is_err());
    }

    #[test]
    fn mkdir_is_idempotent_and_confined_to_vault() {
        let root = tempfile::tempdir().unwrap();
        let (changes, mut events) = tokio::sync::broadcast::channel(4);
        let first = mkdir(root.path(), "notes", &changes).unwrap();
        assert_eq!(mkdir(root.path(), "notes", &changes).unwrap(), first);
        assert!(root.path().join("notes").is_dir());
        assert!(mkdir(root.path(), "../outside", &changes).is_err());
        assert_eq!(events.try_recv().unwrap().1["paths"], json!(["notes"]));
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn move_validates_both_paths_before_the_wiki_transaction() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("from.md"), "from").unwrap();
        fs::write(root.path().join("existing.md"), "existing").unwrap();
        let plan = |to: &str| {
            move_args(
                root.path(),
                MoveArgs {
                    from_rel: "from.md".into(),
                    to_rel: to.into(),
                    dirty_paths: vec![],
                },
            )
        };
        assert_eq!(plan("new.md").unwrap().to_rel, "new.md");
        assert!(plan("../other.md").is_err());
        assert!(plan("existing.md").is_err());
        assert!(root.path().join("from.md").is_file());
    }
}
