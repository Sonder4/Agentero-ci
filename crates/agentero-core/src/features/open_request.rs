//! Deep-link / second-instance vault open requests (tauri-free core).
//!
//! Paths to open arrive via:
//! 1. `agentero://open?path=…` deep link / second-instance argv
//! 2. **CLI request file** (`…/agentero/cli-open-request.json`) — reliable when
//!    deep-link is unregistered (dev) or a second GUI process would miss the
//!    window the user is looking at
//! 3. **Bare directory argv** — OS shell integrations (Finder Quick Action,
//!    Explorer context menu) pass the folder path directly
//!
//! The same request-file / `agentero://ui` deep-link plumbing also carries
//! generic workspace **UI actions** (`open-paper` / `open-path` / `open-window`
//! / `close-path`) as [`UiRequestPayload`] — the CLI-side of Herdr-like window
//! management.
//!
//! The desktop Host (`agentero_lib::features::open_request`) adds the Tauri
//! side: fs-scope extension, pending-request caching, event emit, and window
//! focus on top of these pure parsing/validation/request-file helpers.

use crate::error::AppError;
use crate::paths::agentero_config_dir;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;
use uuid::Uuid;

pub const EVENT_VAULT_OPEN_REQUEST: &str = "vault:open-request";
/// Generic workspace UI action request (open paper / path / window, close path).
pub const EVENT_UI_REQUEST: &str = "ui:request";

pub const UI_ACTION_OPEN_PAPER: &str = "open-paper";
pub const UI_ACTION_OPEN_PATH: &str = "open-path";
pub const UI_ACTION_OPEN_WINDOW: &str = "open-window";
pub const UI_ACTION_CLOSE_PATH: &str = "close-path";
pub const UI_ACTION_SPLIT: &str = "split";
pub const UI_ACTION_CHATGPT: &str = "chatgpt";
/// Wait for a control to appear or disappear; `path` carries [`UiWaitSpec`].
pub const UI_ACTION_WAIT: &str = "wait";
/// Set a slider value; `path` carries [`UiSlideSpec`].
pub const UI_ACTION_SLIDE: &str = "slide";
/// Reveal a rendered control without activating it.
pub const UI_ACTION_SCROLL: &str = "scroll";
/// Judge controls once against [`UiWaitSpec`] predicates (`once` is set).
pub const UI_ACTION_ASSERT: &str = "assert";
/// Capture the native window to a PNG next to the request file.
pub const UI_ACTION_SCREENSHOT: &str = "screenshot";
/// Export a finished PDF translation from a rendered reader.
pub const UI_ACTION_PDF_EXPORT: &str = "pdf-export";
/// Wait until the Host job queue stays empty; `path` carries [`UiIdleSpec`].
/// Answered by the Host itself, not by a renderer.
pub const UI_ACTION_WAIT_IDLE: &str = "wait-idle";
const CHATGPT_UI_REQUEST_MAX_BYTES: usize = 24 * 1024 * 1024;
pub const LOCAL_UI_ACTIONS: &[&str] = &[
    "actions",
    "shortcut",
    "command",
    "click",
    UI_ACTION_SCROLL,
    "key",
    "fill",
    UI_ACTION_WAIT,
    UI_ACTION_ASSERT,
    UI_ACTION_SLIDE,
    UI_ACTION_SCREENSHOT,
    UI_ACTION_PDF_EXPORT,
    UI_ACTION_WAIT_IDLE,
    UI_ACTION_CHATGPT,
];

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPdfExportSpec {
    pub out: String,
    pub bilingual: bool,
    pub occurrence: Option<usize>,
}

/// Longest `ui wait` the desktop will honour.
pub const UI_WAIT_MAX_MS: u64 = 120_000;

/// `ui wait` / `ui assert` arguments, JSON-encoded in [`UiRequestPayload::path`].
/// Predicates are skipped when empty, so a plain `ui wait` serializes as before.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiWaitSpec {
    /// Action id or label, matched like `ui click`.
    pub target: String,
    /// Wait until no visible control matches.
    #[serde(default)]
    pub gone: bool,
    pub timeout_ms: u64,
    /// `--state key=value` pairs; every pair must hold (string comparison).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, String>,
    /// The control's name or value must contain this substring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Exact number of satisfying controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Only the Nth match (1-based) is judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
    /// Only controls inside the viewport count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_viewport: bool,
    /// Judge once instead of polling (`ui assert`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
}

/// State keys a `--state` predicate may name (docs/backend/cli.md).
pub const UI_STATE_KEYS: &[&str] = &[
    "checked", "selected", "expanded", "pressed", "focused", "disabled", "value", "min", "max",
    "step",
];

/// `ui wait --idle` arguments, JSON-encoded in [`UiRequestPayload::path`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiIdleSpec {
    pub timeout_ms: u64,
}

/// `ui slide` arguments, JSON-encoded in [`UiRequestPayload::path`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiSlideSpec {
    /// Action id or label, matched like `ui click`.
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
    /// A number, `min`, `max`, or a signed step count such as `+3` / `-2`.
    pub value: String,
}

/// `ui screenshot` options, JSON-encoded in [`UiRequestPayload::path`].
///
/// The default sends no path, so apps that predate the options still accept
/// a plain screenshot request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiScreenshotSpec {
    /// Report `window_minimized` instead of restoring a minimized window.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_restore: bool,
}

impl UiScreenshotSpec {
    /// Options carried by a request; `None` when the path is not a valid spec.
    pub fn from_request(path: Option<&str>) -> Option<Self> {
        match path {
            None => Some(Self::default()),
            Some(spec) => serde_json::from_str(spec).ok(),
        }
    }

    /// Request path for these options; the defaults send none.
    pub fn to_path(&self) -> Option<String> {
        (*self != Self::default())
            .then(|| serde_json::to_string(self).expect("screenshot spec serializes"))
    }
}

