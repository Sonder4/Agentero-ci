//! Diagnostic ZIP export. Capture only the bounded, redacted log view and
//! explicitly selected settings; never serialize the full settings store.

use super::query;
use crate::core::blocking::run_blocking;
use crate::core::error::{map_err, ApiResult, AppError};
use crate::features::system::settings::{AppSettings, AppSettingsStore};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use tauri::{AppHandle, Manager};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MAX_LOG_ROWS: usize = 800;
const MAX_DRAFT_BYTES: usize = 24_000;

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsPreview {
    version: String,
    platform: String,
    architecture: String,
    recent_error_count: u32,
    error_groups: Vec<DiagnosticErrorGroup>,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticErrorGroup {
    operation: String,
    count: u32,
}

#[derive(Deserialize, specta::Type)]
pub struct DiagnosticDraft {
    title: String,
    body: String,
}

fn read_snapshot(dir: &Path) -> io::Result<(Vec<query::Row>, Vec<query::Row>)> {
    let canonical = match dir.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new()))
        }
        Err(error) => return Err(error),
    };
    let mut logs = query::read_logs(&canonical)?;
    logs.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
    logs.truncate(MAX_LOG_ROWS);
    let mut timeline = match query::read_timeline(&canonical) {
        Ok(rows) => rows,
        // A damaged timeline should not prevent exporting the remaining logs.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Other
            ) =>
        {
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    timeline.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
    Ok((logs, timeline))
}

fn preview(timeline: &[query::Row]) -> DiagnosticsPreview {
    let mut groups = BTreeMap::<&str, u32>::new();
    for entry in timeline {
        *groups
            .entry(entry.operation.as_deref().unwrap_or(&entry.source))
            .or_default() += 1;
    }
    let mut groups = groups.into_iter().collect::<Vec<_>>();
    groups.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    DiagnosticsPreview {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        platform: std::env::consts::OS.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        recent_error_count: timeline.len() as u32,
        error_groups: groups
            .into_iter()
            .take(8)
            .map(|(operation, count)| DiagnosticErrorGroup {
                operation: operation.to_owned(),
                count,
            })
            .collect(),
    }
}

fn settings_snapshot(settings: &AppSettings) -> serde_json::Value {
    json!({
        "updateChannel": settings.update_channel,
        "updateAutomatically": settings.update_automatically,
        "networkProxyEnabled": settings.network_proxy_enabled,
        "connectorEnabled": settings.connector_enabled,
        "mcpEnabled": settings.mcp_enabled,
        "telemetryEnabled": settings.telemetry_enabled,
        "uiScale": settings.ui_scale,
        "autoIngest": settings.auto_ingest,
        "batchImportConcurrency": settings.batch_import_concurrency,
        "editorFontSize": settings.editor_font_size,
        "wikiEmbedFontSize": settings.wiki_embed_font_size,
        "vimMode": settings.vim_mode,
    })
}

fn write_bundle(
    dir: &Path,
    output: &Path,
    settings: &AppSettings,
    draft: &DiagnosticDraft,
) -> Result<(), AppError> {
    use std::io::Write;

    if !output.is_absolute()
        || !output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err(AppError::message("Enter an absolute path ending in .zip"));
    }
    if draft.title.len() > MAX_DRAFT_BYTES || draft.body.len() > MAX_DRAFT_BYTES {
        return Err(AppError::message("The issue draft is too long"));
    }
    let (logs, timeline) = read_snapshot(dir)?;
    let parent = output
        .parent()
        .ok_or_else(|| AppError::message("Missing ZIP parent directory"))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    let mut archive = ZipWriter::new(file.as_file_mut());
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o600);
    let mut json_entry = |name: &str, value: serde_json::Value| -> Result<(), AppError> {
        archive.start_file(name, opts).map_err(io::Error::other)?;
        serde_json::to_writer_pretty(&mut archive, &value)?;
        Ok(())
    };
    json_entry(
        "environment.json",
        json!({
            "exportedAt": Utc::now(),
            "summary": preview(&timeline),
            "includedLogRows": logs.len(),
            "maxLogRows": MAX_LOG_ROWS,
        }),
    )?;
    json_entry("settings.json", settings_snapshot(settings))?;
    json_entry("logs.json", serde_json::to_value(&logs)?)?;
    json_entry("error-timeline.json", serde_json::to_value(&timeline)?)?;
    archive
        .start_file("issue-draft.md", opts)
        .map_err(io::Error::other)?;
    write!(
        archive,
        "# {}\n\n{}\n",
        query::redact(&draft.title),
        query::redact(&draft.body)
    )?;
    archive.finish().map_err(io::Error::other)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(output)
        .map_err(|error| error.error)?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_preview(app: AppHandle) -> ApiResult<DiagnosticsPreview> {
    let dir = match app.path().app_log_dir() {
        Ok(dir) => dir,
        Err(error) => return map_err(AppError::message(error.to_string())),
    };
    run_blocking(move || {
        let timeline = match dir.canonicalize() {
            Ok(dir) => query::read_timeline(&dir).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        ApiResult::ok(preview(&timeline))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_export(
    app: AppHandle,
    path: String,
    draft: DiagnosticDraft,
) -> ApiResult<()> {
    let dir = match app.path().app_log_dir() {
        Ok(dir) => dir,
        Err(error) => return map_err(AppError::message(error.to_string())),
    };
    let snapshot = match app.state::<AppSettingsStore>().get() {
        Ok(result) => result.settings,
        Err(error) => return map_err(error),
    };
    run_blocking(
        move || match write_bundle(&dir, Path::new(&path), &snapshot, &draft) {
            Ok(()) => ApiResult::ok(()),
            Err(error) => map_err(error),
        },
    )
    .await
}
