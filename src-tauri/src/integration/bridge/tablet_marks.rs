use super::{invalid_path, resolve_relative};
use crate::core::error::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_STORE_BYTES: usize = 8 * 1024 * 1024;
const MAX_OBJECT_BYTES: usize = 256 * 1024;
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
static WRITES: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    Annotation,
    Ink,
    Selection,
}

impl Kind {
    fn filename(self) -> &'static str {
        match self {
            Self::Annotation => "annotations.json",
            Self::Ink => "tablet-ink.json",
            Self::Selection => unreachable!("selection marks use individual files"),
        }
    }

    fn id(self, object: &Value) -> Option<&str> {
        match self {
            Self::Annotation => object.get("annotation")?.get("id")?.as_str(),
            Self::Ink | Self::Selection => object.get("id")?.as_str(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    paper_path: String,
    kind: Kind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListArgs {
    #[serde(flatten)]
    selection: Selection,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
    collection_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetArgs {
    #[serde(flatten)]
    selection: Selection,
    id: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Action {
    Upsert { object: Value },
    Remove,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ApplyArgs {
    #[serde(flatten)]
    target: GetArgs,
    base_sha256: Option<String>,
    #[serde(flatten)]
    action: Action,
}

#[derive(Serialize)]
struct MarkObject<'a> {
    id: &'a str,
    sha256: String,
    object: &'a Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ApplyResult {
    pub(super) paper_path: String,
    pub(super) kind: Kind,
    pub(super) id: String,
    status: &'static str,
    pub(super) changed: bool,
    sha256: Option<String>,
    object: Option<Value>,
}

struct Store {
    paper_path: String,
    canonical: PathBuf,
    data: Vec<Value>,
    revision: String,
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_store(path: &Path) -> Result<Option<Vec<u8>>, AppError> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take((MAX_STORE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STORE_BYTES {
        return Err(AppError::domain(
            "bridge_marks_too_large",
            "Mark collection exceeds 8 MiB",
        ));
    }
    Ok(Some(bytes))
}

fn paper_path(root: &Path, selection: &Selection) -> Result<String, AppError> {
    let (paper, paper_path) = resolve_relative(root, &selection.paper_path, false)?;
    if !paper.is_dir() || !paper_path.starts_with("papers/") {
        return Err(invalid_path());
    }
    Ok(paper_path)
}

fn load(root: &Path, selection: &Selection) -> Result<Store, AppError> {
    let paper_path = paper_path(root, selection)?;
    if matches!(selection.kind, Kind::Selection) {
        let (dir, _) = resolve_relative(root, &format!("{paper_path}/marks"), true)?;
        let mut data = Vec::new();
        let mut total = 0;
        if dir.try_exists()? {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                    continue;
                };
                if !entry.file_type()?.is_file() || !valid_selection_id(id) {
                    continue;
                }
                if let Some(object) = read_selection(&entry.path(), &paper_path, id, &mut total)? {
                    data.push(object);
                }
            }
        }
        data.sort_by(|a, b| selection.kind.id(a).cmp(&selection.kind.id(b)));
        let revision = digest(&serde_json::to_vec(&data)?);
        return Ok(Store {
            paper_path,
            canonical: dir,
            data,
            revision,
        });
    }
    let name = selection.kind.filename();
    let (canonical, _) = resolve_relative(root, &format!("{paper_path}/marks/{name}"), true)?;
    let bytes = match read_store(&canonical)? {
        Some(bytes) => bytes,
        None => {
            let (legacy, _) = resolve_relative(root, &format!("{paper_path}/{name}"), true)?;
            read_store(&legacy)?.unwrap_or_else(|| b"[]".to_vec())
        }
    };
    Ok(Store {
        paper_path,
        canonical,
        data: serde_json::from_slice(&bytes)?,
        revision: digest(&bytes),
    })
}

fn valid_selection_id(id: &str) -> bool {
    !id.contains(['/', '\\'])
        && !["annotations", "tablet-ink"]
            .iter()
            .any(|name| id.eq_ignore_ascii_case(name))
        && super::visible_relative(id).is_ok()
        && id.len() <= 180
}

fn selection_path(root: &Path, paper: &str, id: &str) -> Result<PathBuf, AppError> {
    if !valid_selection_id(id) {
        return Err(invalid_path());
    }
    resolve_relative(root, &format!("{paper}/marks/{id}.json"), true).map(|(path, _)| path)
}

fn selection_kind(value: &Value) -> bool {
    matches!(
        value.get("kind").and_then(Value::as_str),
        Some("ask" | "translate" | "visual" | "agent-trace" | "highlight")
    )
}

fn read_selection(
    path: &Path,
    paper: &str,
    id: &str,
    total: &mut usize,
) -> Result<Option<Value>, AppError> {
    let Some(bytes) = read_store(path)? else {
        return Ok(None);
    };
    *total += bytes.len();
    if *total > MAX_STORE_BYTES {
        return Err(AppError::domain(
            "bridge_marks_too_large",
            "Mark collection exceeds 8 MiB",
        ));
    }
    let mut object: Value = serde_json::from_slice(&bytes)?;
    if !selection_kind(&object) {
        return Ok(None);
    }
    if Kind::Selection.id(&object) != Some(id) {
        return Err(AppError::domain(
            "bridge_invalid_params",
            "Selection mark ID does not match its file",
        ));
    }
    object["paperPath"] = json!(paper);
    Ok(Some(object))
}

fn versioned(kind: Kind, object: &Value) -> Result<Option<MarkObject<'_>>, AppError> {
    let Some(id) = kind.id(object).filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(MarkObject {
        id,
        sha256: digest(&serde_json::to_vec(object)?),
        object,
    }))
}

pub(super) fn list(root: &Path, args: ListArgs) -> Result<Value, AppError> {
    let store = load(root, &args.selection)?;
    if args
        .collection_sha256
        .as_ref()
        .is_some_and(|base| base != &store.revision)
    {
        return Err(AppError::domain(
            "bridge_marks_changed",
            "Mark collection changed; restart listing",
        ));
    }
    let limit = args.limit.unwrap_or(64).clamp(1, 256);
    let mut entries = Vec::new();
    let mut total = 0;
    let mut next_offset = None;
    for (index, item) in store.data.iter().enumerate().skip(args.offset) {
        let Some(entry) = versioned(args.selection.kind, item)? else {
            continue;
        };
        let size = serde_json::to_vec(&entry)?.len();
        if size > MAX_PAGE_BYTES {
            return Err(AppError::domain(
                "bridge_marks_too_large",
                "A mark is too large to transfer",
            ));
        }
        if entries.len() == limit || total + size > MAX_PAGE_BYTES {
            next_offset = Some(index);
            break;
        }
        total += size;
        entries.push(entry);
    }
    Ok(json!({"items": entries, "collectionSha256": store.revision, "nextOffset": next_offset}))
}

pub(super) fn get(root: &Path, args: GetArgs) -> Result<Value, AppError> {
    let item = if matches!(args.selection.kind, Kind::Selection) {
        let paper = paper_path(root, &args.selection)?;
        let path = selection_path(root, &paper, &args.id)?;
        read_selection(&path, &paper, &args.id, &mut 0)?
    } else {
        load(root, &args.selection)?
            .data
            .into_iter()
            .find(|item| args.selection.kind.id(item) == Some(args.id.as_str()))
    };
    let object = item
        .as_ref()
        .map(|item| versioned(args.selection.kind, item))
        .transpose()?
        .flatten();
    if serde_json::to_vec(&object)?.len() > MAX_PAGE_BYTES {
        return Err(AppError::domain(
            "bridge_marks_too_large",
            "A mark is too large to transfer",
        ));
    }
    Ok(serde_json::to_value(object)?)
}

pub(super) fn apply(root: &Path, args: ApplyArgs) -> Result<ApplyResult, AppError> {
    let GetArgs { selection, id } = args.target;
    if id.trim().is_empty()
        || id.len() > 256
        || args
            .base_sha256
            .as_ref()
            .is_some_and(|sha| sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(AppError::domain(
            "bridge_invalid_params",
            "Invalid mark ID or version",
        ));
    }
    let mut desired = match args.action {
        Action::Upsert { object } => {
            if selection.kind.id(&object) != Some(&id) {
                return Err(AppError::domain(
                    "bridge_invalid_params",
                    "Object ID must match the mark ID",
                ));
            }
            if serde_json::to_vec(&object)?.len() > MAX_OBJECT_BYTES {
                return Err(AppError::domain(
                    "bridge_marks_too_large",
                    "A mark write exceeds 256 KiB",
                ));
            }
            Some(object)
        }
        Action::Remove => None,
    };
    let _guard = WRITES.lock().unwrap_or_else(|error| error.into_inner());
    if matches!(selection.kind, Kind::Selection) {
        let paper = paper_path(root, &selection)?;
        return apply_selection(root, paper, id, args.base_sha256, desired.take());
    }
    let mut store = load(root, &selection)?;
    let existing = store
        .data
        .iter()
        .position(|item| selection.kind.id(item) == Some(id.as_str()));
    let previous = existing.map(|index| &store.data[index]);
    let previous_sha = previous
        .map(serde_json::to_vec)
        .transpose()?
        .as_deref()
        .map(digest);
    let changed = previous != desired.as_ref();
    if changed && previous_sha != args.base_sha256.map(|sha| sha.to_ascii_lowercase()) {
        return Ok(ApplyResult {
            paper_path: store.paper_path,
            kind: selection.kind,
            id,
            status: "conflict",
            changed: false,
            sha256: previous_sha,
            object: previous.cloned(),
        });
    }
    if changed {
        match (existing, &desired) {
            (Some(index), Some(object)) => store.data[index] = object.clone(),
            (None, Some(object)) => store.data.push(object.clone()),
            (_, None) => store
                .data
                .retain(|item| selection.kind.id(item) != Some(id.as_str())),
        }
        let mut bytes = serde_json::to_vec_pretty(&store.data)?;
        bytes.push(b'\n');
        if bytes.len() > MAX_STORE_BYTES {
            return Err(AppError::domain(
                "bridge_marks_too_large",
                "Mark collection exceeds 8 MiB",
            ));
        }
        if load(root, &selection)?.revision != store.revision {
            return Err(AppError::domain(
                "bridge_marks_changed",
                "Mark collection changed; reload before retrying",
            ));
        }
        fs::create_dir_all(store.canonical.parent().ok_or_else(invalid_path)?)?;
        crate::core::fs::atomic_write(&store.canonical, &bytes)?;
    }
    let sha256 = desired
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()?
        .as_deref()
        .map(digest);
    Ok(ApplyResult {
        paper_path: store.paper_path,
        kind: selection.kind,
        id,
        status: "applied",
        changed,
        sha256,
        object: desired,
    })
}

fn apply_selection(
    root: &Path,
    paper: String,
    id: String,
    base: Option<String>,
    mut desired: Option<Value>,
) -> Result<ApplyResult, AppError> {
    let path = selection_path(root, &paper, &id)?;
    if let Some(object) = &mut desired {
        if !selection_kind(object) {
            return Err(AppError::domain(
                "bridge_invalid_params",
                "Unknown selection mark kind",
            ));
        }
        if let Some(image) = object.get("image").and_then(|image| image.get("path")) {
            let asset = image
                .as_str()
                .and_then(|asset| asset.strip_prefix("assets/"));
            if !asset.is_some_and(|name| {
                !name.contains(['/', '\\']) && super::visible_relative(name).is_ok()
            }) {
                return Err(invalid_path());
            }
        }
        object["paperPath"] = json!(paper);
    }
    let previous = read_selection(&path, &paper, &id, &mut 0)?;
    let changed = previous != desired;
    let revision = |object: &Value| serde_json::to_vec(object).map(|bytes| digest(&bytes));
    let previous_sha = previous.as_ref().map(revision).transpose()?;
    let result = |status, changed, sha256, object| ApplyResult {
        paper_path: paper.clone(),
        kind: Kind::Selection,
        id: id.clone(),
        status,
        changed,
        sha256,
        object,
    };
    if changed && previous_sha != base.map(|sha| sha.to_ascii_lowercase()) {
        return Ok(result("conflict", false, previous_sha, previous));
    }
    if changed {
        if let Some(object) = &desired {
            let mut on_disk = object.clone();
            on_disk["paperPath"] = json!(root.join(&paper));
            let mut body = serde_json::to_vec_pretty(&on_disk)?;
            body.push(b'\n');
            fs::create_dir_all(path.parent().ok_or_else(invalid_path)?)?;
            // An unrelated format at the same ID must not be overwritten.
            if previous.is_none() && path.try_exists()? {
                return Err(AppError::domain(
                    "bridge_marks_changed",
                    "A file already occupies the mark ID",
                ));
            }
            crate::core::fs::atomic_write(&path, &body)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    let sha256 = desired.as_ref().map(revision).transpose()?;
    Ok(result("applied", changed, sha256, desired))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_marks_round_trip_and_refuse_stale_or_escaping_ids() {
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        let marks = root.join("papers/demo/marks");
        fs::create_dir_all(&marks).unwrap();
        fs::write(marks.join("annotations.json"), "[]").unwrap();
        let execute = |id: &str, action: &str, object: Value, base: Option<String>| {
            let value = json!({
                "paperPath":"papers/demo", "kind":"selection", "id":id,
                "action":action, "object":object, "baseSha256":base,
            });
            apply(root, serde_json::from_value(value).unwrap())
        };
        for kind in ["ask", "translate", "visual", "agent-trace"] {
            let object = json!({"id":kind, "kind":kind, "paperPath":"papers/demo"});
            assert!(execute(kind, "upsert", object, None).unwrap().changed);
        }
        assert_eq!(
            get(
                root,
                serde_json::from_value(
                    json!({"paperPath":"papers/demo", "kind":"selection", "id":"ask"})
                )
                .unwrap()
            )
            .unwrap()["object"],
            json!({"id":"ask", "kind":"ask", "paperPath":"papers/demo"})
        );
        let stale = execute("ask", "remove", Value::Null, None).unwrap();
        assert_eq!(stale.status, "conflict");
        assert!(!stale.changed);
        let list = list(
            root,
            serde_json::from_value(json!({"paperPath":"papers/demo", "kind":"selection"})).unwrap(),
        )
        .unwrap();
        assert_eq!(list["items"].as_array().unwrap().len(), 4);
        assert!(execute("../catalog", "remove", Value::Null, None).is_err());
        assert!(execute("annotations", "remove", Value::Null, None).is_err());
        assert_eq!(
            fs::read_to_string(marks.join("annotations.json")).unwrap(),
            "[]"
        );
    }

    #[test]
    fn legacy_ink_is_preserved_and_object_changes_are_conditional() {
        let root = tempfile::tempdir().unwrap();
        let paper = root.path().join("papers/example");
        fs::create_dir_all(&paper).unwrap();
        let legacy = paper.join("tablet-ink.json");
        fs::write(&legacy, r#"[{"id":"a","page":1}]"#).unwrap();
        let call =
            |id, base_sha256, object| {
                apply(root.path(), serde_json::from_value(json!({
            "paperPath":"papers/example", "kind":"ink", "id":id, "baseSha256":base_sha256,
            "action":"upsert", "object":object,
        })).unwrap()).unwrap()
            };
        let a = call("a", None, json!({"id":"a","page":2}));
        assert_eq!(a.status, "conflict");
        assert!(!paper.join("marks").exists());
        let b = call("b", None, json!({"id":"b","page":1}));
        assert!(b.changed);
        let a = call("a", a.sha256, json!({"id":"a","page":2}));
        assert!(a.changed);
        assert!(!call("b", None, json!({"id":"b","page":1})).changed);
        let canonical: Value =
            serde_json::from_slice(&fs::read(paper.join("marks/tablet-ink.json")).unwrap())
                .unwrap();
        assert_eq!(canonical, json!([{"id":"a","page":2},{"id":"b","page":1}]));
        assert_eq!(
            fs::read_to_string(legacy).unwrap(),
            r#"[{"id":"a","page":1}]"#
        );
    }
}
