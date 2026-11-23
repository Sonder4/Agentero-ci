mod diagnostics;
mod policy;

use agentero_core::settings_schema::UpdateChannel;
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt};
use url::Url;

use crate::features::system::settings::AppSettingsStore;

pub const STATUS_EVENT: &str = "updater:status";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20 * 60);

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    Unconfigured,
    Checking,
    UpToDate,
    NoRelease,
    Downloading,
    Verifying,
    Ready,
    Installing,
    Error,
}

impl UpdatePhase {
    fn busy(self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading | Self::Verifying | Self::Installing
        )
    }
}

#[derive(Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub revision: u32,
    pub automatic: bool,
    pub channel: UpdateChannel,
    pub phase: UpdatePhase,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<UpdateFailure>,
}

#[derive(Clone, Copy, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum UpdateFailure {
    Check,
    Download,
    Verify,
    Install,
}

struct VerifiedUpdate {
    update: Update,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct State {
    status: UpdateStatus,
    ready: Option<VerifiedUpdate>,
}

#[derive(Default)]
pub struct UpdateState(Mutex<State>);

impl UpdateState {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn emit<R: Runtime>(app: &AppHandle<R>, state: &mut State) -> UpdateStatus {
    state.status.revision += 1;
    let _ = app.emit(STATUS_EVENT, &state.status);
    state.status.clone()
}

fn failed<R: Runtime>(app: &AppHandle<R>, failure: UpdateFailure) -> UpdateStatus {
    let store = app.state::<UpdateState>();
    let mut state = store.lock();
    state.status.phase = UpdatePhase::Error;
    state.status.error = Some(failure);
    emit(app, &mut state)
}

fn channel<R: Runtime>(app: &AppHandle<R>) -> Result<(UpdateChannel, bool), String> {
    let value = app
        .state::<AppSettingsStore>()
        .get()
        .map_err(|error| error.to_string())?;
    Ok((
        value.settings.update_channel,
        value.settings.update_automatically,
    ))
}

fn version_text(status: &UpdateStatus) -> &str {
    status.version.as_deref().unwrap_or("unknown")
}

#[tauri::command]
#[specta::specta]
pub fn app_update_status<R: Runtime>(app: AppHandle<R>) -> UpdateStatus {
    app.state::<UpdateState>().lock().status.clone()
}

#[tauri::command]
#[specta::specta]
pub async fn app_update_check<R: Runtime>(
    app: AppHandle<R>,
    automatic: bool,
) -> Result<UpdateStatus, String> {
    let (selected, auto_enabled) = channel(&app)?;
    let store = app.state::<UpdateState>();
    let label = selected.as_str();
    {
        let mut state = store.lock();
        if state.status.phase.busy() {
            if !automatic && state.status.automatic {
                // A manual caller joined this background request: its eventual
                // failure should now be reported to the user in every window.
                state.status.automatic = false;
                return Ok(emit(&app, &mut state));
            }
            return Ok(state.status.clone());
        }
        if automatic && !auto_enabled {
            return Ok(state.status.clone());
        }
        let key = app
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|value| value["pubkey"].as_str())
            .unwrap_or("");
        let phase = if policy::fork_key(key) {
            UpdatePhase::Checking
        } else {
            UpdatePhase::Unconfigured
        };
        state.ready = None;
        state.status = UpdateStatus {
            revision: state.status.revision,
            channel: selected,
            automatic,
            phase,
            ..Default::default()
        };
        let status = emit(&app, &mut state);
        if phase == UpdatePhase::Unconfigured {
            log::info!("updater_check channel={label} version=unknown outcome=unconfigured");
            return Ok(status);
        }
    }

    let candidate = check(&app, selected, automatic).await;
    let mut update = match candidate {
        Ok(Some(update)) => update,
        Ok(None) => {
            let mut state = store.lock();
            state.status.phase = UpdatePhase::UpToDate;
            log::info!("updater_check channel={label} version=unknown outcome=up_to_date");
            return Ok(emit(&app, &mut state));
        }
        Err(error) => {
            let no_release = error.no_release(selected == UpdateChannel::Stable);
            log::warn!(
                "updater_check channel={label} version=unknown automatic={automatic} outcome={} {}",
                if no_release {
                    "no_release"
                } else {
                    "request_failed"
                },
                error.label()
            );
            if no_release {
                let mut state = store.lock();
                state.status.phase = UpdatePhase::NoRelease;
                return Ok(emit(&app, &mut state));
            }
            return Ok(failed(&app, UpdateFailure::Check));
        }
    };
    let version = update.version.clone();
    let Some(asset) = policy::asset_name(&update.download_url, &version) else {
        log::warn!("updater_check channel={label} version={version} outcome=asset_url_rejected reason=invalid_manifest");
        return Ok(failed(&app, UpdateFailure::Check));
    };
    log::info!("updater_check channel={label} version={version} outcome=available");
    {
        let mut state = store.lock();
        state.status.phase = UpdatePhase::Downloading;
        state.status.version = Some(version.clone());
        state.status.notes = update
            .body
            .as_ref()
            .map(|notes| notes.chars().take(4000).collect());
        emit(&app, &mut state);
    }