impl UiWaitSpec {
    fn is_valid(&self) -> bool {
        valid_control_target(&self.target)
            && (1..=UI_WAIT_MAX_MS).contains(&self.timeout_ms)
            && self.state.len() <= UI_STATE_KEYS.len()
            && self
                .state
                .iter()
                .all(|(key, value)| UI_STATE_KEYS.contains(&key.as_str()) && value.len() <= 200)
            && self
                .text
                .as_ref()
                .is_none_or(|text| !text.is_empty() && text.len() <= 200)
            && self.occurrence.is_none_or(|n| n >= 1)
            && !(self.gone && self.count.is_some())
    }
}

impl UiIdleSpec {
    fn is_valid(&self) -> bool {
        (1..=UI_WAIT_MAX_MS).contains(&self.timeout_ms)
    }
}

impl UiSlideSpec {
    fn is_valid(&self) -> bool {
        let value = self.value.trim();
        // `+N` / `-N` with digits only is a step count (the frontend reads it
        // the same way), never an absolute value; write `-3.0` for a value.
        let steps = value
            .strip_prefix('+')
            .or_else(|| value.strip_prefix('-'))
            .filter(|count| !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()));
        let valid_value = match steps {
            Some(count) => count
                .parse::<u32>()
                .is_ok_and(|count| (1..=10_000).contains(&count)),
            None => {
                matches!(value, "min" | "max") || value.parse::<f64>().is_ok_and(f64::is_finite)
            }
        };
        valid_control_target(&self.target)
            && self.occurrence.is_none_or(|index| index > 0)
            && valid_value
    }
}

fn valid_control_target(target: &str) -> bool {
    target.len() <= 4096 && !target.trim().is_empty() && !target.chars().any(char::is_control)
}

/// Dockview split directions accepted by [`UI_ACTION_SPLIT`].
pub const SPLIT_DIRECTIONS: &[&str] = &["left", "right", "above", "below", "within"];

/// Written by headless CLI; consumed by the running desktop Host.
const CLI_OPEN_REQUEST_FILE: &str = "cli-open-request.json";
/// CLI UI-action request file (`agentero paper open` / `agentero ui …`).
const CLI_UI_REQUEST_FILE: &str = "cli-ui-request.json";
/// Ignore stale requests older than this (seconds).
const CLI_OPEN_REQUEST_MAX_AGE_SECS: u64 = 120;

/// Last validated open path waiting for the frontend to consume.
#[derive(Default)]
pub struct PendingVaultOpen {
    state: Mutex<VaultOpenState>,
}

#[derive(Default)]
struct VaultOpenState {
    path: Option<String>,
    latest_delivery: Option<(u64, Uuid)>,
    last_legacy: Option<(PathBuf, std::time::Instant)>,
}

impl PendingVaultOpen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn publish(&self, request: &VaultOpenRequest, path: String) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(delivery) = request.issued_at.zip(request.delivery_id) {
            if state
                .latest_delivery
                .is_some_and(|latest| delivery <= latest)
            {
                return false;
            }
            state.latest_delivery = Some(delivery);
        } else {
            let now = std::time::Instant::now();
            if state
                .last_legacy
                .as_ref()
                .is_some_and(|(previous, accepted)| {
                    previous == &request.path && now.duration_since(*accepted).as_secs() < 1
                })
            {
                return false;
            }
            state.last_legacy = Some((request.path.clone(), now));
        }
        state.path = Some(path);
        true
    }

    pub fn take(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|mut state| state.path.take())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultOpenRequest {
    pub path: PathBuf,
    pub delivery_id: Option<Uuid>,
    /// Unix timestamp in microseconds, used to reject late fallback deliveries.
    pub issued_at: Option<u64>,
}

impl VaultOpenRequest {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            delivery_id: Some(Uuid::new_v4()),
            issued_at: Some(unix_micros()),
        }
    }

    pub fn legacy(path: PathBuf) -> Self {
        Self {
            path,
            delivery_id: None,
            issued_at: None,
        }
    }
}

fn unix_time() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn unix_micros() -> u64 {
    u64::try_from(unix_time().as_micros()).unwrap_or(u64::MAX)
}

#[derive(specta::Type, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultOpenPayload {
    pub path: String,
}

/// Most UI requests kept while no renderer drains the queue.
const MAX_PENDING_UI_REQUESTS: usize = 32;

/// Validated UI requests waiting for the frontend to consume.
#[derive(Default)]
pub struct PendingUiRequest {
    pending: Mutex<VecDeque<UiRequestPayload>>,
}

impl PendingUiRequest {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a request; when full, the oldest request is dropped and logged.
    pub fn set(&self, payload: UiRequestPayload) {
        if let Ok(mut guard) = self.pending.lock() {
            if guard.len() >= MAX_PENDING_UI_REQUESTS {
                if let Some(dropped) = guard.pop_front() {
                    log::warn!(
                        target: "agentero::op",
                        "ui request queue full; dropped action={}",
                        dropped.action
                    );
                }
            }
            guard.push_back(payload);
        }
    }

    pub fn take(&self) -> Option<UiRequestPayload> {
        self.pending.lock().ok().and_then(|mut g| g.pop_front())
    }
}

/// One workspace UI action for the desktop App, dispatched by `action`.
///
/// `vault_path` is the absolute Vault root and `path` is the Vault-relative
/// target (paper folder, note, file). `window` selects a native child window.
/// Together these address a Dockview panel or window without the Host needing
/// to know the frontend's tab registry.
#[derive(specta::Type, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRequestPayload {
    /// `open-paper` | `open-path` | `open-window` | `close-path` | `split`.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// `split` direction (`left` | `right` | `above` | `below` | `within`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// `split` reference panel (Vault-relative path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    // Shared by CLI delivery channels. The Host consumes it before emitting.
    #[specta(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<uuid::Uuid>,
}

impl UiRequestPayload {
    pub fn with_delivery_id(mut self) -> Self {
        self.delivery_id = Some(uuid::Uuid::new_v4());
        self
    }

