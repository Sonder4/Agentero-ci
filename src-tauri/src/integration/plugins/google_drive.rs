//! Desktop settings and Vault integration for the built-in Google Drive connection.

use crate::app::vault_session::VaultHolders;
use crate::features::paper::import::{self, ImportLocalPdfArgs, LocalPdfImportEntry};
use agentero_core::error::AppError;
use agentero_core::features::google_drive::{
    self, DriveAccount, DriveClient, DrivePage, DriveScope,
};
use agentero_core::features::oauth::{
    CallbackListener, PendingAuthorization, DEFAULT_AUTH_TIMEOUT, FLOW_SLOT,
};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_opener::OpenerExt;
use tokio::io::AsyncReadExt;

fn code(result: AppError) -> String {
    // Never include Google response bodies, paths or credentials in logs.
    log::warn!(target: "agentero::google_drive", "operation failed ({})", result.code());
    result.code().to_owned()
}

fn settings_only(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "settings" {
        Ok(())
    } else {
        Err("settings_only".into())
    }
}

fn local_vault(window: &WebviewWindow, vault: &str) -> Result<PathBuf, String> {
    settings_only(window)?;
    let path = Path::new(vault);
    if !path.is_absolute() {
        return Err("local_only".into());
    }
    let path = path.canonicalize().map_err(|_| "local_only")?;
    if !path.is_dir()
        || window
            .state::<VaultHolders>()
            .holder_count(&path.to_string_lossy())
            == 0
    {
        return Err("vault_changed".into());
    }
    Ok(path)
}

#[tauri::command]
#[specta::specta]
pub fn gdrive_accounts(window: WebviewWindow) -> Result<Vec<DriveAccount>, String> {
    settings_only(&window)?;
    google_drive::accounts().map_err(code)
}

/// True when this build ships a Google OAuth client, so the pane can offer a
/// one-click connect instead of the credentials form.
#[tauri::command]
#[specta::specta]
pub fn gdrive_has_builtin_client(window: WebviewWindow) -> Result<bool, String> {
    settings_only(&window)?;
    Ok(google_drive::has_builtin_client())
}