    log::info!("updater_download channel={label} version={version} outcome=started");
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut last_emit = Instant::now();
    let result = update
        .download(
            |size, total| {
                let mut state = store.lock();
                state.status.downloaded_bytes += size as u64;
                state.status.total_bytes = total;
                if last_emit.elapsed() >= Duration::from_millis(250) {
                    emit(&app, &mut state);
                    last_emit = Instant::now();
                }
            },
            || {
                log::info!("updater_download channel={label} version={version} outcome=complete");
                log::info!("updater_verify channel={label} version={version} outcome=started");
                let mut state = store.lock();
                state.status.phase = UpdatePhase::Verifying;
                emit(&app, &mut state);
            },
        )
        .await;
    let verification_started = store.lock().status.phase == UpdatePhase::Verifying;
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(error) if verification_started => {
            log::warn!(
                "updater_verify channel={label} version={version} outcome=signature_rejected {}",
                diagnostics::updater_reason(&error).label()
            );
            return Ok(failed(&app, UpdateFailure::Verify));
        }
        Err(error) => {
            log::warn!(
                "updater_download channel={label} version={version} outcome=failed {}",
                diagnostics::updater_reason(&error).label()
            );
            return Ok(failed(&app, UpdateFailure::Download));
        }
    };
    if !policy::signed_name(
        &update.signature,
        &asset,
        &version,
        std::env::consts::OS,
        std::env::consts::ARCH,
    ) {
        log::warn!("updater_verify channel={label} version={version} outcome=signed_name_rejected reason=signature");
        return Ok(failed(&app, UpdateFailure::Verify));
    }
    log::info!("updater_verify channel={label} version={version} outcome=verified");

    let current = match channel(&app) {
        Ok((value, _)) => value,
        Err(_) => return Ok(failed(&app, UpdateFailure::Check)),
    };
    let mut state = store.lock();
    if current == selected {
        state.ready = Some(VerifiedUpdate { update, bytes });
        state.status.phase = UpdatePhase::Ready;
    } else {
        state.status = UpdateStatus {
            revision: state.status.revision,
            channel: current,
            ..Default::default()
        };
    }
    Ok(emit(&app, &mut state))
}

async fn check<R: Runtime>(
    app: &AppHandle<R>,
    selected: UpdateChannel,
    retry: bool,
) -> Result<Option<Update>, diagnostics::Reason> {
    let label = selected.as_str();
    let endpoint = match selected {
        UpdateChannel::Stable => policy::STABLE,
        UpdateChannel::Beta => policy::BETA,
    };
    let endpoint = Url::parse(endpoint).map_err(|_| diagnostics::Reason::Other)?;
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let mut client = diagnostics::secure_client(reqwest_updater::Client::builder())
        .user_agent("agentero-updater")
        .timeout(CHECK_TIMEOUT);
    let mut builder = app
        .updater_builder()
        .endpoints(vec![endpoint.clone()])
        .map_err(|error| diagnostics::updater_reason(&error))?
        .timeout(CHECK_TIMEOUT)
        .version_comparator(move |current, release| {
            policy::newer(
                &current,
                &release.version,
                selected == UpdateChannel::Stable,
            )
        })
        .configure_client(diagnostics::secure_client);
    if let Some(proxy) =
        agentero_core::http::effective_proxy_url().and_then(|value| Url::parse(&value).ok())
    {
        if matches!(proxy.scheme(), "http" | "https") {
            client = client.proxy(
                reqwest_updater::Proxy::all(proxy.as_str())
                    .map_err(|error| diagnostics::request_reason(&error))?,
            );
            builder = builder.proxy(proxy);
        }
    }
    let updater = builder
        .build()
        .map_err(|error| diagnostics::updater_reason(&error))?;
    let client = client
        .build()
        .map_err(|error| diagnostics::request_reason(&error))?;
    log::info!("updater_check channel={label} version=unknown outcome=started");
    let mut result = diagnostics::manifest(&client, &endpoint).await;
    if retry && result == Err(diagnostics::Reason::Timeout) {
        log::info!("updater_check channel={label} version=unknown outcome=retry_timeout");
        result = diagnostics::manifest(&client, &endpoint).await;
    }
    match result? {
        Some(manifest) => updater
            .restore_update(manifest)
            .map_err(|error| diagnostics::updater_reason(&error)),
        None => Ok(None),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn app_update_install<R: Runtime>(app: AppHandle<R>) -> Result<UpdateStatus, String> {
    let (selected, _) = channel(&app)?;
    let label = selected.as_str();
    let store = app.state::<UpdateState>();
    let staged = {
        let mut state = store.lock();
        if state.status.phase != UpdatePhase::Ready || state.status.channel != selected {
            log::warn!(
                "updater_install channel={label} version={} outcome=not_ready_or_channel_changed",
                version_text(&state.status)
            );
            return Err("update is not ready for the selected channel".into());
        }
        let staged = state.ready.take().ok_or("missing verified update")?;
        let version = staged
            .update
            .version
            .parse::<semver::Version>()
            .map_err(|_| "invalid verified version")?;
        if !policy::newer(
            &app.package_info().version,
            &version,
            selected == UpdateChannel::Stable,
        ) {
            log::warn!(
                "updater_install channel={label} version={version} outcome=version_rejected"
            );
            return Err("update is no longer newer".into());
        }
        state.status.phase = UpdatePhase::Installing;
        state.status.automatic = false;
        emit(&app, &mut state);
        staged
    };

    let version = staged.update.version.clone();
    // On Windows the plugin exits after handing off to NSIS, so no Rust
    // success return is possible. A launcher error still returns here.
    log::info!("updater_install channel={label} version={version} outcome=handoff");
    let result =
        tauri::async_runtime::spawn_blocking(move || staged.update.install(staged.bytes)).await;
    if !matches!(result, Ok(Ok(()))) {
        log::warn!("updater_install channel={label} version={version} outcome=failed");
        return Ok(failed(&app, UpdateFailure::Install));
    }
    log::info!("updater_install channel={label} version={version} outcome=installed");
    app.restart();
}