    pub fn open_paper(vault_path: String, path: String) -> Self {
        Self::with_path(UI_ACTION_OPEN_PAPER, vault_path, path)
    }

    pub fn open_path(vault_path: String, path: String) -> Self {
        Self::with_path(UI_ACTION_OPEN_PATH, vault_path, path)
    }

    pub fn close_path(vault_path: String, path: String) -> Self {
        Self::with_path(UI_ACTION_CLOSE_PATH, vault_path, path)
    }

    pub fn open_window(window: String, section: Option<String>) -> Self {
        Self {
            action: UI_ACTION_OPEN_WINDOW.into(),
            vault_path: None,
            path: None,
            window: Some(window),
            section,
            direction: None,
            reference: None,
            delivery_id: None,
        }
    }

    pub fn split(
        vault_path: String,
        path: Option<String>,
        reference: Option<String>,
        direction: Option<String>,
    ) -> Self {
        Self {
            action: UI_ACTION_SPLIT.into(),
            vault_path: Some(vault_path),
            path,
            window: None,
            section: None,
            direction,
            reference,
            delivery_id: None,
        }
    }

    pub fn local_action(
        action: &str,
        target: Option<String>,
        window: String,
        occurrence: Option<usize>,
    ) -> Self {
        Self {
            action: action.into(),
            vault_path: None,
            path: target,
            window: Some(window),
            section: occurrence.map(|index| index.to_string()),
            direction: None,
            reference: Some(uuid::Uuid::new_v4().to_string()),
            delivery_id: None,
        }
    }

    fn with_path(action: &str, vault_path: String, path: String) -> Self {
        Self {
            action: action.into(),
            vault_path: Some(vault_path),
            path: Some(path),
            window: None,
            section: None,
            direction: None,
            reference: None,
            delivery_id: None,
        }
    }
}

/// Validate + canonicalize a UI request (absolute Vault dir, Vault-relative path).
pub fn validate_ui_request(mut req: UiRequestPayload) -> Result<UiRequestPayload, AppError> {
    match req.action.as_str() {
        UI_ACTION_OPEN_PAPER | UI_ACTION_OPEN_PATH | UI_ACTION_CLOSE_PATH => {
            let vault = req
                .vault_path
                .take()
                .ok_or_else(|| AppError::message("vault path is required"))?;
            let canonical = validate_open_dir(Path::new(&vault))?;
            let path = normalize_vault_rel(req.path.as_deref().unwrap_or(""))?;
            req.vault_path = Some(canonical.to_string_lossy().into_owned());
            req.path = Some(path);
            Ok(req)
        }
        UI_ACTION_OPEN_WINDOW => {
            let window = req
                .window
                .take()
                .map(|w| w.trim().to_string())
                .filter(|w| !w.is_empty())
                .ok_or_else(|| AppError::message("window is required"))?;
            req.window = Some(window);
            req.section = req
                .section
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Ok(req)
        }
        UI_ACTION_SPLIT => {
            let vault = req
                .vault_path
                .take()
                .ok_or_else(|| AppError::message("vault path is required"))?;
            let canonical = validate_open_dir(Path::new(&vault))?;
            req.vault_path = Some(canonical.to_string_lossy().into_owned());
            req.path = normalize_opt_rel(req.path.take())?;
            req.reference = normalize_opt_rel(req.reference.take())?;
            req.direction = Some(match req.direction.take() {
                Some(d) => {
                    let d = d.trim().to_ascii_lowercase();
                    // Accept Herdr-style `up`/`down` as aliases for dockview's
                    // `above`/`below`, then keep only canonical values.
                    let canonical = match d.as_str() {
                        "up" => "above",
                        "down" => "below",
                        other => other,
                    };
                    if !SPLIT_DIRECTIONS.contains(&canonical) {
                        return Err(AppError::message(format!(
                            "unsupported split direction: {d} (expected {})",
                            SPLIT_DIRECTIONS.join(", ")
                        )));
                    }
                    canonical.to_string()
                }
                None => "right".to_string(),
            });
            Ok(req)
        }
        other => Err(AppError::message(format!("unsupported ui action: {other}"))),
    }
}

/// Normalize an optional Vault-relative path (`None` when absent/blank).
fn normalize_opt_rel(value: Option<String>) -> Result<Option<String>, AppError> {
    match value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        Some(v) => Ok(Some(normalize_vault_rel(&v)?)),
        None => Ok(None),
    }
}

/// Build the `agentero://ui?action=…` deep link for a UI request.
pub fn ui_deep_link_url(req: &UiRequestPayload) -> String {
    let mut url = Url::parse("agentero://ui").expect("static ui url");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("action", &req.action);
        if let Some(v) = req.vault_path.as_deref() {
            q.append_pair("vault", v);
        }
        if let Some(v) = req.path.as_deref() {
            q.append_pair("path", v);
        }
        if let Some(v) = req.window.as_deref() {
            q.append_pair("window", v);
        }
        if let Some(v) = req.section.as_deref() {
            q.append_pair("section", v);
        }
        if let Some(v) = req.direction.as_deref() {
            q.append_pair("direction", v);
        }
        if let Some(v) = req.reference.as_deref() {
            q.append_pair("reference", v);
        }
        if let Some(id) = req.delivery_id {
            q.append_pair("deliveryId", &id.to_string());
        }
    }
    url.to_string()
}

