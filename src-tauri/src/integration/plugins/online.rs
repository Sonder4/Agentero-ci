//! Built-in, per-Vault connections to the official image and search APIs.

use crate::app::vault_session::VaultHolders;
use agentero_core::fs::{json_store_with, AtomicOpts};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tauri::{Emitter, Manager};

use crate::core::webview::AppWebview;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_IMAGE: usize = 12 * 1024 * 1024;
const MAX_TEXT_REPLY: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Eq, Hash, PartialEq, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OnlineProvider {
    Image,
    Search,
}

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ImageRoute {
    #[default]
    OpenAi,
    Magpie,
}

#[derive(Clone, Copy, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OnlineMode {
    Image,
    Search,
    Fetch,
    Research,
    DeepResearch,
}

impl OnlineMode {
    fn provider(self) -> OnlineProvider {
        match self {
            Self::Image => OnlineProvider::Image,
            _ => OnlineProvider::Search,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Connection {
    enabled: bool,
    api_key: String,
    #[serde(default)]
    image_route: ImageRoute,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineStatus {
    enabled: bool,
    configured: bool,
    image_route: ImageRoute,
}

#[derive(Serialize, specta::Type)]
pub struct OnlineSource {
    title: String,
    url: String,
    snippet: String,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineResult {
    text: String,
    sources: Vec<OnlineSource>,
    searched: bool,
    image: Option<String>,
}

#[derive(Default)]
pub struct OnlinePlugins {
    config: Mutex<()>,
    jobs: Mutex<HashMap<(String, OnlineProvider), Job>>,
}

struct Job {
    vault: PathBuf,
    id: Uuid,
    cancel: CancellationToken,
    image: Option<Vec<u8>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl OnlinePlugins {
    pub fn release(&self, window: &str) {
        lock(&self.jobs).retain(|(label, _), job| {
            if label != window {
                return true;
            }
            job.cancel.cancel();
            false
        });
    }

    pub fn release_vault(&self, window: &str, vault: &Path) {
        lock(&self.jobs).retain(|(label, _), job| {
            if label != window || crate::core::fs::canonicalize_best_effort(&job.vault) != vault {
                return true;
            }
            job.cancel.cancel();
            false
        });
    }
}

fn vault(window: &AppWebview, input: &str, settings: bool) -> Result<PathBuf, String> {
    let path = local_directory(input)?;
    let key = path.to_string_lossy();
    let holders = window.state::<VaultHolders>();
    if !(holders.holds(&key, window.label())
        || (settings && window.label() == "settings" && holders.holder_count(&key) > 0))
    {
        return Err("vault_changed".into());
    }
    Ok(path)
}

fn local_directory(input: &str) -> Result<PathBuf, String> {
    let path = Path::new(input);
    if !path.is_absolute() || input.starts_with("remote:") {
        return Err("local_only".into());
    }
    let path = path.canonicalize().map_err(|_| "local_only")?;
    if !path.is_dir() {
        return Err("local_only".into());
    }
    Ok(path)
}

fn config_path(vault: &Path, provider: OnlineProvider) -> PathBuf {
    let vault = crate::core::fs::canonicalize_best_effort(vault);
    let name = match provider {
        OnlineProvider::Image => "image.json",
        OnlineProvider::Search => "search.json",
    };
    agentero_core::paths::agentero_config_dir()
        .join("online-plugins")
        .join(hex::encode(Sha256::digest(
            vault.to_string_lossy().as_bytes(),
        )))
        .join(name)
}

fn connection(path: &Path) -> Result<Connection, String> {
    match std::fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| "settings_failed".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Connection::default()),
        Err(_) => Err("settings_failed".into()),
    }
}

fn status(connection: &Connection) -> OnlineStatus {
    OnlineStatus {
        enabled: connection.enabled,
        configured: !connection.api_key.is_empty(),
        image_route: connection.image_route,
    }
}

#[tauri::command]
#[specta::specta]
pub fn plugin_online_status(
    vault_path: String,
    provider: OnlineProvider,
) -> Result<OnlineStatus, String> {
    let vault = local_directory(&vault_path)?;
    Ok(status(&connection(&config_path(&vault, provider))?))
}

#[tauri::command]
#[specta::specta]
pub fn plugin_online_configure(
    window: AppWebview,
    vault_path: String,
    provider: OnlineProvider,
    enabled: bool,
    api_key: Option<String>,
    image_route: Option<ImageRoute>,
) -> Result<OnlineStatus, String> {
    if window.label() != "settings" {
        return Err("settings_only".into());
    }
    let vault = vault(&window, &vault_path, true)?;
    let state = window.state::<OnlinePlugins>();
    let _guard = lock(&state.config);
    let path = config_path(&vault, provider);
    let mut config = connection(&path)?;
    if let Some(route) = image_route.filter(|_| provider == OnlineProvider::Image) {
        if route != config.image_route {
            config.api_key.clear();
            config.image_route = route;
        }
    }
    if let Some(key) = api_key {
        let key = key.trim();
        if key.len() > 512 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("invalid_key".into());
        }
        config.api_key = key.into();
    }
    if enabled && config.api_key.is_empty() {
        return Err("missing_key".into());
    }
    config.enabled = enabled;
    std::fs::create_dir_all(path.parent().ok_or("settings_failed")?)
        .map_err(|_| "settings_failed")?;
    json_store_with(&path, &config, &AtomicOpts::OWNER_ONLY).map_err(|_| "settings_failed")?;
    lock(&state.jobs).retain(|(_, family), job| {
        if *family != provider || job.vault != vault {
            return true;
        }
        job.cancel.cancel();
        false
    });
    drop(_guard);
    let _ = window.emit("plugins:changed", ());
    Ok(status(&config))
}

#[tauri::command]
#[specta::specta]
pub async fn plugin_online_run(
    window: AppWebview,
    vault_path: String,
    mode: OnlineMode,
    job_id: String,
    input: String,
) -> Result<OnlineResult, String> {
    let path = vault(&window, &vault_path, false)?;
    let id = Uuid::parse_str(&job_id).map_err(|_| "invalid_input")?;
    let provider = mode.provider();
    let state = window.state::<OnlinePlugins>();
    let owner = (window.label().to_owned(), provider);
    let cancel = CancellationToken::new();
    let connection = {
        let _guard = lock(&state.config);
        let config = connection(&config_path(&path, provider))?;
        if !config.enabled || config.api_key.is_empty() {
            return Err("disabled".into());
        }
        let mut jobs = lock(&state.jobs);
        if jobs.get(&owner).is_some_and(|job| {
            job.image.is_none() && !job.cancel.is_cancelled() && job.vault == path
        }) {
            return Err("busy".into());
        }
        if let Some(previous) = jobs.insert(
            owner.clone(),
            Job {
                vault: path.clone(),
                id,
                cancel: cancel.clone(),
                image: None,
            },
        ) {
            previous.cancel.cancel();
        }
        config
    };
    log::info!(target: "agentero::plugin", "op start plugin_online id={id}");
    let result = tokio::select! {
        () = cancel.cancelled() => Err("cancelled".into()),
        result = request(mode, &input, &connection) => result,
    }
    .and_then(|result| {
        vault(&window, &vault_path, false)?;
        Ok(result)
    });
    let mut jobs = lock(&state.jobs);
    let Some(job) = jobs
        .get_mut(&owner)
        .filter(|job| job.id == id && !job.cancel.is_cancelled())
    else {
        log::info!(target: "agentero::plugin", "op end plugin_online id={id} code=cancelled");
        return Err("cancelled".into());
    };
    match result {
        Ok(mut result) => {
            if let Some(encoded) = result.image.take() {
                let bytes = png_bytes(&encoded);
                match bytes {
                    Ok(bytes) => {
                        job.image = Some(bytes);
                        result.image = Some(encoded);
                    }
                    Err(error) => {
                        jobs.remove(&owner);
                        log::warn!(target: "agentero::plugin", "op end plugin_online id={id} code={error}");
                        return Err(error);
                    }
                }
            } else {
                jobs.remove(&owner);
            }
            log::info!(target: "agentero::plugin", "op end plugin_online id={id} ok=true");
            Ok(result)
        }
        Err(error) => {
            jobs.remove(&owner);
            log::warn!(target: "agentero::plugin", "op end plugin_online id={id} code={error}");
            Err(error)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn plugin_online_cancel(
    window: AppWebview,
    provider: OnlineProvider,
    job_id: String,
) -> Result<(), String> {
    let id = Uuid::parse_str(&job_id).map_err(|_| "invalid_input")?;
    let state = window.state::<OnlinePlugins>();
    let mut jobs = lock(&state.jobs);
    let owner = (window.label().to_owned(), provider);
    if jobs.get(&owner).is_some_and(|job| job.id == id) {
        if let Some(job) = jobs.remove(&owner) {
            job.cancel.cancel();
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn plugin_online_save(
    window: AppWebview,
    vault_path: String,
    job_id: String,
) -> Result<String, String> {
    let vault = vault(&window, &vault_path, false)?;
    let id = Uuid::parse_str(&job_id).map_err(|_| "invalid_input")?;
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    tokio::task::spawn_blocking(move || {
        let state = app.state::<OnlinePlugins>();
        let jobs = lock(&state.jobs);
        let bytes = jobs
            .get(&(label.clone(), OnlineProvider::Image))
            .filter(|job| job.id == id && job.vault == vault)
            .and_then(|job| job.image.as_deref())
            .ok_or("result_expired")?;
        let key = crate::core::fs::canonicalize_best_effort(&vault);
        if !app
            .state::<VaultHolders>()
            .holds(&key.to_string_lossy(), &label)
        {
            return Err("vault_changed".into());
        }
        save_image(&vault, id, bytes)
    })
    .await
    .map_err(|_| "save_failed")?
}

fn save_image(vault: &Path, id: Uuid, bytes: &[u8]) -> Result<String, String> {
    let mut directory = vault.to_path_buf();
    for name in ["assets", "generated"] {
        directory.push(name);
        if let Err(error) = std::fs::create_dir(&directory) {
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err("save_failed".into());
            }
        }
        if directory.canonicalize().ok().as_ref() != Some(&directory) {
            return Err("save_failed".into());
        }
    }
    let name = format!("{id}.png");
    let mut staged = tempfile::Builder::new()
        .suffix(".tmp")
        .tempfile_in(&directory)
        .map_err(|_| "save_failed")?;
    staged.write_all(bytes).map_err(|_| "save_failed")?;
    staged
        .persist_noclobber(directory.join(&name))
        .map_err(|_| "save_failed")?;
    Ok(format!("assets/generated/{name}"))
}

async fn request(
    mode: OnlineMode,
    input: &str,
    connection: &Connection,
) -> Result<OnlineResult, String> {
    let input = input.trim();
    let limit = match mode {
        OnlineMode::Search => 128,
        OnlineMode::Fetch => 2048,
        OnlineMode::Image => 4000,
        _ => 2000,
    };
    if input.is_empty() || input.chars().count() > limit {
        return Err("invalid_input".into());
    }
    let magpie = matches!(mode, OnlineMode::Image) && connection.image_route == ImageRoute::Magpie;
    let (url, payload) = match mode {
        OnlineMode::Image if magpie => (
            "http://127.0.0.1:3425/v1/images/generations",
            json!({"model":"codex/gpt-image-2.5","prompt":input,"n":1,"size":"1024x1024","output_format":"png","response_format":"b64_json"}),
        ),
        OnlineMode::Image => (
            "https://api.openai.com/v1/images/generations",
            json!({"model":"gpt-image-2.5-flare","prompt":input,"n":1,"size":"1024x1024","quality":"medium","output_format":"png"}),
        ),
        OnlineMode::Search => (
            "https://api.deepseek.com/v1/tools/search",
            json!({"query":input,"count":10,"need_content":false}),
        ),
        OnlineMode::Fetch => {
            let url = public_url(input).ok_or("invalid_url")?;
            (
                "https://api.deepseek.com/v1/tools/fetch",
                json!({"url":url.as_str()}),
            )
        }
        OnlineMode::Research | OnlineMode::DeepResearch => (
            "https://api.deepseek.com/responses",
            json!({"model":"deepseek-flash","input":input,"tools":[{"type":"deepseek_web_search"}],"reasoning":{"effort":if matches!(mode, OnlineMode::DeepResearch) { "high" } else { "none" }},"max_output_tokens":4096}),
        ),
    };
    let mut client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(360));
    if magpie {
        client = client.no_proxy();
    }
    let response = client
        .build()
        .map_err(|_| "network")?
        .post(url)
        .bearer_auth(&connection.api_key)
        .json(&payload)
        .send()
        .await
        .map_err(network_error)?;
    let maximum = if mode.provider() == OnlineProvider::Image {
        MAX_IMAGE * 4 / 3 + 4096
    } else {
        MAX_TEXT_REPLY
    };
    let mut response = response;
    match response.status().as_u16() {
        200..=299 => (),
        401 | 403 => return Err("unauthorized".into()),
        402 => return Err("balance".into()),
        429 => return Err("rate_limit".into()),
        400..=499 => return Err("request_rejected".into()),
        _ => return Err("provider_error".into()),
    }
    if response
        .content_length()
        .is_some_and(|len| len > maximum as u64)
    {
        return Err("result_too_large".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if body.len() + chunk.len() > maximum {
            return Err("result_too_large".into());
        }
        body.extend_from_slice(&chunk);
    }
    let data: Value = serde_json::from_slice(&body).map_err(|_| "invalid_result")?;
    parse(mode, &data)
}

fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "timeout"
    } else {
        "network"
    }
    .into()
}

fn parse(mode: OnlineMode, data: &Value) -> Result<OnlineResult, String> {
    let mut result = OnlineResult {
        text: String::new(),
        sources: Vec::new(),
        searched: false,
        image: None,
    };
    match mode {
        OnlineMode::Image => {
            result.image = Some(
                data["data"][0]["b64_json"]
                    .as_str()
                    .ok_or("invalid_result")?
                    .into(),
            );
        }
        OnlineMode::Search => {
            result.searched = true;
            for hit in data["results"].as_array().ok_or("invalid_result")? {
                push_source(&mut result.sources, hit);
            }
        }
        OnlineMode::Fetch => {
            result.text = data["content"]
                .as_str()
                .ok_or("invalid_result")?
                .chars()
                .take(24_000)
                .collect();
        }
        OnlineMode::Research | OnlineMode::DeepResearch => {
            if data["status"] != "completed" {
                return Err("incomplete".into());
            }
            for item in data["output"].as_array().ok_or("invalid_result")? {
                if item["type"] == "web_search_call" && item["status"] == "completed" {
                    result.searched = true;
                    for hit in list(&item["action"]["sources"]) {
                        push_source(&mut result.sources, hit);
                    }
                }
                if item["type"] == "message" {
                    for block in list(&item["content"])
                        .iter()
                        .filter(|block| block["type"] == "output_text")
                    {
                        if let Some(text) = block["text"].as_str() {
                            result.text.push_str(text);
                            result.text.push('\n');
                        }
                        for annotation in list(&block["annotations"])
                            .iter()
                            .filter(|annotation| annotation["type"] == "url_citation")
                        {
                            push_source(&mut result.sources, annotation);
                        }
                    }
                }
            }
            if result.text.trim().is_empty() {
                return Err("invalid_result".into());
            }
        }
    }
    Ok(result)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn push_source(sources: &mut Vec<OnlineSource>, value: &Value) {
    let Some(url) = value["url"]
        .as_str()
        .and_then(public_url)
        .map(|url| url.to_string())
    else {
        return;
    };
    if sources.len() >= 30 || sources.iter().any(|source| source.url == url) {
        return;
    }
    let text = |key, fallback, limit: usize| {
        value[key]
            .as_str()
            .unwrap_or(fallback)
            .chars()
            .take(limit)
            .collect()
    };
    sources.push(OnlineSource {
        title: text("title", &url, 300),
        snippet: text("snippet", "", 1200),
        url,
    });
}

fn public_url(input: &str) -> Option<url::Url> {
    let url = url::Url::parse(input).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    // The vendor performs the fetch. Restrict the input to public DNS names;
    // its own egress protection checks DNS answers and redirects.
    match url.host()? {
        url::Host::Domain(host)
            if host.contains('.')
                && ![".localhost", ".local", ".internal"]
                    .iter()
                    .any(|suffix| host.trim_end_matches('.').ends_with(suffix)) =>
        {
            Some(url)
        }
        _ => None,
    }
}

fn png_bytes(encoded: &str) -> Result<Vec<u8>, String> {
    let bytes = STANDARD.decode(encoded).map_err(|_| "invalid_result")?;
    if bytes.len() > MAX_IMAGE {
        return Err("result_too_large".into());
    }
    if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR") {
        return Err("invalid_result".into());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 16_000_000 {
        return Err("invalid_result".into());
    }
    Ok(bytes)
}
