use super::{
    api_data, invalid_path, json_data, notify_files, resolve_relative, visible_relative, Changes,
};
use crate::core::error::AppError;
use crate::features::compile::tools;
use crate::features::jobs::{emit_job_changed, JobCenter};
use crate::features::paper::{
    catalog::{papers, CapsCache},
    import,
};
use crate::features::vault::trash as recycle;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const MAX_PDF_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ImportArgs {
    file_name: String,
    content_base64: String,
    parent_dir: Option<String>,
}

fn decode_pdf(encoded: &str) -> Result<Vec<u8>, AppError> {
    let too_large = || {
        AppError::domain(
            "bridge_import_too_large",
            "PDF uploads are limited to 8 MiB",
        )
    };
    if encoded.len() > MAX_PDF_BYTES.div_ceil(3) * 4 {
        return Err(too_large());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| {
        AppError::domain(
            "bridge_invalid_params",
            "Expected standard Base64 PDF bytes",
        )
    })?;
    if bytes.len() > MAX_PDF_BYTES {
        return Err(too_large());
    }
    if !bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|part| part == b"%PDF-")
    {
        return Err(AppError::domain(
            "bridge_invalid_pdf",
            "Uploaded data is not a PDF",
        ));
    }
    Ok(bytes)
}

pub(super) async fn import_pdf(
    app: &AppHandle,
    root: &Path,
    args: ImportArgs,
    changes: &Changes,
) -> Result<Value, AppError> {
    let filename = visible_relative(&args.file_name)?;
    if filename.contains('/')
        || filename.len() > 180
        || !Path::new(&filename)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err(AppError::domain(
            "bridge_invalid_params",
            "Expected an original PDF filename",
        ));
    }
    let parent = args.parent_dir.as_deref().unwrap_or("papers");
    let (_, parent_dir) = resolve_relative(root, parent, true)?;
    let parent_dir = import::normalize_parent_dir(&parent_dir)?;
    let bytes = decode_pdf(&args.content_base64)?;
    let temp = tempfile::tempdir()?;
    let source = temp.path().join(filename);
    fs::write(&source, bytes)?;
    let host = crate::features::host_hooks::wrap(app);
    let imported = import::import_local_pdfs(
        import::ImportLocalPdfArgs {
            vault_path: root.to_string_lossy().into_owned(),
            parent_dir,
            file_paths: vec![source.to_string_lossy().into_owned()],
            entries: vec![],
            task_id: None,
            recognize_sync: false,
            translator_base_url: None,
        },
        Some(&host),
        Some(app.state::<CapsCache>().inner()),
        import::note_mode_from_app(app),
    )
    .await
    .map_err(|error| {
        log::warn!("Bridge PDF import: {error}");
        AppError::domain("bridge_import_failed", "Host could not import the PDF")
    })?;
    let mut papers = Vec::new();
    let mut changed = Vec::new();
    for paper in imported.papers {
        crate::features::host_hooks::enqueue_preparation_plan(app, root, &paper.preparation);
        changed.push(paper.path.clone());
        papers.push(json!({
            "id": paper.id, "path": paper.path, "title": paper.title, "pdf": paper.pdf,
            "tex": paper.tex, "paperMd": paper.paper_md, "status": paper.status,
            "recognizePending": paper.recognize_pending,
        }));
    }
    notify_files(changes, changed, "create");
    Ok(json!({"papers": papers}))
}