/// Parse `agentero://ui?action=…` into a validated [`UiRequestPayload`].
pub fn parse_ui_url(raw: &str) -> Result<UiRequestPayload, AppError> {
    let url = Url::parse(raw).map_err(|e| AppError::message(format!("invalid ui URL: {e}")))?;
    if url.scheme() != "agentero" {
        return Err(AppError::message(format!(
            "unsupported URL scheme: {}",
            url.scheme()
        )));
    }
    let host = url.host_str().unwrap_or("");
    let path_seg = url.path().trim_matches('/');
    if !(host.eq_ignore_ascii_case("ui") || path_seg.eq_ignore_ascii_case("ui")) {
        return Err(AppError::message(format!(
            "unsupported agentero URL action: {}",
            if host.is_empty() { path_seg } else { host }
        )));
    }
    let param = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
            .filter(|s| !s.trim().is_empty())
    };
    let action = param("action").ok_or_else(|| AppError::message("ui URL missing action query"))?;
    if LOCAL_UI_ACTIONS.contains(&action.as_str()) {
        return Err(AppError::message("UI controls require a local CLI request"));
    }
    // Structural parse only; `handle_ui_request` validates (and surfaces errors).
    Ok(UiRequestPayload {
        action,
        vault_path: param("vault"),
        path: param("path"),
        window: param("window"),
        section: param("section"),
        direction: param("direction"),
        reference: param("reference"),
        delivery_id: param("deliveryId")
            .map(|id| uuid::Uuid::parse_str(&id))
            .transpose()
            .map_err(|_| AppError::message("invalid UI delivery ID"))?,
    })
}

/// Normalize a Vault-relative path, rejecting absolute paths and any `..`
/// escape. Returns `/`-separated segments joined without a leading slash.
pub fn normalize_vault_rel(rel: &str) -> Result<String, AppError> {
    let raw = rel.trim().replace('\\', "/");
    if raw.trim_matches('/').is_empty() {
        return Err(AppError::message("vault-relative path is required"));
    }
    if Path::new(&raw).is_absolute() {
        return Err(AppError::message(format!(
            "path must be vault-relative: {rel}"
        )));
    }
    let trimmed = raw.trim_matches('/');
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return Err(AppError::message("path must not escape the vault")),
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err(AppError::message("vault-relative path is required"));
    }
    Ok(parts.join("/"))
}

/// Parse `agentero://open?path=` (or `agentero:open?path=` variants).
pub fn parse_open_url(raw: &str) -> Result<VaultOpenRequest, AppError> {
    let url = Url::parse(raw).map_err(|e| AppError::message(format!("invalid open URL: {e}")))?;
    let scheme = url.scheme();
    if scheme != "agentero" {
        return Err(AppError::message(format!(
            "unsupported URL scheme: {scheme}"
        )));
    }
    // `agentero://open?path=` → host "open"
    let host = url.host_str().unwrap_or("");
    let path_seg = url.path().trim_matches('/');
    let is_open = host.eq_ignore_ascii_case("open") || path_seg.eq_ignore_ascii_case("open");
    if !is_open {
        return Err(AppError::message(format!(
            "unsupported agentero URL action: {}",
            if host.is_empty() { path_seg } else { host }
        )));
    }
    let path = url
        .query_pairs()
        .find(|(k, _)| k == "path")
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::message("open URL missing path query"))?;
    let delivery_id = url
        .query_pairs()
        .find(|(key, _)| key == "deliveryId")
        .and_then(|(_, value)| Uuid::parse_str(&value).ok());
    let now = unix_micros();
    let issued_at = url
        .query_pairs()
        .find(|(key, _)| key == "issuedAt")
        .and_then(|(_, value)| value.parse::<u64>().ok());
    if issued_at.is_some_and(|time| now.abs_diff(time) > CLI_OPEN_REQUEST_MAX_AGE_SECS * 1_000_000)
    {
        return Err(AppError::message("stale vault open URL"));
    }
    Ok(VaultOpenRequest {
        path: PathBuf::from(path),
        delivery_id,
        issued_at,
    })
}

/// Validate a local absolute directory for vault open (no AppHandle required).
///
/// Deep-link / second-instance paths must be absolute so resolution does not
/// depend on the App process CWD. Relative paths are rejected even if they
/// would resolve under the current working directory.
pub fn validate_open_dir(path: &Path) -> Result<PathBuf, AppError> {
    let trimmed = path.to_string_lossy();
    if trimmed.trim().is_empty() {
        return Err(AppError::message("path is required"));
    }
    if !path.is_absolute() {
        return Err(AppError::message(format!(
            "path must be absolute: {}",
            path.display()
        )));
    }
    if !path.exists() {
        return Err(AppError::message(format!(
            "path does not exist: {}",
            path.display()
        )));
    }
    if !path.is_dir() {
        return Err(AppError::message(format!(
            "path is not a directory: {}",
            path.display()
        )));
    }
    path.canonicalize()
        .map(|canonical| dunce::simplified(&canonical).to_path_buf())
        .map_err(|e| AppError::message(format!("failed to resolve path: {e}")))
}

/// Collect open requests from argv: `agentero://` URLs plus at most one bare
/// directory path. Skips argv[0] and flag-like args (`-` prefix, e.g. WebView2
/// switches); a directory candidate must be an absolute existing directory, so
/// stray args (e.g. the forwarded exe path on Windows) are ignored.
pub fn collect_open_args(argv: &[String]) -> (Vec<String>, Option<PathBuf>) {
    let mut urls = Vec::new();
    let mut dir = None;
    for (idx, arg) in argv.iter().enumerate() {
        if idx == 0 {
            continue;
        }
        if arg.starts_with("agentero://") || arg.starts_with("agentero:") {
            urls.push(arg.clone());
            continue;
        }
        if dir.is_none() && !arg.starts_with('-') {
            let candidate = PathBuf::from(arg);
            if candidate.is_absolute() && candidate.is_dir() {
                dir = Some(candidate);
            }
        }
    }
    (urls, dir)
}

// --- CLI ↔ Host request file (primary reliability path) --------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CliOpenRequestFile {
    #[serde(flatten)]
    request: VaultOpenRequest,
    /// Unix epoch seconds when the CLI wrote the request.
    ts: u64,
}

/// Absolute path of the CLI open-request file.
pub fn cli_open_request_path() -> PathBuf {
    agentero_config_dir().join(CLI_OPEN_REQUEST_FILE)
}

