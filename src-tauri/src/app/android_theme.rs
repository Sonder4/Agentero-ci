use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, State, Wry};

pub(super) fn init() -> TauriPlugin<Wry> {
    Builder::new("agentero-android-theme")
        .setup(|app, api| {
            let plugin =
                api.register_android_plugin("com.poco_ai.agentero", "WindowThemePlugin")?;
            app.manage(WindowTheme { plugin });
            Ok(())
        })
        .build()
}

pub(super) struct WindowTheme {
    plugin: PluginHandle<Wry>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ThemePreference {
    Light,
    Dark,
    System,
}

#[tauri::command]
pub(super) async fn set_android_window_theme(
    theme: State<'_, WindowTheme>,
    preference: ThemePreference,
) -> Result<(), String> {
    theme
        .plugin
        .run_mobile_plugin_async("setTheme", serde_json::json!({ "preference": preference }))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(super) async fn set_android_tablet_fullscreen(
    theme: State<'_, WindowTheme>,
    fullscreen: bool,
) -> Result<(), String> {
    theme
        .plugin
        .run_mobile_plugin_async(
            "setTabletFullscreen",
            serde_json::json!({ "fullscreen": fullscreen }),
        )
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(super) async fn set_android_gesture_regions(
    theme: State<'_, WindowTheme>,
    regions: Vec<[f64; 4]>,
    viewport_width: f64,
) -> Result<(), String> {
    theme
        .plugin
        .run_mobile_plugin_async(
            "setGestureRegions",
            serde_json::json!({ "regions": regions, "viewportWidth": viewport_width }),
        )
        .await
        .map_err(|error| error.to_string())
}