fn check_trash_root(root: &Path) -> Result<PathBuf, AppError> {
    let root = root.canonicalize()?;
    let trash = root.join(recycle::TRASH_REL);
    for path in [root.join(".agentero"), trash.clone()] {
        match path.symlink_metadata() {
            Ok(meta)
                if meta.file_type().is_symlink()
                    || !meta.is_dir()
                    || path.canonicalize()? != path =>
            {
                return Err(invalid_path());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(trash)
}

#[derive(Deserialize)]
pub(super) struct UpdateMeta {
    path: String,
    patch: papers::PaperMetaPatch,
    tags: Option<Vec<papers::PaperTag>>,
}

pub(super) fn update_meta(
    root: &Path,
    args: UpdateMeta,
    changes: &Changes,
) -> Result<Value, AppError> {
    let (folder, relative) = resolve_relative(root, &args.path, false)?;
    if !folder.is_dir() || !relative.starts_with("papers/") {
        return Err(invalid_path());
    }
    resolve_relative(root, &format!("{relative}/NOTES.md"), true)?;
    resolve_relative(root, &format!("{relative}/metadata.json"), true)?;
    resolve_relative(root, &format!("{relative}/metadata.json"), true)?;
    let paper = papers::update_meta_with_tags(root, &relative, &args.patch, args.tags.as_deref())?;
    notify_files(changes, vec![relative], "modify");
    json_data(paper)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PurgeItem {
    batch_id: String,
    stored: String,
    confirm: Option<String>,
}

fn confirm_purge(given: Option<&str>, expected: &str) -> Result<(), AppError> {
    if given != Some(expected) {
        return Err(AppError::domain(
            "trash_confirmation_required",
            "Confirm permanent recycle-bin deletion",
        ));
    }
    Ok(())
}

fn trash_child(base: &Path, raw: &str) -> Result<PathBuf, AppError> {
    let relative = visible_relative(raw)?;
    if relative.contains('/') {
        return Err(invalid_path());
    }
    let target = base.join(relative);
    if target.symlink_metadata()?.file_type().is_symlink() || target.canonicalize()? != target {
        return Err(invalid_path());
    }
    Ok(target)
}

pub(super) fn purge_item(
    root: &Path,
    args: PurgeItem,
    changes: &Changes,
) -> Result<Value, AppError> {
    confirm_purge(args.confirm.as_deref(), "purge-item")?;
    let trash = check_trash_root(root)?;
    recycle::validate_batch_id(&args.batch_id)?;
    let batch = trash_child(&trash, &args.batch_id)?;
    let manifest = trash_child(&batch, "manifest.json")?;
    let target = trash_child(&batch, &args.stored)?;
    if !batch.is_dir() || !manifest.is_file() || target == manifest {
        return Err(invalid_path());
    }
    recycle::purge_item(root, &args.batch_id, &args.stored)?;
    notify_files(changes, vec![recycle::TRASH_REL.to_owned()], "modify");
    Ok(Value::Null)
}

pub(super) fn list_trash(root: &Path) -> Result<Value, AppError> {
    check_trash_root(root)?;
    let mut entries = recycle::list_trash(root)?;
    entries.retain(|entry| visible_relative(&entry.rel).is_ok());
    json_data(entries)
}

#[derive(Deserialize)]
pub(super) struct TrashArgs {
    rels: Vec<String>,
}

pub(super) async fn trash(
    app: &AppHandle,
    root: &Path,
    args: TrashArgs,
    changes: &Changes,
) -> Result<Value, AppError> {
    check_trash_root(root)?;
    if args.rels.is_empty() || args.rels.len() > 256 {
        return Err(AppError::domain(
            "bridge_invalid_params",
            "Expected 1 to 256 Vault paths",
        ));
    }
    let rels: Vec<_> = args
        .rels
        .into_iter()
        .map(|path| resolve_relative(root, &path, true).map(|(_, rel)| rel))
        .collect::<Result<_, _>>()?;
    let work_root = root.to_path_buf();
    let result =
        tauri::async_runtime::spawn_blocking(move || recycle::trash_paths(&work_root, &rels))
            .await
            .map_err(|error| AppError::message(error.to_string()))??;
    let center = app.state::<JobCenter>();
    let mut cancelled = false;
    for rel in &result.rels {
        for job in center.cancel_for_paper(root, rel).await {
            cancelled = true;
            emit_job_changed(app, job);
        }
    }
    if cancelled {
        center.drain_and_spawn(app).await;
    }
    notify_files(changes, result.rels.clone(), "remove");
    json_data(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreArgs {
    batch_id: String,
    stored: String,
}

pub(super) async fn restore(
    root: &Path,
    args: RestoreArgs,
    changes: &Changes,
) -> Result<Value, AppError> {
    let trash = check_trash_root(root)?;
    recycle::validate_batch_id(&args.batch_id)?;
    let stored = visible_relative(&args.stored)?;
    if stored.contains('/') {
        return Err(invalid_path());
    }
    let batch = trash_child(&trash, &args.batch_id)?;
    if !batch.is_dir() {
        return Err(AppError::domain(
            "trash_item_not_found",
            "Trash batch does not exist",
        ));
    }
    trash_child(&batch, "manifest.json")?;
    trash_child(&batch, &stored)?;
    let work_root = root.to_path_buf();
    let rel = tauri::async_runtime::spawn_blocking(move || {
        let entry = recycle::list_trash(&work_root)?
            .into_iter()
            .find(|entry| entry.batch_id == args.batch_id && entry.stored == stored)
            .ok_or_else(|| AppError::domain("trash_item_not_found", "Trash item not found"))?;
        resolve_relative(&work_root, &entry.rel, true)?;
        recycle::restore_item(&work_root, &args.batch_id, &stored)
    })
    .await
    .map_err(|error| AppError::message(error.to_string()))??;
    notify_files(changes, vec![rel.clone()], "create");
    Ok(json!({"rel": rel}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncForward {
    pdf_path: String,
    tex_path: String,
    line: u32,
    column: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncBackward {
    pdf_path: String,
    page: u32,
    x: f64,
    y: f64,
}

fn synctex_pdf(root: &Path, raw: &str) -> Result<String, AppError> {
    let (file, rel) = resolve_relative(root, raw, false)?;
    if !file.is_file()
        || !file
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err(invalid_path());
    }
    let stem = rel.rsplit_once('.').ok_or_else(invalid_path)?.0;
    for suffix in [".synctex", ".synctex.gz"] {
        resolve_relative(root, &format!("{stem}{suffix}"), true)?;
    }
    Ok(file.to_string_lossy().into_owned())
}

pub(super) async fn synctex_forward(root: &Path, args: SyncForward) -> Result<Value, AppError> {
    let pdf = synctex_pdf(root, &args.pdf_path)?;
    let (tex, _) = resolve_relative(root, &args.tex_path, false)?;
    if !tex.is_file() {
        return Err(invalid_path());
    }
    let result = tools::latex_synctex_forward(
        pdf,
        tex.to_string_lossy().into_owned(),
        args.line,
        args.column,
    )
    .await;
    json_data(api_data(result, "bridge_synctex_failed")?)
}

pub(super) async fn synctex_backward(root: &Path, args: SyncBackward) -> Result<Value, AppError> {
    let pdf = synctex_pdf(root, &args.pdf_path)?;
    let source = tools::latex_synctex_backward(pdf, args.page, args.x, args.y).await;
    let Some(mut source) = api_data(source, "bridge_synctex_failed")? else {
        return Ok(Value::Null);
    };
    let relative = crate::core::fs::vault_relative(root, &source.path).ok_or_else(invalid_path)?;
    let (_, relative) = resolve_relative(root, &relative, false)?;
    source.path = relative;
    json_data(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_rpc_reuses_catalog_patch_and_notifies_with_relative_path() {
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        fs::create_dir_all(root.join("papers/demo")).unwrap();
        let mut paper = papers::PaperRecord::local_pdf("demo".into(), "Before".into());
        paper.path = "papers/demo".into();
        papers::upsert_paper(root, &paper).unwrap();
        let (changes, mut events) = tokio::sync::broadcast::channel(4);
        let args = serde_json::from_value(json!({
            "path":"papers/demo", "patch":{"title":"After", "authors":["A"], "date":"2026"},
            "tags":[{"name":"Reading"}],
        }))
        .unwrap();
        update_meta(root, args, &changes).unwrap();
        let updated = papers::get_by_path(root, "papers/demo").unwrap().unwrap();
        assert_eq!(updated.title, "After");
        assert_eq!(updated.authors, ["A"]);
        assert_eq!(updated.year, Some(2026));
        assert_eq!(updated.tags[0].name, "Reading");
        assert_eq!(
            events.try_recv().unwrap().1["paths"],
            json!(["papers/demo"])
        );
    }

    fn trash_fixture(root: &Path) -> recycle::TrashEntry {
        fs::write(root.join("note.md"), "recycled").unwrap();
        fs::write(root.join("keep.md"), "keep").unwrap();
        recycle::trash_paths(root, &["note.md".into()]).unwrap();
        recycle::list_trash(root).unwrap().pop().unwrap()
    }

    #[test]
    fn permanent_item_delete_requires_confirmation_and_rejects_vault_escape() {
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        let item = trash_fixture(root);
        let (changes, mut events) = tokio::sync::broadcast::channel(4);
        let purge = |batch: &str, stored: &str, confirm: Option<&str>| {
            purge_item(
                root,
                PurgeItem {
                    batch_id: batch.into(),
                    stored: stored.into(),
                    confirm: confirm.map(str::to_owned),
                },
                &changes,
            )
        };
        assert_eq!(
            purge(&item.batch_id, &item.stored, None)
                .unwrap_err()
                .code(),
            "trash_confirmation_required"
        );
        for (batch, stored) in [
            (".", "."),
            ("..", &item.stored),
            (&item.batch_id, "../outside"),
            (&item.batch_id, "manifest.json"),
        ] {
            assert!(purge(batch, stored, Some("purge-item")).is_err());
        }
        assert_eq!(recycle::list_trash(root).unwrap().len(), 1);
        purge(&item.batch_id, &item.stored, Some("purge-item")).unwrap();
        assert!(recycle::list_trash(root).unwrap().is_empty());
        assert_eq!(fs::read_to_string(root.join("keep.md")).unwrap(), "keep");
        assert_eq!(
            events.try_recv().unwrap().1["paths"],
            json!([recycle::TRASH_REL])
        );
    }

    #[test]
    fn pdf_upload_rejects_non_pdf() {
        assert_eq!(
            decode_pdf(&STANDARD.encode(b"a text file"))
                .unwrap_err()
                .code(),
            "bridge_invalid_pdf"
        );
        assert!(decode_pdf(&STANDARD.encode(b"%PDF-1.7\n")).is_ok());
    }
}