/// CLI (and tests): ask any running desktop Host to open `absolute_path`.
pub fn write_cli_open_request(request: &VaultOpenRequest) -> Result<PathBuf, AppError> {
    validate_open_dir(&request.path)?;
    let file = cli_open_request_path();
    let _lock = crate::fs::SidecarLock::acquire(&file)?;
    if std::fs::read_to_string(&file)
        .ok()
        .and_then(|raw| serde_json::from_str::<CliOpenRequestFile>(&raw).ok())
        .is_some_and(|pending| pending.request.issued_at > request.issued_at)
    {
        return Ok(file);
    }
    let body = CliOpenRequestFile {
        request: request.clone(),
        ts: unix_time().as_secs(),
    };
    let json = serde_json::to_string_pretty(&body)
        .map_err(|e| AppError::message(format!("serialize open request: {e}")))?;
    // Atomic replacement through the shared sibling-temp helper.
    crate::fs::atomic_write(&file, json.as_bytes())?;
    Ok(file)
}

/// Read + delete a fresh CLI open request, if any.
pub fn take_cli_open_request_file() -> Option<VaultOpenRequest> {
    let file = cli_open_request_path();
    if !file.is_file() {
        return None;
    }
    let _lock = crate::fs::SidecarLock::acquire(&file).ok()?;
    let raw = std::fs::read_to_string(&file).ok()?;
    std::fs::remove_file(&file).ok()?;
    let req: CliOpenRequestFile = serde_json::from_str(&raw).ok()?;
    let now = unix_time().as_secs();
    if now.saturating_sub(req.ts) > CLI_OPEN_REQUEST_MAX_AGE_SECS {
        log::info!(
            target: "agentero::op",
            "ignore stale cli open request age_s={}",
            now.saturating_sub(req.ts)
        );
        return None;
    }
    if req.request.path.is_absolute() && req.request.path.is_dir() {
        Some(req.request)
    } else {
        None
    }
}

/// Deletion acknowledges receipt. Replacement means a newer open superseded it.
pub fn cli_open_request_claimed(file: &Path, delivery_id: Option<Uuid>) -> bool {
    match std::fs::read_to_string(file) {
        Ok(raw) => serde_json::from_str::<CliOpenRequestFile>(&raw)
            .is_ok_and(|body| body.request.delivery_id != delivery_id),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

// --- CLI ↔ Host request file: UI actions -----------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CliUiRequestFile {
    #[serde(flatten)]
    request: UiRequestPayload,
    /// Unix epoch seconds when the CLI wrote the request.
    ts: u64,
}

fn local_ui_dir() -> PathBuf {
    agentero_config_dir().join("cli-ui-actions")
}

fn local_ui_id(req: &UiRequestPayload) -> Result<uuid::Uuid, AppError> {
    let id = req
        .reference
        .as_deref()
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .ok_or_else(|| AppError::message("invalid local UI request id"))?;
    let window = req.window.as_deref().unwrap_or("");
    if !(window == "main"
        || window == "settings"
        || window.starts_with("agentero-")
        || window.starts_with("doc-")
        || window.starts_with("feature-"))
        || window.len() > 100
        || !window
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
    {
        return Err(AppError::message("invalid Agentero window label"));
    }
    // Name the unsupported option (serde's `unknown field ...`), so a newer
    // CLI talking to this app learns which one it does not know.
    if let (UI_ACTION_SCREENSHOT, Some(spec)) = (req.action.as_str(), req.path.as_deref()) {
        serde_json::from_str::<UiScreenshotSpec>(spec).map_err(|error| {
            AppError::message(format!("unsupported screenshot options: {error}"))
        })?;
    }
    let valid_target = match req.action.as_str() {
        "actions" => req.path.is_none(),
        UI_ACTION_SCREENSHOT => UiScreenshotSpec::from_request(req.path.as_deref()).is_some(),
        UI_ACTION_PDF_EXPORT => req.path.as_deref().is_some_and(|raw| {
            raw.len() <= 4096
                && serde_json::from_str::<UiPdfExportSpec>(raw)
                    .is_ok_and(|spec| !spec.out.trim().is_empty() && spec.occurrence != Some(0))
        }),
        UI_ACTION_WAIT | UI_ACTION_ASSERT => req.path.as_deref().is_some_and(|spec| {
            serde_json::from_str::<UiWaitSpec>(spec).is_ok_and(|spec| spec.is_valid())
        }),
        UI_ACTION_WAIT_IDLE => req.path.as_deref().is_some_and(|spec| {
            serde_json::from_str::<UiIdleSpec>(spec).is_ok_and(|spec| spec.is_valid())
        }),
        UI_ACTION_SLIDE => req.path.as_deref().is_some_and(|spec| {
            serde_json::from_str::<UiSlideSpec>(spec).is_ok_and(|spec| spec.is_valid())
        }),
        UI_ACTION_CHATGPT => req
            .path
            .as_deref()
            .is_some_and(|target| window == "main" && target.len() <= CHATGPT_UI_REQUEST_MAX_BYTES),
        "fill" => req.path.as_deref().is_some_and(|value| value.len() <= 4096),
        _ => req.path.as_deref().is_some_and(valid_control_target),
    };
    if !valid_target {
        return Err(AppError::message("invalid or missing UI action target"));
    }
    if req.section.as_ref().is_some_and(|index| {
        !matches!(req.action.as_str(), "click" | UI_ACTION_SCROLL)
            || index.parse::<usize>().ok().is_none_or(|index| index == 0)
    }) {
        return Err(AppError::message(
            "control occurrence must be a positive integer",
        ));
    }
    if req
        .direction
        .as_deref()
        .is_some_and(|button| req.action != "click" || button != "right")
    {
        return Err(AppError::message("invalid UI mouse button"));
    }
    Ok(id)
}

pub fn write_local_ui_request(req: &UiRequestPayload) -> Result<PathBuf, AppError> {
    let id = local_ui_id(req)?;
    let dir = local_ui_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{id}.request"));
    crate::fs::atomic_write(&path, &serde_json::to_vec(req).map_err(AppError::from)?)?;
    Ok(path)
}

pub fn take_local_ui_requests() -> Vec<UiRequestPayload> {
    take_local_ui_requests_in(&local_ui_dir())
}

fn take_local_ui_requests_in(dir: &Path) -> Vec<UiRequestPayload> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut requests = Vec::new();
    for entry in entries.flatten().take(256) {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let extension = path.extension().and_then(|ext| ext.to_str());
        if entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age.as_secs() > CLI_OPEN_REQUEST_MAX_AGE_SECS)
        {
            if matches!(extension, Some("request" | "accepted" | "response" | "png")) {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        if extension != Some("request") {
            continue;
        }
        let raw = std::fs::read_to_string(&path);
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        let Ok(raw) = raw else { continue };
        let Ok(req) = serde_json::from_str::<UiRequestPayload>(&raw) else {
            continue;
        };
        if !LOCAL_UI_ACTIONS.contains(&req.action.as_str()) {
            continue;
        }
        // Only a request whose id names its own file is answered.
        let Some(id) = req
            .reference
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok())
            .filter(|id| path == entry.path().with_file_name(format!("{id}.request")))
        else {
            continue;
        };
        match local_ui_id(&req) {
            Ok(_) => requests.push(req),
            Err(error) => reject_local_ui_request(dir, id, &req.action, &error),
        }
    }
    requests
}

