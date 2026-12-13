//! Agentero's isolated Pi runtime and custom provider configuration.

use super::models::{AgentDescriptor, AgentTemplate};
use super::registry::bundled;
use crate::core::error::AppError;
use crate::core::{fs as app_fs, http, paths};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::Mutex;

pub const ID: &str = "builtin-pi";
const KEY_ENV: &str = "AGENTERO_PI_API_KEY";
const BINARY: &str = if cfg!(windows) { "pi.exe" } else { "pi" };
const ADAPTER_ENTRY: &str = "node_modules/pi-acp/dist/index.js";
static PROVISION: Mutex<()> = Mutex::const_new(());
static SAVE: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Copy, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum PiApi {
    #[default]
    OpenaiCompletions,
    AnthropicMessages,
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PiSettings {
    pub enabled: bool,
    pub name: String,
    pub api: PiApi,
    pub base_url: String,
    pub models: Vec<String>,
    pub default_model: String,
    /// Omitted on reads. Null leaves the stored credential unchanged.
    pub api_key: Option<String>,
    pub has_key: bool,
}

impl Default for PiSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            name: String::new(),
            api: PiApi::default(),
            base_url: String::new(),
            models: Vec::new(),
            default_model: String::new(),
            api_key: None,
            has_key: false,
        }
    }
}

pub fn home() -> PathBuf {
    paths::agentero_config_dir().join("pi-agent-home")
}

fn read_settings(home: &Path) -> Result<PiSettings, AppError> {
    match fs::read(home.join("provider.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(PiSettings::default()),
        Err(err) => Err(err.into()),
    }
}

pub fn settings() -> Result<PiSettings, AppError> {
    let mut value = read_settings(&home())?;
    value.has_key = value.api_key.take().is_some_and(|key| !key.is_empty());
    Ok(value)
}

pub fn descriptor() -> AgentDescriptor {
    let enabled = settings().is_ok_and(|config| config.enabled);
    AgentDescriptor {
        supports_steering: false,
        id: ID.into(),
        name: "Pi (Agentero)".into(),
        template: AgentTemplate::BuiltinPi,
        command: ID.into(),
        args: Vec::new(),
        env: HashMap::new(),
        available: enabled,
        last_error: (!enabled).then(|| "Pi is disabled".into()),
        last_probe_ok: None,
        last_probe_agent_name: None,
        last_probe_error: None,
        last_probed_at: None,
    }
}

pub async fn save_settings(mut value: PiSettings) -> Result<PiSettings, AppError> {
    let _guard = SAVE.lock().await;
    let home = home();
    value.name = value.name.trim().to_owned();
    value.base_url = value.base_url.trim().to_owned();
    value.default_model = value.default_model.trim().to_owned();
    for item in &mut value.models {
        *item = item.trim().to_owned();
    }
    let mut seen = std::collections::HashSet::new();
    value
        .models
        .retain(|item| !item.is_empty() && seen.insert(item.clone()));
    if !value.base_url.is_empty() {
        let valid_url = reqwest::Url::parse(&value.base_url).is_ok_and(|url| {
            matches!(url.scheme(), "https" | "http")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
        if !valid_url || !value.models.contains(&value.default_model) {
            return Err(AppError::message(
                "Enter a valid provider URL and default Pi model",
            ));
        }
    }
    if value.api_key.is_none() {
        value.api_key = read_settings(&home)?.api_key;
    }
    value.has_key = false;
    // First save on a fresh install: the private home does not exist yet and
    // the atomic writer creates its temp file next to the target.
    fs::create_dir_all(&home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700))?;
    }
    app_fs::json_store_with(
        &home.join("provider.json"),
        &value,
        &app_fs::AtomicOpts::OWNER_ONLY,
    )?;
    settings()
}

fn write_launch_config(home: &Path, value: &PiSettings) -> Result<(), AppError> {
    let models: Vec<_> = value
        .models
        .iter()
        .map(|id| serde_json::json!({ "id": id }))
        .collect();
    let provider = serde_json::json!({
        "name": value.name,
        "api": value.api,
        "baseUrl": value.base_url,
        "apiKey": format!("${KEY_ENV}"),
        "models": models,
    });
    app_fs::json_store_with(
        &home.join("models.json"),
        &serde_json::json!({ "providers": { "agentero-custom": provider } }),
        &app_fs::AtomicOpts::OWNER_ONLY,
    )?;
    app_fs::json_store_with(
        &home.join("settings.json"),
        &serde_json::json!({
            "defaultProvider": "agentero-custom",
            "defaultModel": value.default_model,
            "enabledModels": value.models.iter().map(|id| format!("agentero-custom/{id}")).collect::<Vec<_>>(),
        }),
        &app_fs::AtomicOpts::OWNER_ONLY,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: String,
    adapter_version: String,
    adapter_revision: u32,
    assets: HashMap<String, (String, String, usize)>,
}

fn manifest() -> Result<Manifest, AppError> {
    Ok(serde_json::from_str(include_str!(
        "../../../pi-runtime.json"
    ))?)
}

fn runtime_root() -> PathBuf {
    paths::agentero_data_dir().join("pi")
}

fn pinned_dir(manifest: &Manifest) -> PathBuf {
    runtime_root().join(format!(
        "{}-acp-{}-r{}",
        manifest.version, manifest.adapter_version, manifest.adapter_revision
    ))
}

fn pi_binary(dir: &Path) -> PathBuf {
    let flat = dir.join("pi").join(BINARY);
    if flat.is_file() {
        flat
    } else {
        dir.join("pi").join("pi").join(BINARY)
    }
}

fn ready(dir: &Path) -> Result<bool, AppError> {
    let binary = pi_binary(dir);
    let installed = binary.is_file() && dir.join(ADAPTER_ENTRY).is_file();
    #[cfg(unix)]
    if installed {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&binary)?.permissions().mode() & 0o111 == 0 {
            return Err(AppError::message(format!(
                "Pi runtime is not executable: {}. Restore its execute permission (chmod 755), then retry.",
                binary.display()
            )));
        }
    }
    Ok(installed)
}

#[derive(Default, Serialize, Deserialize)]
struct ActiveVersion {
    current: String,
    previous: Option<String>,
}

fn read_pointer() -> ActiveVersion {
    fs::read(runtime_root().join("current.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn publish(dir: &Path) -> Result<(), AppError> {
    let current = dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::message("Invalid Pi version directory"))?;
    let old = read_pointer();
    if current != old.current {
        let version = ActiveVersion {
            current: current.to_owned(),
            previous: (!old.current.is_empty()).then_some(old.current),
        };
        app_fs::json_store(&runtime_root().join("current.json"), &version)?;
    }
    Ok(())
}

fn active_dir() -> Result<Option<PathBuf>, AppError> {
    let name = read_pointer().current;
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return Ok(None);
    }
    let dir = runtime_root().join(name);
    Ok(ready(&dir)?.then_some(dir))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), AppError> {
    fs::create_dir_all(to)?;
    for item in fs::read_dir(from)? {
        let item = item?;
        let dest = to.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy_tree(&item.path(), &dest)?;
        } else if item.file_type()?.is_file() {
            fs::copy(item.path(), dest)?;
        } else {
            return Err(AppError::message(
                "Unexpected file type in staged Pi adapter",
            ));
        }
    }
    Ok(())
}