/// Browser sign-in. Omit both credentials to use the built-in client.
///
/// Only one authorization runs at a time: starting this again cancels the
/// previous attempt (its listener closes and its wait returns `oauth_cancelled`)
/// before a new loopback listener is bound.
#[tauri::command]
#[specta::specta]
pub async fn gdrive_connect(
    window: WebviewWindow,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<DriveAccount, String> {
    settings_only(&window)?;
    // Validate the client before taking the slot or opening a browser: a
    // misconfigured build must fail in the app, not on a Google error page.
    let provider =
        google_drive::provider_for_connect(client_id.as_deref(), client_secret.as_deref())
            .map_err(code)?;
    // Registering the cancel token happens synchronously here, before any
    // await, so a superseded flow can never still accept a callback.
    let cancel = FLOW_SLOT.begin();
    let listener = match CallbackListener::bind(None, "/oauth/callback") {
        Ok(listener) => listener,
        Err(error) => {
            FLOW_SLOT.release(&cancel);
            return Err(code(error));
        }
    };
    let port = listener.port();
    let pending = match PendingAuthorization::new(provider, port, "/oauth/callback") {
        Ok(pending) => pending,
        Err(error) => {
            FLOW_SLOT.release(&cancel);
            return Err(code(error));
        }
    };
    if window
        .opener()
        .open_url(pending.authorize_url().as_str(), None::<&str>)
        .is_err()
    {
        FLOW_SLOT.release(&cancel);
        return Err("gdrive_browser".into());
    }
    let wait_cancel = cancel.clone();
    let callback = tokio::task::spawn_blocking(move || {
        listener.wait_for_code(pending, DEFAULT_AUTH_TIMEOUT, &|| {
            wait_cancel.is_cancelled()
        })
    })
    .await;
    let (pending, callback) = match callback {
        Ok(Ok(callback)) => callback,
        Ok(Err(error)) => {
            FLOW_SLOT.release(&cancel);
            return Err(code(error));
        }
        Err(join_error) => {
            FLOW_SLOT.release(&cancel);
            // A panic or an aborted task is an internal fault, not a timeout.
            // Never log the payload: it may carry the callback URL.
            log::error!(
                target: "agentero::google_drive",
                "OAuth callback task failed (panicked: {})",
                join_error.is_panic()
            );
            return Err("gdrive_internal".into());
        }
    };
    if cancel.is_cancelled() {
        FLOW_SLOT.release(&cancel);
        return Err("oauth_cancelled".into());
    }
    let account = google_drive::connect(
        pending,
        &callback,
        client_id.as_deref(),
        client_secret.as_deref(),
    )
    .await;
    FLOW_SLOT.release(&cancel);
    let account = account.map_err(code)?;
    log::info!(target: "agentero::google_drive", "connected account");
    Ok(account)
}

/// Record that an API call was refused for insufficient permission.
#[tauri::command]
#[specta::specta]
pub fn gdrive_report_insufficient_scopes(
    window: WebviewWindow,
    account_id: String,
) -> Result<DriveAccount, String> {
    settings_only(&window)?;
    google_drive::report_insufficient_scopes(&account_id).map_err(code)
}

#[tauri::command]
#[specta::specta]
pub fn gdrive_rename(
    window: WebviewWindow,
    account_id: String,
    nickname: String,
) -> Result<DriveAccount, String> {
    settings_only(&window)?;
    google_drive::rename(&account_id, &nickname).map_err(code)
}

#[tauri::command]
#[specta::specta]
pub fn gdrive_set_mobile_access(
    window: WebviewWindow,
    account_id: String,
    enabled: bool,
) -> Result<DriveAccount, String> {
    settings_only(&window)?;
    google_drive::set_mobile_access(&account_id, enabled).map_err(code)
}

#[tauri::command]
#[specta::specta]
pub async fn gdrive_disconnect(window: WebviewWindow, account_id: String) -> Result<(), String> {
    settings_only(&window)?;
    google_drive::disconnect(&account_id).await.map_err(code)
}

#[tauri::command]
#[specta::specta]
pub async fn gdrive_list(
    window: WebviewWindow,
    account_id: String,
    folder_id: Option<String>,
    search: Option<String>,
    page_token: Option<String>,
    scope: Option<DriveScope>,
) -> Result<DrivePage, String> {
    settings_only(&window)?;
    list(
        &account_id,
        folder_id.as_deref(),
        search.as_deref(),
        page_token.as_deref(),
        scope.unwrap_or_default(),
    )
    .await
    .map_err(code)
}

/// `scope` picks the start entry while no folder is open; a missing value
/// (an older phone over the bridge) means My Drive.
pub async fn list(
    account_id: &str,
    folder_id: Option<&str>,
    search: Option<&str>,
    page_token: Option<&str>,
    scope: DriveScope,
) -> Result<DrivePage, AppError> {
    DriveClient::for_account(account_id)?
        .list(folder_id, search, page_token, scope)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn gdrive_import(
    window: WebviewWindow,
    vault_path: String,
    account_id: String,
    file_id: String,
) -> Result<String, String> {
    let vault = local_vault(&window, &vault_path)?;
    let app = window.app_handle().clone();
    let prepared = prepare_import(&account_id, &file_id).await.map_err(code)?;
    if local_vault(&window, &vault_path)? != vault {
        return Err("vault_changed".into());
    }
    import_pdf(&app, &vault, prepared).await.map_err(code)
}

pub struct PreparedImport {
    staging: tempfile::TempDir,
    title: String,
}

pub async fn prepare_import(account_id: &str, file_id: &str) -> Result<PreparedImport, AppError> {
    let client = DriveClient::for_account(account_id)?;
    let file = client.file(file_id).await?;
    if file.mime_type != google_drive::PDF_MIME {
        return Err(AppError::domain(
            "gdrive_pdf_only",
            "select a PDF to import as a paper",
        ));
    }
    let staging = tempfile::Builder::new()
        .prefix("agentero-drive-")
        .tempdir()?;
    let path = staging.path().join("paper.pdf");
    let mut output = tokio::fs::File::create(&path).await?;
    client.download(&file, &mut output).await?;
    drop(output);
    let mut input = tokio::fs::File::open(&path).await?;
    let mut magic = [0u8; 5];
    if input.read_exact(&mut magic).await.is_err() || &magic != b"%PDF-" {
        return Err(AppError::domain(
            "gdrive_pdf_only",
            "Google Drive file is not a PDF",
        ));
    }
    let name = file.name.trim();
    let title: String = name.chars().take(256).filter(|c| !c.is_control()).collect();
    let title = if title
        .get(title.len().saturating_sub(4)..)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(".pdf"))
    {
        title[..title.len() - 4].trim().to_owned()
    } else {
        title
    };
    Ok(PreparedImport { staging, title })
}

pub async fn import_pdf(
    app: &AppHandle,
    vault: &Path,
    prepared: PreparedImport,
) -> Result<String, AppError> {
    let host = crate::features::host_hooks::wrap(app);
    let cache = app.state::<crate::features::paper::catalog::CapsCache>();
    let args = ImportLocalPdfArgs {
        vault_path: vault.to_string_lossy().into_owned(),
        parent_dir: "papers".into(),
        file_paths: Vec::new(),
        entries: vec![LocalPdfImportEntry {
            file_path: prepared
                .staging
                .path()
                .join("paper.pdf")
                .to_string_lossy()
                .into_owned(),
            title: (!prepared.title.is_empty()).then_some(prepared.title),
            authors: None,
            year: None,
            doi: None,
            arxiv_id: None,
            extra: None,
        }],
        task_id: None,
        recognize_sync: false,
        translator_base_url: None,
    };
    let result = import::import_local_pdfs(
        args,
        Some(&host),
        Some(&cache),
        import::note_mode_from_app(app),
    )
    .await?;
    let paper = result.papers.into_iter().next().ok_or_else(|| {
        AppError::domain(
            "gdrive_import_failed",
            "could not import the Google Drive PDF",
        )
    })?;
    crate::features::host_hooks::enqueue_preparation_plan(app, vault, &paper.preparation);
    log::info!(target: "agentero::google_drive", "imported Drive PDF");
    Ok(paper.path)
}

#[tauri::command]
#[specta::specta]
pub async fn gdrive_download(
    window: WebviewWindow,
    vault_path: String,
    account_id: String,
    file_id: String,
    destination: String,
) -> Result<String, String> {
    let vault = local_vault(&window, &vault_path)?;
    let (relative, target) = download_path(&vault, &destination).map_err(code)?;
    let parent = target.parent().ok_or("gdrive_invalid_destination")?;
    let staged = tempfile::NamedTempFile::new_in(parent).map_err(|e| code(e.into()))?;
    let mut open = tokio::fs::File::from_std(staged.reopen().map_err(|e| code(e.into()))?);
    let client = DriveClient::for_account(&account_id).map_err(code)?;
    let file = client.file(&file_id).await.map_err(code)?;
    client.download(&file, &mut open).await.map_err(code)?;
    open.sync_all().await.map_err(|e| code(e.into()))?;
    drop(open);
    if local_vault(&window, &vault_path)? != vault
        || download_path(&vault, &destination).map_err(code)?.1 != target
    {
        return Err("vault_changed".into());
    }
    staged
        .persist_noclobber(&target)
        .map_err(|e| code(e.error.into()))?;
    log::info!(target: "agentero::google_drive", "downloaded Drive file to Vault");
    Ok(relative)
}

fn download_path(vault: &Path, input: &str) -> Result<(String, PathBuf), AppError> {
    let invalid = || {
        AppError::domain(
            "gdrive_invalid_destination",
            "use a new file path inside an existing Vault directory",
        )
    };
    let relative = input.trim().replace('\\', "/");
    if relative.split('/').any(|part| {
        part.starts_with('.')
            || part.ends_with('.')
            || part.trim() != part
            || part.is_empty()
            || part
                .chars()
                .any(|c| c.is_control() || ":*?<>|\"".contains(c))
            || !agentero_core::fs::safe_relative_path(part)
    }) {
        return Err(invalid());
    }
    let target = vault.join(&relative);
    let parent = target.parent().ok_or_else(invalid)?;
    if parent.canonicalize().ok().as_deref() != Some(parent) || !parent.is_dir() {
        return Err(invalid());
    }
    if target.symlink_metadata().is_ok() {
        return Err(AppError::domain(
            "gdrive_destination_exists",
            "the destination file already exists",
        ));
    }
    Ok((relative, target))
}

#[tauri::command]
#[specta::specta]
pub async fn gdrive_create_sync_folder(
    window: WebviewWindow,
    account_id: String,
    name: String,
) -> Result<String, String> {
    settings_only(&window)?;
    agentero_core::features::sync::google_drive::create_sync_folder(&account_id, &name)
        .await
        .map_err(code)
}
