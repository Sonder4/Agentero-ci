use agentero_core::app_handle::AppHandle as CoreAppHandle;
use tauri::Manager;

use crate::core::webview::AppWebview;

use crate::app::android_storage::stage_pdf;
use crate::app::vault_session::VaultHolders;
use crate::core::{error::AppError, fs::resolve_vault};
use crate::features::jobs::{JobCenter, JobState};
use crate::features::paper::catalog::CapsCache;
use crate::features::paper::import::{
    import_local_pdfs, ImportLocalPdfArgs, ImportLocalPdfResult, LocalPdfImportEntry, NoteShellMode,
};

pub(super) async fn import(
    window: &AppWebview,
    app: &tauri::AppHandle,
    mut args: ImportLocalPdfArgs,
    host: &CoreAppHandle,
    cache: &CapsCache,
    note_mode: NoteShellMode,
) -> Result<ImportLocalPdfResult, AppError> {
    let is_document = |path: &str| path.trim().starts_with("content://");
    let has_documents = if args.entries.is_empty() {
        args.file_paths.iter().any(|path| is_document(path))
    } else {
        args.entries
            .iter()
            .any(|entry| is_document(&entry.file_path))
    };
    if !has_documents {
        return import_local_pdfs(args, Some(host), Some(cache), note_mode).await;
    }

    let vault = resolve_vault(&args.vault_path)?.canonicalize()?;
    let vault_key = vault.to_string_lossy();
    let cache_root = app
        .path()
        .app_cache_dir()
        .map_err(|_| AppError::domain("pdf_stage_failed", "Could not locate the import cache"))?;
    if args.entries.is_empty() {
        args.entries = std::mem::take(&mut args.file_paths)
            .into_iter()
            .map(|file_path| LocalPdfImportEntry {
                file_path,
                title: None,
                authors: None,
                year: None,
                doi: None,
                arxiv_id: None,
                extra: None,
            })
            .collect();
    }
    let mut staged = Vec::new();
    let mut errors = Vec::new();
    let mut documents = std::collections::HashSet::new();
    for (index, mut entry) in std::mem::take(&mut args.entries).into_iter().enumerate() {
        validate_scope(window, &vault_key, args.task_id.as_deref()).await?;
        let source = entry.file_path.trim();
        if is_document(source) {
            if !documents.insert(source.to_owned()) {
                continue;
            }
            let dir = tempfile::Builder::new()
                .prefix("pdf-import-")
                .tempdir_in(&cache_root)?;
            let stage_result = {
                let transfer = stage_pdf(app, source, dir.path());
                tokio::pin!(transfer);
                loop {
                    tokio::select! {
                        result = &mut transfer => break result,
                        () = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                            if let Err(error) = validate_scope(window, &vault_key, args.task_id.as_deref()).await {
                                // Keep the directory alive until the native stream closes.
                                let _ = tokio::fs::write(dir.path().join(".cancelled"), []).await;
                                let _ = transfer.await;
                                return Err(error);
                            }
                        }
                    }
                }
            };
            match stage_result {
                Ok(name) => {
                    entry.file_path = dir.path().join(name).to_string_lossy().into_owned();
                    staged.push(dir);
                }
                Err(error) => {
                    errors.push(format!("PDF {}: {}", index + 1, error));
                    continue;
                }
            }
        }
        args.entries.push(entry);
    }
    validate_scope(window, &vault_key, args.task_id.as_deref()).await?;
    // Failed entries must not fall back to the original URI list.
    args.file_paths.clear();
    if args.entries.is_empty() {
        return Err(AppError::domain("pdf_stage_failed", errors.join("; ")));
    }
    // The cache guards outlive all file reads in the shared import pipeline.
    let mut result = import_local_pdfs(args, Some(host), Some(cache), note_mode).await?;
    errors.append(&mut result.errors);
    result.errors = errors;
    drop(staged);
    Ok(result)
}

async fn validate_scope(
    window: &AppWebview,
    vault_key: &str,
    task_id: Option<&str>,
) -> Result<(), AppError> {
    if let Some(task_id) = task_id {
        let jobs = window.state::<JobCenter>();
        if !jobs
            .snapshot(task_id)
            .await
            .is_some_and(|job| job.state == JobState::Running && job.vault_path == vault_key)
        {
            return Err(AppError::domain(
                "pdf_import_cancelled",
                "PDF import was cancelled",
            ));
        }
    }
    if !window
        .state::<VaultHolders>()
        .holds(vault_key, window.label())
    {
        return Err(AppError::domain(
            "vault_changed",
            "The active Vault changed",
        ));
    }
    Ok(())
}