/// Answers a request this app cannot run (for example an option added by a
/// newer CLI) with `invalid_argument`, so the CLI reports the reason at once
/// instead of waiting for `no_ack`.
fn reject_local_ui_request(dir: &Path, id: Uuid, action: &str, error: &AppError) {
    log::warn!(
        target: "agentero::op",
        "reject local ui request id={id} action={action} error={error}"
    );
    let response = serde_json::json!({
        "error": format!("Agentero cannot run this {action} request: {error}"),
        "code": "invalid_argument",
    });
    let _ = write_local_ui_response_in(dir, id, &response.to_string());
}

/// Where the Host writes the PNG for a `ui screenshot` request; the CLI moves
/// it to the requested output. Unclaimed files expire with stale requests.
pub fn local_ui_screenshot_path(id: &str) -> Result<PathBuf, AppError> {
    let id =
        uuid::Uuid::parse_str(id).map_err(|_| AppError::message("invalid local UI request id"))?;
    Ok(local_ui_dir().join(format!("{id}.png")))
}

/// Acknowledges that the target renderer has taken a PDF export request.
pub fn accept_local_pdf_export(id: &str) -> Result<(), AppError> {
    let id =
        uuid::Uuid::parse_str(id).map_err(|_| AppError::message("invalid local UI request id"))?;
    crate::fs::atomic_write(&local_ui_dir().join(format!("{id}.accepted")), b"")?;
    Ok(())
}

pub fn write_local_ui_response(id: &str, response: &str) -> Result<(), AppError> {
    let id =
        uuid::Uuid::parse_str(id).map_err(|_| AppError::message("invalid local UI request id"))?;
    write_local_ui_response_in(&local_ui_dir(), id, response)
}

fn write_local_ui_response_in(dir: &Path, id: Uuid, response: &str) -> Result<(), AppError> {
    if response.len() > 1024 * 1024 {
        return Err(AppError::message("UI response exceeds size limit"));
    }
    crate::fs::atomic_write(&dir.join(format!("{id}.response")), response.as_bytes())?;
    Ok(())
}

/// Absolute path of the CLI UI-action request file.
pub fn cli_ui_request_path() -> PathBuf {
    agentero_config_dir().join(CLI_UI_REQUEST_FILE)
}

/// CLI (and tests): ask any running desktop Host to run a workspace UI action.
pub fn write_cli_ui_request(req: &UiRequestPayload) -> Result<PathBuf, AppError> {
    let validated = validate_ui_request(req.clone())?;
    let dir = agentero_config_dir();
    std::fs::create_dir_all(&dir)?;
    let file = cli_ui_request_path();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let body = CliUiRequestFile {
        request: validated,
        ts,
    };
    let json = serde_json::to_string_pretty(&body)
        .map_err(|e| AppError::message(format!("serialize ui request: {e}")))?;
    crate::fs::atomic_write(&file, json.as_bytes())?;
    Ok(file)
}