fn prepare_payload(bytes: &[u8], url: &str, adapter: &Path, dest: &Path) -> Result<(), AppError> {
    let staging = tempfile::tempdir_in(runtime_root())?;
    let payload = staging.path().join("runtime");
    let binary_dir = payload.join("pi");
    fs::create_dir_all(&binary_dir)?;
    if url.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| AppError::message(format!("Pi zip: {e}")))?;
        zip.extract(&binary_dir)
            .map_err(|e| AppError::message(format!("Pi extract: {e}")))?;
    } else {
        tar::Archive::new(GzDecoder::new(bytes)).unpack(&binary_dir)?;
    }
    copy_tree(adapter, &payload.join("node_modules"))?;
    if !ready(&payload)? {
        return Err(AppError::message("Pi archive is incomplete"));
    }
    fs::rename(payload, dest)?;
    Ok(())
}

fn adapter_node(
    env: &HashMap<String, String>,
) -> Result<(PathBuf, bundled::BundledAdapter), AppError> {
    bundled::bundled_spawn(ID, env).ok_or_else(|| {
        AppError::domain(
            "pi_runtime_node",
            "Pi requires Node.js 22 or later. Open Settings → Agent to set up Node.",
        )
    })
}

pub async fn prepare() -> Result<PathBuf, AppError> {
    let pin = manifest()?;
    let dest = pinned_dir(&pin);
    let _guard = PROVISION.lock().await;
    if ready(&dest)? {
        publish(&dest)?;
        return Ok(dest);
    }
    let timer = crate::core::log_util::OpTimer::start("managed_pi_prepare");
    let result = async {
        let (url, sha, size) = pin
            .assets
            .get(&format!(
                "{}-{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            ))
            .ok_or_else(|| AppError::message("Managed Pi is unavailable on this platform"))?;
        let adapter = bundled::bundled_adapter(ID)
            .filter(|adapter| adapter.version == pin.adapter_version)
            .ok_or_else(|| AppError::message("The packaged Pi ACP adapter is missing"))?;
        let source = adapter
            .entry_js
            .ancestors()
            .nth(3)
            .ok_or_else(|| AppError::message("The packaged Pi adapter path is invalid"))?
            .to_owned();
        let client = http::client_builder()
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|e| AppError::message(format!("Pi download client: {e}")))?;
        let mut response = client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| AppError::message(format!("Pi download failed: {e}")))?;
        let mut bytes = Vec::with_capacity(*size);
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| AppError::message(format!("Pi download interrupted: {e}")))?
        {
            if chunk.len() > size.saturating_sub(bytes.len()) {
                return Err(AppError::message(
                    "Pi download exceeds the pinned asset size",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        let expected = sha.clone();
        let url = url.clone();
        let target = dest.clone();
        tokio::task::spawn_blocking(move || {
            if hex::encode(Sha256::digest(&bytes)) != expected {
                return Err(AppError::domain(
                    "pi_checksum",
                    "Pi download checksum mismatch",
                ));
            }
            fs::create_dir_all(runtime_root())?;
            let _lock = app_fs::SidecarLock::acquire(&target)?;
            if !ready(&target)? {
                prepare_payload(&bytes, &url, &source, &target)?;
            }
            publish(&target)?;
            Ok(())
        })
        .await
        .map_err(|e| AppError::message(format!("Pi setup worker: {e}")))?
    }
    .await;
    match result {
        Ok(()) => {
            timer.finish_ok();
            Ok(dest)
        }
        Err(error) => {
            timer.finish_err(&error);
            Err(error)
        }
    }
}

pub async fn prepare_configured() -> Result<(), AppError> {
    let value = settings()?;
    if !value.enabled || value.base_url.is_empty() || value.models.is_empty() {
        return Err(AppError::message(
            "Enable Pi and configure a model provider in Settings → Agent",
        ));
    }
    adapter_node(&super::acp::client::local_login_shell_env())?;
    prepare().await?;
    Ok(())
}

pub async fn prepare_launch() -> Result<(), AppError> {
    if active_dir()?.is_some() {
        return Ok(());
    }
    prepare_configured().await
}

pub fn isolate_env(env: &mut HashMap<String, String>) {
    env.retain(|key, _| {
        let key = key.to_ascii_uppercase();
        !key.starts_with("PI_")
            && !key.starts_with("AGENTERO_MANAGED_PI_")
            && !matches!(key.as_str(), "NODE_OPTIONS" | "NODE_PATH" | KEY_ENV)
    });
    let home = home();
    env.insert(
        "PI_CODING_AGENT_DIR".into(),
        home.to_string_lossy().into_owned(),
    );
    env.insert("PI_OFFLINE".into(), "1".into());
    env.insert("NODE_OPTIONS".into(), String::new());
    env.insert("NODE_PATH".into(), String::new());
}

pub fn launch(env: &mut HashMap<String, String>) -> Result<(PathBuf, PathBuf), AppError> {
    let value = read_settings(&home())?;
    if !value.enabled || value.base_url.is_empty() || value.models.is_empty() {
        return Err(AppError::message(
            "Enable Pi and configure a model provider in Settings → Agent",
        ));
    }
    let dir = active_dir()?
        .ok_or_else(|| AppError::message("The managed Pi runtime has not been prepared"))?;
    let (node, _) = adapter_node(env)?;
    use agentero_core::features::managed_skills;
    managed_skills::sync_pi_home(&home(), &managed_skills::user_root())?;
    use agentero_core::features::managed_mcp;
    managed_mcp::sync_pi(&home(), managed_mcp::configured_loopback().as_deref())?;
    let pi_home = home();
    write_launch_config(&pi_home, &value)?;
    if let Some(log_dir) = crate::app::logging::diagnostics_log_dir() {
        let extensions = pi_home.join("extensions");
        fs::create_dir_all(&extensions)?;
        let script = include_bytes!("managed_pi_diagnostics.mjs");
        let path = extensions.join("agentero-diagnostics.ts");
        if fs::read(&path).ok().as_deref() != Some(script) {
            app_fs::atomic_write_with(&path, script, &app_fs::AtomicOpts::OWNER_ONLY)?;
        }
        let executable = std::env::current_exe()?;
        env.insert(
            "AGENTERO_MANAGED_PI_HOST".into(),
            crate::core::process::windows_shell_path(&executable)
                .to_string_lossy()
                .into_owned(),
        );
        env.insert(
            "AGENTERO_MANAGED_PI_LOG_DIR".into(),
            log_dir.to_string_lossy().into_owned(),
        );
    }
    env.insert(KEY_ENV.into(), value.api_key.unwrap_or_default());
    env.insert(
        "AGENTERO_MANAGED_PI_BINARY".into(),
        crate::core::process::windows_shell_path(&pi_binary(&dir))
            .to_string_lossy()
            .into_owned(),
    );
    env.insert(
        "AGENTERO_MANAGED_PI_HOME".into(),
        home().to_string_lossy().into_owned(),
    );
    Ok((
        node,
        crate::core::process::windows_shell_path(&dir.join(ADAPTER_ENTRY)),
    ))
}
