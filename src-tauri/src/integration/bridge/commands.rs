use super::{BridgeController, BridgeDevice, BridgeOffer, BridgeStatus};
use crate::core::error::{map_err, ApiResult, AppError};
use crate::features::system::settings::AppSettingsStore;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStartArgs {
    pub vault_path: String,
    pub host_name: String,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BridgeOfferResult {
    pub offer: BridgeOffer,
    pub url: String,
}

/// Starts sharing through the relay set in the app settings.
#[tauri::command]
#[specta::specta]
pub fn bridge_start(
    app: AppHandle,
    controller: State<'_, BridgeController>,
    settings: State<'_, AppSettingsStore>,
    args: BridgeStartArgs,
) -> ApiResult<BridgeStatus> {
    let (endpoint, access_key) = settings.bridge_relay();
    match controller.start(app, args.vault_path, args.host_name, &endpoint, access_key) {
        Ok(status) => ApiResult::ok(status),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn bridge_stop(controller: State<'_, BridgeController>) -> ApiResult<()> {
    match controller.stop() {
        Ok(()) => ApiResult::ok(()),
        Err(error) => map_err(error),
    }
}

#[cfg(not(target_os = "ios"))]
#[tauri::command]
#[specta::specta]
pub fn bridge_status(controller: State<'_, BridgeController>) -> ApiResult<BridgeStatus> {
    match controller.status() {
        Ok(status) => ApiResult::ok(status),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn bridge_offer(controller: State<'_, BridgeController>) -> ApiResult<BridgeOfferResult> {
    let offer = match controller.offer() {
        Ok(offer) => offer,
        Err(error) => return map_err(error),
    };
    match offer.to_pair_url() {
        Ok(url) => ApiResult::ok(BridgeOfferResult {
            offer,
            url: url.to_string(),
        }),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn bridge_pair_respond(
    controller: State<'_, BridgeController>,
    request_id: String,
    allowed: bool,
) -> ApiResult<bool> {
    match controller.respond_to_pairing(&request_id, allowed) {
        Ok(found) => ApiResult::ok(found),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn bridge_devices(controller: State<'_, BridgeController>) -> ApiResult<Vec<BridgeDevice>> {
    match controller.devices() {
        Ok(devices) => ApiResult::ok(devices),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn bridge_revoke_device(
    controller: State<'_, BridgeController>,
    device_id: String,
) -> ApiResult<bool> {
    if device_id.trim().is_empty() {
        return map_err(AppError::message("device ID is required"));
    }
    match controller.revoke_device(&device_id) {
        Ok(revoked) => ApiResult::ok(revoked),
        Err(error) => map_err(error),
    }
}

/// This computer's name, offered as the default mobile access name. The
/// WebView only knows its own page host (`tauri.localhost` in the packaged
/// app), so the name has to come from the OS. `None` when nothing usable is
/// set; the front end then keeps its own fallback.
#[tauri::command]
#[specta::specta]
pub fn system_host_name() -> ApiResult<Option<String>> {
    ApiResult::ok(host_name_from(
        cfg!(windows),
        |key| std::env::var(key).ok(),
        |path| std::fs::read_to_string(path).ok(),
    ))
}

/// Pick the host name from the given environment and file readers.
///
/// Windows reads `COMPUTERNAME`; macOS and Linux read `HOSTNAME`, then
/// `/etc/hostname`. Values are trimmed and empty values are skipped. The
/// readers are parameters so the choice can be tested without the real OS.
fn host_name_from(
    windows: bool,
    env: impl Fn(&str) -> Option<String>,
    read_file: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    fn clean(value: Option<String>) -> Option<String> {
        let value = value?;
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }
    if windows {
        return clean(env("COMPUTERNAME"));
    }
    clean(env("HOSTNAME")).or_else(|| clean(read_file("/etc/hostname")))
}

#[cfg(test)]
mod tests {
    use super::host_name_from;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    fn no_file(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn windows_reads_computer_name_trimmed() {
        let env = env_of(&[
            ("COMPUTERNAME", "  DESKTOP-1234\r\n"),
            ("HOSTNAME", "ignored"),
        ]);
        assert_eq!(
            host_name_from(true, env, no_file).as_deref(),
            Some("DESKTOP-1234")
        );
    }

    #[test]
    fn windows_ignores_hostname_and_etc_hostname() {
        let env = env_of(&[("HOSTNAME", "unix-name")]);
        let file = |_: &str| Some("file-name\n".to_owned());
        assert_eq!(host_name_from(true, env, file), None);
    }

    #[test]
    fn windows_blank_computer_name_is_none() {
        assert_eq!(
            host_name_from(true, env_of(&[("COMPUTERNAME", "   ")]), no_file),
            None
        );
    }

    #[test]
    fn unix_prefers_hostname_env() {
        let env = env_of(&[("HOSTNAME", " lab-box "), ("COMPUTERNAME", "ignored")]);
        let file = |_: &str| Some("file-name\n".to_owned());
        assert_eq!(host_name_from(false, env, file).as_deref(), Some("lab-box"));
    }

    #[test]
    fn unix_falls_back_to_etc_hostname() {
        let file = |path: &str| (path == "/etc/hostname").then(|| "research-mac\n".to_owned());
        assert_eq!(
            host_name_from(false, env_of(&[("HOSTNAME", "")]), file).as_deref(),
            Some("research-mac")
        );
    }

    #[test]
    fn unix_with_nothing_set_is_none() {
        let file = |_: &str| Some(" \n".to_owned());
        assert_eq!(host_name_from(false, env_of(&[]), file), None);
        assert_eq!(host_name_from(false, env_of(&[]), no_file), None);
    }
}