/// Read + delete a fresh CLI UI action request, if any.
pub fn take_cli_ui_request_file() -> Option<UiRequestPayload> {
    let file = cli_ui_request_path();
    let raw = std::fs::read_to_string(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    let req: CliUiRequestFile = serde_json::from_str(&raw).ok()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now.saturating_sub(req.ts) > CLI_OPEN_REQUEST_MAX_AGE_SECS {
        log::info!(
            target: "agentero::op",
            "ignore stale cli ui request age_s={}",
            now.saturating_sub(req.ts)
        );
        return None;
    }
    validate_ui_request(req.request).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn test_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("agentero-open-req-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn local(action: &str, spec: &UiWaitSpec) -> UiRequestPayload {
        let path = serde_json::to_string(spec).unwrap();
        UiRequestPayload::local_action(action, Some(path), "main".into(), None)
    }

    #[test]
    fn plain_wait_spec_serializes_as_before() {
        let spec = UiWaitSpec {
            target: "settings.github.token".into(),
            gone: false,
            timeout_ms: 5000,
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&spec).unwrap(),
            r#"{"target":"settings.github.token","gone":false,"timeoutMs":5000}"#
        );
        let old: UiWaitSpec =
            serde_json::from_str(r#"{"target":"x","gone":true,"timeoutMs":10}"#).unwrap();
        assert!(old.gone && old.state.is_empty() && !old.once);
    }

    #[test]
    fn assert_and_wait_predicates_are_validated() {
        let mut spec = UiWaitSpec {
            target: "settings.github.token".into(),
            timeout_ms: 1000,
            once: true,
            ..Default::default()
        };
        spec.state.insert("checked".into(), "true".into());
        assert!(local_ui_id(&local(UI_ACTION_ASSERT, &spec)).is_ok());
        assert!(local_ui_id(&local(UI_ACTION_WAIT, &spec)).is_ok());

        let mut unknown = spec.clone();
        unknown.state.insert("secret".into(), "x".into());
        assert!(local_ui_id(&local(UI_ACTION_ASSERT, &unknown)).is_err());

        let gone_and_count = UiWaitSpec {
            gone: true,
            count: Some(2),
            ..spec.clone()
        };
        assert!(local_ui_id(&local(UI_ACTION_ASSERT, &gone_and_count)).is_err());

        let empty_text = UiWaitSpec {
            text: Some(String::new()),
            ..spec.clone()
        };
        assert!(local_ui_id(&local(UI_ACTION_ASSERT, &empty_text)).is_err());

        let zero_occurrence = UiWaitSpec {
            occurrence: Some(0),
            ..spec
        };
        assert!(local_ui_id(&local(UI_ACTION_ASSERT, &zero_occurrence)).is_err());
    }

    #[test]
    fn screenshot_options_keep_the_plain_request_and_reject_unknown_fields() {
        let shot = |path: Option<String>| {
            UiRequestPayload::local_action(UI_ACTION_SCREENSHOT, path, "main".into(), None)
        };
        // The default restores a minimized window and sends no path, as before.
        assert_eq!(UiScreenshotSpec::default().to_path(), None);
        assert!(local_ui_id(&shot(None)).is_ok());
        assert_eq!(
            UiScreenshotSpec::from_request(None),
            Some(UiScreenshotSpec { no_restore: false })
        );

        let keep = UiScreenshotSpec { no_restore: true };
        let path = keep.to_path();
        assert_eq!(path.as_deref(), Some(r#"{"noRestore":true}"#));
        assert_eq!(UiScreenshotSpec::from_request(path.as_deref()), Some(keep));
        assert!(local_ui_id(&shot(path)).is_ok());

        assert_eq!(UiScreenshotSpec::from_request(Some("{\"other\":1}")), None);
        assert!(local_ui_id(&shot(Some("{\"other\":1}".into()))).is_err());
        assert!(local_ui_id(&shot(Some("settings.open".into()))).is_err());
    }

    #[test]
    fn unsupported_screenshot_options_are_answered_not_dropped() {
        let dir = test_dir("ui-reject");
        let write = |name: String, req: &UiRequestPayload| {
            fs::write(dir.join(name), serde_json::to_vec(req).unwrap()).unwrap();
        };
        let shot = |path: Option<&str>| {
            UiRequestPayload::local_action(
                UI_ACTION_SCREENSHOT,
                path.map(str::to_owned),
                "main".into(),
                None,
            )
        };
        // An option this app does not know, as a newer CLI would send it.
        let future = shot(Some(r#"{"noRestore":true,"future":1}"#));
        let future_id = future.reference.clone().unwrap();
        write(format!("{future_id}.request"), &future);
        let plain = shot(None);
        let plain_id = plain.reference.clone().unwrap();
        write(format!("{plain_id}.request"), &plain);
        // A request filed under another id is still dropped without an answer.
        let stray = shot(Some(r#"{"future":1}"#));
        let stray_name = Uuid::new_v4();
        write(format!("{stray_name}.request"), &stray);

        let taken = take_local_ui_requests_in(&dir);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].reference.as_deref(), Some(plain_id.as_str()));
        assert!(!dir.join(format!("{future_id}.request")).exists());
        assert!(!dir.join(format!("{stray_name}.request")).exists());

        let raw = fs::read_to_string(dir.join(format!("{future_id}.response"))).unwrap();
        let response: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(response["code"], "invalid_argument");
        let error = response["error"].as_str().unwrap();
        assert!(error.contains("future"), "{error}");
        assert!(!dir.join(format!("{plain_id}.response")).exists());
        let stray_id = stray.reference.clone().unwrap();
        assert!(!dir.join(format!("{stray_id}.response")).exists());
        assert!(!dir.join(format!("{stray_name}.response")).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_open_query() {
        let p = parse_open_url("agentero://open?path=%2Ftmp%2Fresearch").unwrap();
        assert_eq!(p.path, PathBuf::from("/tmp/research"));
    }

    #[test]
    fn parses_open_path_form() {
        let p = parse_open_url("agentero:open?path=%2Ftmp%2Fresearch").unwrap();
        assert_eq!(p.path, PathBuf::from("/tmp/research"));
    }

    #[test]
    fn rejects_missing_path() {
        assert!(parse_open_url("agentero://open").is_err());
    }

    #[test]
    fn rejects_other_scheme() {
        assert!(parse_open_url("https://example.com/open?path=/tmp").is_err());
    }

    #[test]
    fn ui_deep_link_roundtrips_open_paper() {
        let dir = test_dir("ui-paper");
        let req = UiRequestPayload::open_paper(
            dir.to_string_lossy().into_owned(),
            "papers/demo".to_string(),
        );
        let validated = validate_ui_request(req).unwrap();
        let url = ui_deep_link_url(&validated);
        assert!(url.starts_with("agentero://ui?action=open-paper"));
        assert_eq!(parse_ui_url(&url).unwrap(), validated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_deep_link_roundtrips_open_window() {
        let req = UiRequestPayload::open_window("agent".to_string(), Some("translate".into()));
        let validated = validate_ui_request(req).unwrap();
        let url = ui_deep_link_url(&validated);
        let parsed = parse_ui_url(&url).unwrap();
        assert_eq!(parsed, validated);
        assert_eq!(parsed.window.as_deref(), Some("agent"));
        assert_eq!(parsed.section.as_deref(), Some("translate"));
    }

    #[test]
    fn ui_deep_link_roundtrips_split() {
        let dir = test_dir("ui-split");
        let req = UiRequestPayload::split(
            dir.to_string_lossy().into_owned(),
            Some("papers/demo".into()),
            Some("papers/other".into()),
            Some("down".into()),
        );
        let validated = validate_ui_request(req).unwrap();
        let url = ui_deep_link_url(&validated);
        let parsed = parse_ui_url(&url).unwrap();
        assert_eq!(parsed.action, UI_ACTION_SPLIT);
        assert_eq!(parsed.direction.as_deref(), Some("below"));
        assert_eq!(parsed.path.as_deref(), Some("papers/demo"));
        assert_eq!(parsed.reference.as_deref(), Some("papers/other"));
        assert_eq!(
            validate_ui_request(parse_ui_url(&url).unwrap()).unwrap(),
            validated
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_split_defaults_direction_right_and_rejects_bad() {
        let dir = test_dir("ui-split-dir");
        let validated = validate_ui_request(UiRequestPayload::split(
            dir.to_string_lossy().into_owned(),
            None,
            None,
            None,
        ))
        .unwrap();
        assert_eq!(validated.direction.as_deref(), Some("right"));
        assert!(validated.path.is_none());

        let bad = UiRequestPayload::split(
            dir.to_string_lossy().into_owned(),
            Some("papers/demo".into()),
            None,
            Some("sideways".into()),
        );
        assert!(validate_ui_request(bad).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_url_requires_action() {
        assert!(parse_ui_url("agentero://ui?vault=/tmp/vault&path=papers/demo").is_err());
    }

    #[test]
    fn ui_url_rejects_other_action() {
        assert!(parse_ui_url("agentero://open?path=%2Ftmp%2Fvault").is_err());
    }

    #[test]
    fn ui_open_path_requires_existing_absolute_vault() {
        assert!(validate_ui_request(UiRequestPayload::open_path(
            "relative".into(),
            "notes/a.md".into()
        ))
        .is_err());
        assert!(validate_ui_request(UiRequestPayload::open_path(
            "/no/such/agentero/vault".into(),
            "notes/a.md".into()
        ))
        .is_err());
    }

    #[test]
    fn normalize_vault_rel_rejects_escape_and_absolute() {
        assert!(normalize_vault_rel("../etc").is_err());
        assert!(normalize_vault_rel("papers/../../etc").is_err());
        // `/abs/paper` is not absolute on Windows, so it would be accepted as
        // `abs/paper`. Reject a path that is absolute on this platform.
        let absolute = if cfg!(windows) {
            r"C:\abs\paper"
        } else {
            "/abs/paper"
        };
        assert!(normalize_vault_rel(absolute).is_err());
        assert!(normalize_vault_rel("   ").is_err());
    }

    #[test]
    fn normalize_vault_rel_collapses_separators() {
        assert_eq!(
            normalize_vault_rel("papers\\\\demo\\").unwrap(),
            "papers/demo"
        );
        assert_eq!(normalize_vault_rel("./papers/demo").unwrap(), "papers/demo");
    }

    #[test]
    fn rejects_relative_open_dir() {
        let err = validate_open_dir(Path::new("relative/vault")).unwrap_err();
        assert!(err.to_string().contains("absolute"));
    }

    #[test]
    fn accepts_absolute_existing_dir() {
        let dir = test_dir("ok");
        let canonical = validate_open_dir(&dir).unwrap();
        let from_verbatim = validate_open_dir(&dir.canonicalize().unwrap()).unwrap();
        assert_eq!(from_verbatim, canonical);
        assert!(canonical.is_absolute());
        assert!(canonical.is_dir());
        #[cfg(windows)]
        assert!(!canonical.to_string_lossy().starts_with(r"\\?\"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_absolute_file() {
        let dir = test_dir("file");
        let file = dir.join("note.md");
        fs::write(&file, "x").unwrap();
        let err = validate_open_dir(&file).unwrap_err();
        assert!(err.to_string().contains("not a directory"));
        let _ = fs::remove_dir_all(&dir);
    }

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn collect_args_skips_argv0_even_if_dir() {
        let dir = test_dir("argv0");
        let (urls, picked) = collect_open_args(&argv(&[dir.to_str().unwrap()]));
        assert!(urls.is_empty());
        assert_eq!(picked, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_args_skips_flags_and_missing_paths() {
        let (urls, picked) = collect_open_args(&argv(&[
            "/path/to/agentero",
            "--some-flag",
            "/nonexistent/vault/dir",
        ]));
        assert!(urls.is_empty());
        assert_eq!(picked, None);
    }

    #[test]
    fn collect_args_skips_file_path() {
        let dir = test_dir("argfile");
        let file = dir.join("paper.pdf");
        fs::write(&file, "x").unwrap();
        let (urls, picked) = collect_open_args(&argv(&["/bin/agentero", file.to_str().unwrap()]));
        assert!(urls.is_empty());
        assert_eq!(picked, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_args_accepts_absolute_dir() {
        let dir = test_dir("argdir");
        let (urls, picked) = collect_open_args(&argv(&["/bin/agentero", dir.to_str().unwrap()]));
        assert!(urls.is_empty());
        assert_eq!(picked, Some(dir.clone()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_args_mixes_urls_and_dir_and_takes_first_dir() {
        let dir_a = test_dir("mixa");
        let dir_b = test_dir("mixb");
        let (urls, picked) = collect_open_args(&argv(&[
            "/bin/agentero",
            "agentero://open?path=%2Ftmp%2Fresearch",
            dir_a.to_str().unwrap(),
            dir_b.to_str().unwrap(),
        ]));
        assert_eq!(
            urls,
            vec!["agentero://open?path=%2Ftmp%2Fresearch".to_string()]
        );
        assert_eq!(picked, Some(dir_a.clone()));
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }
}
