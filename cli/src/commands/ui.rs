//! `agentero ui *` — workspace / window management from the CLI.
//!
//! Mirrors the desktop workspace primitives (open-or-focus a document or a
//! native child window, close a document) so scripts and external agents can
//! drive the running App without touching its internals.

use crate::commands::ui_shape;
use crate::error::{CliError, ExitCode};
use crate::resolve::{resolve_vault, GlobalOpts};
use base64::{engine::general_purpose::STANDARD, Engine};
use clap::{Subcommand, ValueEnum, ValueHint};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agentero_core::features::open_request::{
    local_ui_screenshot_path, write_local_ui_request, UiIdleSpec, UiRequestPayload, UiSlideSpec,
    UiWaitSpec, UI_ACTION_ASSERT, UI_ACTION_CHATGPT, UI_ACTION_SCREENSHOT, UI_ACTION_SCROLL,
    UI_ACTION_SLIDE, UI_ACTION_WAIT, UI_ACTION_WAIT_IDLE, UI_STATE_KEYS, UI_WAIT_MAX_MS,
};

/// Window ids `agentero ui window` may target (mirrors the desktop frontend's
/// openable windows).
const UI_WINDOWS: &[&str] = &["settings", "agent", "annotations"];

#[derive(Debug, Subcommand)]
pub enum UiCmd {
    /// List actionable controls in a running Agentero window.
    Actions {
        #[arg(long, default_value = "main")]
        window: String,
        /// Sections to return, comma-separated. Without any shaping flag all
        /// sections are returned unchanged; with one, only `controls`.
        #[arg(long, value_enum, value_delimiter = ',')]
        include: Option<Vec<ui_shape::Section>>,
        /// Keep entries whose action id or name matches; `*` is a wildcard,
        /// matching is case-sensitive. Repeatable.
        #[arg(long = "match", value_name = "PATTERN")]
        patterns: Vec<String>,
        #[command(flatten)]
        shape: ui_shape::ControlShape,
    },
    /// Invoke a global shortcut by its stable id.
    Shortcut {
        id: String,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Run a command by its command palette id.
    Command {
        id: String,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Click a visible control by action id or label (see ui actions).
    Click {
        label: String,
        #[arg(long)]
        occurrence: Option<usize>,
        /// Open the control's in-app context menu.
        #[arg(long)]
        right: bool,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Scroll a rendered control into view without clicking or changing focus.
    Scroll {
        target: String,
        #[arg(long)]
        occurrence: Option<usize>,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Dispatch a key chord to the focused Agentero control, e.g. Ctrl+f.
    Key {
        chord: String,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Replace text in the focused Agentero input or textarea.
    Fill {
        #[arg(allow_hyphen_values = true)]
        value: String,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Wait until a control (action id or label) is present or gone, or the app is idle.
    Wait {
        /// Action id or label; omit with --idle.
        #[arg(required_unless_present = "idle", conflicts_with = "idle")]
        target: Option<String>,
        /// Wait until no visible control matches instead.
        #[arg(long, conflicts_with_all = ["idle", "count"])]
        gone: bool,
        /// Wait until no background job (import, parse, layout, translate,
        /// sync, download, compile) has been queued or running for 0.75 s.
        #[arg(long, conflicts_with_all = ["state", "text", "count", "occurrence", "in_viewport"])]
        idle: bool,
        #[command(flatten)]
        predicates: UiPredicates,
        /// Seconds before giving up (at most 120).
        #[arg(long, default_value_t = 10.0)]
        timeout: f64,
        #[arg(long, default_value = "main")]
        window: String,
        #[command(flatten)]
        shape: ui_shape::ControlShape,
    },
    /// Check controls once without waiting: presence, state, text or count.
    /// Exits 1 with `assert_failed` when the condition does not hold.
    Assert {
        /// Action id or label, matched like `ui click`.
        target: String,
        /// Pass only when no control matches the target and predicates.
        #[arg(long, conflicts_with = "count")]
        gone: bool,
        #[command(flatten)]
        predicates: UiPredicates,
        #[arg(long, default_value = "main")]
        window: String,
        #[command(flatten)]
        shape: ui_shape::ControlShape,
    },
    /// Set a slider (action id or label) to a value, `min`, `max`, or `+N`/`-N` steps.
    Slide {
        target: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
        #[arg(long)]
        occurrence: Option<usize>,
        #[arg(long, default_value = "main")]
        window: String,
    },
    /// Save a PNG of a running Agentero window (Linux: page content only).
    Screenshot {
        #[arg(long, default_value = "main")]
        window: String,
        /// Output PNG (default: agentero-<window>-<time>.png in the current directory).
        // `-o` / `--out`, like `export bib`, so it does not clash with global `--output`.
        #[arg(short = 'o', long = "out", value_name = "FILE", value_hint = ValueHint::FilePath)]
        out: Option<PathBuf>,
        /// Replace an existing output file.
        #[arg(long)]
        overwrite: bool,
    },
    /// Operate the signed-in ChatGPT website in the open Agentero sidebar.
    Chatgpt {
        #[arg(value_enum)]
        action: ChatGptAction,
        /// Relative ChatGPT link returned by the list commands.
        #[arg(long)]
        target: Option<String>,
        /// New name, instructions, project link, or message.
        #[arg(long, allow_hyphen_values = true)]
        value: Option<String>,
        /// Local file for project-source.
        #[arg(long, value_hint = ValueHint::FilePath)]
        file: Option<PathBuf>,
        /// Create a new JSON file from export.
        #[arg(long, value_hint = ValueHint::FilePath)]
        out: Option<PathBuf>,
        /// Replace only this exact existing draft before sending.
        #[arg(long, requires = "value", allow_hyphen_values = true)]
        replace_draft: Option<String>,
    },
    /// Open (or focus) a Vault-relative document / folder / paper in the workspace.
    Open {
        /// Vault-relative path (e.g. `notes/idea.md`, `papers/demo`).
        #[arg(value_hint = ValueHint::DirPath)]
        path: String,
    },
    /// Close the workspace panel(s) for a Vault-relative path.
    Close {
        /// Vault-relative path (e.g. `notes/idea.md`, `papers/demo`).
        #[arg(value_hint = ValueHint::DirPath)]
        path: String,
    },
    /// Open (or focus) a native child window.
    ///
    /// `view` is `settings` or a right-rail feature: agent / annotations.
    Window {
        /// Window id (`settings`, `agent`, `annotations`).
        view: String,
        /// Settings section (only meaningful for `settings`).
        #[arg(long = "section")]
        section: Option<String>,
    },
    /// Split the workspace: open a path beside a reference panel, or split the
    /// active pane when no path is given (⌘\ semantics).
    Split {
        /// Vault-relative path to open beside the reference (omit to split the
        /// active pane).
        #[arg(value_hint = ValueHint::DirPath)]
        path: Option<String>,
        /// Split direction: right (default) | left | above | below | within.
        /// `up`/`down` are accepted as aliases for above/below.
        #[arg(long = "direction", value_name = "DIR")]
        direction: Option<String>,
        /// Reference panel path (default: the active pane).
        #[arg(long = "reference", value_name = "PATH")]
        reference: Option<String>,
    },
}

/// Conditions shared by `ui wait` and `ui assert`; all of them must hold.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct UiPredicates {
    /// State the control must report, e.g. `checked=true` or `value=Dark`.
    /// Repeatable. Unreported checked / selected / expanded / pressed /
    /// focused / disabled read as `false`.
    #[arg(long = "state", value_name = "KEY=VALUE", value_parser = parse_state)]
    pub state: Vec<(String, String)>,
    /// The control's name or value must contain this text.
    #[arg(long)]
    pub text: Option<String>,
    /// Exact number of controls that must satisfy the conditions.
    #[arg(long)]
    pub count: Option<usize>,
    /// Judge only the Nth control matching the target (1-based).
    #[arg(long, value_parser = parse_occurrence)]
    pub occurrence: Option<usize>,
    /// Only controls inside the visible area count.
    #[arg(long)]
    pub in_viewport: bool,
}

impl UiPredicates {
    fn is_empty(&self) -> bool {
        self.state.is_empty()
            && self.text.is_none()
            && self.count.is_none()
            && self.occurrence.is_none()
            && !self.in_viewport
    }
}

fn parse_occurrence(raw: &str) -> Result<usize, String> {
    match raw.parse::<usize>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err("expected a positive integer".to_owned()),
    }
}

fn parse_state(raw: &str) -> Result<(String, String), String> {
    let (key, value) = raw
        .split_once('=')
        .ok_or_else(|| "expected KEY=VALUE".to_owned())?;
    let key = key.trim();
    if !UI_STATE_KEYS.contains(&key) {
        return Err(format!(
            "unknown state key {key:?} (expected one of {})",
            UI_STATE_KEYS.join(", ")
        ));
    }
    Ok((key.to_owned(), value.to_owned()))
}

fn judge_spec(
    target: String,
    gone: bool,
    timeout_ms: u64,
    predicates: UiPredicates,
    once: bool,
) -> UiWaitSpec {
    UiWaitSpec {
        target,
        gone,
        timeout_ms,
        state: predicates.state.into_iter().collect(),
        text: predicates.text,
        count: predicates.count,
        occurrence: predicates.occurrence,
        in_viewport: predicates.in_viewport,
        once,
    }
}

/// Apply `--fields` / `--compact` to a reply and to an error's `details.actual`.
fn shaped(
    result: Result<Value, CliError>,
    shape: &ui_shape::ControlShape,
) -> Result<Value, CliError> {
    match result {
        Ok(mut value) => {
            ui_shape::shape_controls(&mut value, shape);
            Ok(value)
        }
        Err(mut error) => {
            if let Some(actual) = error.details.get_mut("actual") {
                ui_shape::shape_list(actual, shape);
            }
            Err(error)
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ChatGptAction {
    Status,
    Projects,
    Recent,
    ProjectChats,
    ProjectSources,
    Open,
    NewChat,
    Send,
    RenameChat,
    PinChat,
    MoveChat,
    ArchiveChat,
    ShareChat,
    CreateProject,
    RenameProject,
    ProjectInstructions,
    ProjectSource,
    Export,
}

pub fn run(cmd: UiCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    match cmd {
        UiCmd::Actions {
            window,
            include,
            patterns,
            shape,
        } => {
            let response = run_local("actions", None, window, None, false)?;
            Ok(ui_shape::shape_actions(
                response,
                &ui_shape::ActionsShape {
                    include,
                    patterns,
                    controls: shape,
                },
            ))
        }
        UiCmd::Shortcut { id, window } => run_local("shortcut", Some(id), window, None, false),
        UiCmd::Command { id, window } => run_local("command", Some(id), window, None, false),
        UiCmd::Click {
            label,
            occurrence,
            right,
            window,
        } => run_local("click", Some(label), window, occurrence, right),
        UiCmd::Scroll {
            target,
            occurrence,
            window,
        } => run_local(UI_ACTION_SCROLL, Some(target), window, occurrence, false),
        UiCmd::Key { chord, window } => run_local("key", Some(chord), window, None, false),
        UiCmd::Fill { value, window } => run_local("fill", Some(value), window, None, false),
        UiCmd::Wait {
            target,
            gone,
            idle,
            predicates,
            timeout,
            window,
            shape,
        } => shaped(
            run_wait(target, gone, idle, predicates, timeout, window),
            &shape,
        ),
        UiCmd::Assert {
            target,
            gone,
            predicates,
            window,
            shape,
        } => {
            // The renderer judges once; the timeout only satisfies the spec.
            let spec = judge_spec(target, gone, 1_000, predicates, true);
            let spec = serde_json::to_string(&spec).expect("assert spec serializes");
            let request =
                UiRequestPayload::local_action(UI_ACTION_ASSERT, Some(spec), window, None);
            shaped(request_local(request, Duration::from_secs(10)), &shape)
        }
        UiCmd::Slide {
            target,
            value,
            occurrence,
            window,
        } => {
            let spec = UiSlideSpec {
                target,
                occurrence,
                value,
            };
            let spec = serde_json::to_string(&spec).expect("slide spec serializes");
            let request = UiRequestPayload::local_action(UI_ACTION_SLIDE, Some(spec), window, None);
            request_local(request, Duration::from_secs(10))
        }
        UiCmd::Screenshot {
            window,
            out,
            overwrite,
        } => run_screenshot(window, out, overwrite),
        UiCmd::Chatgpt {
            action,
            target,
            value,
            file,
            out,
            replace_draft,
        } => run_chatgpt(
            action,
            target,
            value,
            file.as_deref(),
            out.as_deref(),
            replace_draft,
        ),
        UiCmd::Open { path } => {
            let vault = resolve_vault(globals)?;
            crate::commands::open::open_path_in_app(&vault, &path, globals)
        }
        UiCmd::Close { path } => {
            let vault = resolve_vault(globals)?;
            crate::commands::open::close_path_in_app(&vault, &path, globals)
        }
        UiCmd::Window { view, section } => {
            let view = view.trim().to_ascii_lowercase();
            if !UI_WINDOWS.contains(&view.as_str()) {
                return Err(CliError::usage(format!(
                    "unknown window: {view} (expected one of {})",
                    UI_WINDOWS.join(", ")
                )));
            }
            crate::commands::open::open_window_in_app(&view, section, globals)
        }
        UiCmd::Split {
            path,
            direction,
            reference,
        } => {
            let vault = resolve_vault(globals)?;
            crate::commands::open::split_in_app(
                &vault,
                path.as_deref(),
                reference.as_deref(),
                direction,
                globals,
            )
        }
    }
}

fn run_local(
    action: &str,
    target: Option<String>,
    window: String,
    occurrence: Option<usize>,
    right: bool,
) -> Result<Value, CliError> {
    let mut request = UiRequestPayload::local_action(action, target, window, occurrence);
    request.direction = right.then(|| "right".to_owned());
    request_local(request, Duration::from_secs(10))
}

fn run_wait(
    target: Option<String>,
    gone: bool,
    idle: bool,
    predicates: UiPredicates,
    timeout: f64,
    window: String,
) -> Result<Value, CliError> {
    let timeout_ms = (timeout * 1000.0).round();
    if !timeout_ms.is_finite() || timeout_ms < 1.0 || timeout_ms > UI_WAIT_MAX_MS as f64 {
        return Err(CliError::usage(format!(
            "--timeout must be between 0.001 and {} seconds",
            UI_WAIT_MAX_MS / 1000
        )));
    }
    let timeout_ms = timeout_ms as u64;
    let request = match target {
        // Answered by the Host from its job queue; any window works.
        _ if idle => UiRequestPayload::local_action(
            UI_ACTION_WAIT_IDLE,
            Some(serde_json::to_string(&UiIdleSpec { timeout_ms }).expect("idle spec serializes")),
            window,
            None,
        ),
        Some(target) => {
            let spec = if predicates.is_empty() {
                UiWaitSpec {
                    target,
                    gone,
                    timeout_ms,
                    ..Default::default()
                }
            } else {
                judge_spec(target, gone, timeout_ms, predicates, false)
            };
            let spec = serde_json::to_string(&spec).expect("wait spec serializes");
            UiRequestPayload::local_action(UI_ACTION_WAIT, Some(spec), window, None)
        }
        None => {
            return Err(CliError::usage(
                "Name a control to wait for, or pass --idle",
            ))
        }
    };
    // The desktop answers when the wait ends; allow for request pickup on top.
    request_local(
        request,
        Duration::from_millis(timeout_ms) + Duration::from_secs(10),
    )
}

fn run_screenshot(
    window: String,
    output: Option<PathBuf>,
    overwrite: bool,
) -> Result<Value, CliError> {
    let output = match output {
        Some(path) => path,
        None => {
            let millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_millis());
            PathBuf::from(format!("agentero-{window}-{millis}.png"))
        }
    };
    if !output
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err(CliError::usage("The screenshot output must be a .png file"));
    }
    if output.exists() && !overwrite {
        return Err(CliError::usage(
            "The output file already exists. Pass --overwrite to replace it.",
        ));
    }
    let directory = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !directory.is_dir() {
        return Err(CliError::usage("The output directory does not exist"));
    }
    let request = UiRequestPayload::local_action(UI_ACTION_SCREENSHOT, None, window, None);
    let id = request.reference.clone().unwrap_or_default();
    let mut result = request_local(request, Duration::from_secs(20))?;
    let captured =
        local_ui_screenshot_path(&id).map_err(|error| CliError::message(error.to_string()))?;
    if std::fs::rename(&captured, &output).is_err() {
        // Different volume: copy, then drop the Host's file.
        std::fs::copy(&captured, &output)
            .map_err(|error| CliError::message(format!("failed to save screenshot: {error}")))?;
        let _ = std::fs::remove_file(&captured);
    }
    let saved = output.canonicalize().unwrap_or(output);
    let line = format!(
        "Saved {}x{} screenshot to {}",
        result["width"],
        result["height"],
        saved.display()
    );
    if let Some(object) = result.as_object_mut() {
        object.insert("path".into(), Value::String(saved.display().to_string()));
        object.insert("lines".into(), serde_json::json!([line]));
    }
    Ok(result)
}

fn run_chatgpt(
    action: ChatGptAction,
    target: Option<String>,
    value: Option<String>,
    file: Option<&Path>,
    out: Option<&Path>,
    replace_draft: Option<String>,
) -> Result<Value, CliError> {
    if file.is_some() != matches!(action, ChatGptAction::ProjectSource) {
        return Err(CliError::usage(
            "--file is required only for project-source",
        ));
    }
    if out.is_some() && !matches!(action, ChatGptAction::Export) {
        return Err(CliError::usage("--out is available only for export"));
    }
    if replace_draft.is_some() && !matches!(action, ChatGptAction::Send) {
        return Err(CliError::usage(
            "--replace-draft is available only for send",
        ));
    }
    if out.is_some_and(Path::exists) {
        return Err(CliError::usage("The output file already exists"));
    }
    let file = file
        .map(|path| -> Result<Value, CliError> {
            const MAX_BYTES: u64 = 16 * 1024 * 1024;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| CliError::usage("A UTF-8 file name is required"))?;
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
                .map_err(|error| CliError::message(error.to_string()))?;
            if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
                return Err(CliError::usage(
                    "A nonempty project file of at most 16 MiB is required",
                ));
            }
            Ok(serde_json::json!({ "name": name, "base64": STANDARD.encode(bytes) }))
        })
        .transpose()?;
    let operation = action.to_possible_value().expect("named ChatGPT action");
    let data = serde_json::json!({
        "operation": operation.get_name(), "target": target, "value": value, "file": file,
        "replaceDraft": replace_draft,
    });
    let request = UiRequestPayload::local_action(
        UI_ACTION_CHATGPT,
        Some(data.to_string()),
        "main".into(),
        None,
    );
    let result = request_local(request, Duration::from_secs(57))?;
    if let Some(path) = out {
        let directory = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(directory)
            .map_err(|error| CliError::message(error.to_string()))?;
        serde_json::to_writer_pretty(temporary.as_file_mut(), &result)
            .map_err(|error| CliError::message(error.to_string()))?;
        temporary
            .write_all(b"\n")
            .map_err(|error| CliError::message(error.to_string()))?;
        temporary
            .persist_noclobber(path)
            .map_err(|error| CliError::message(error.to_string()))?;
        return Ok(
            serde_json::json!({ "path": path, "messages": result["messages"].as_array().map_or(0, Vec::len) }),
        );
    }
    Ok(result)
}

fn request_local(request: UiRequestPayload, timeout: Duration) -> Result<Value, CliError> {
    let path =
        write_local_ui_request(&request).map_err(|error| CliError::usage(error.to_string()))?;
    let response_path = path.with_extension("response");
    // The same id appears in the app log (`op … ui_action id=…`).
    let action_id = request.reference.clone().unwrap_or_default();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match std::fs::read_to_string(&response_path) {
            Ok(body) => {
                let _ = std::fs::remove_file(&response_path);
                let mut response: Value = serde_json::from_str(&body)
                    .map_err(|error| CliError::message(error.to_string()))?;
                if let Some(error) = response_error(&response, &action_id) {
                    return Err(error);
                }
                // ChatGPT exports write the response verbatim; keep them clean.
                if request.action != UI_ACTION_CHATGPT {
                    if let Some(object) = response.as_object_mut() {
                        object.insert("actionId".into(), Value::String(action_id));
                    }
                }
                return Ok(response);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(CliError::message(error.to_string())),
        }
    }
    let _ = std::fs::remove_file(&path);
    Err(action_error(
        "no_ack",
        format!(
            "Agentero did not acknowledge the action. Check that the app is running and the requested window is open. (action {action_id})"
        ),
        &action_id,
    ))
}

/// A desktop failure reply as a CLI error. Extra `details` (e.g. the
/// controls an assertion saw) are kept next to `actionId`.
fn response_error(response: &Value, action_id: &str) -> Option<CliError> {
    let error = response.get("error").and_then(Value::as_str)?;
    let code = action_code(response.get("code").and_then(Value::as_str));
    let mut details = response
        .get("details")
        .filter(|details| details.is_object())
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    details["actionId"] = Value::String(action_id.to_owned());
    Some(CliError::with_details(
        code,
        format!("{error} (action {action_id})"),
        details,
        ExitCode::Business,
    ))
}

/// Error codes the desktop may report for a dispatched local action
/// (documented in docs/backend/cli.md). Unknown or missing codes, such as
/// failures from older apps, become `action_failed`.
const ACTION_ERROR_CODES: &[&str] = &[
    "control_not_found",
    "control_ambiguous",
    "control_disabled",
    "control_obscured",
    "occurrence_out_of_range",
    "not_a_slider",
    "value_out_of_range",
    "slider_unresponsive",
    "command_unavailable",
    "shortcut_unavailable",
    "invalid_key_chord",
    "focus_in_frame",
    "no_editable_focus",
    "wait_timeout",
    "assert_failed",
    "window_not_open",
    "window_minimized",
    "window_hidden",
    "capture_failed",
    "capture_blank",
    "unsupported_platform",
    "unsupported_action",
    "invalid_argument",
    "action_failed",
];

fn action_code(code: Option<&str>) -> &'static str {
    code.and_then(|code| ACTION_ERROR_CODES.iter().find(|known| **known == code))
        .copied()
        .unwrap_or("action_failed")
}

/// A failed dispatched action; `details.actionId` matches the app log.
fn action_error(code: &'static str, message: String, action_id: &str) -> CliError {
    CliError::with_details(
        code,
        message,
        serde_json::json!({ "actionId": action_id }),
        ExitCode::Business,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Harness {
        #[command(subcommand)]
        cmd: UiCmd,
    }

    fn parse(args: &[&str]) -> UiCmd {
        Harness::try_parse_from(std::iter::once("ui").chain(args.iter().copied()))
            .expect("parses")
            .cmd
    }

    #[test]
    fn plain_actions_keeps_the_default_shape() {
        let UiCmd::Actions {
            include,
            patterns,
            shape,
            window,
        } = parse(&["actions"])
        else {
            panic!("actions");
        };
        assert_eq!(window, "main");
        let shape = ui_shape::ActionsShape {
            include,
            patterns,
            controls: shape,
        };
        assert!(shape.is_default());
    }

    #[test]
    fn actions_shaping_flags_parse() {
        let UiCmd::Actions {
            include,
            patterns,
            shape,
            ..
        } = parse(&[
            "actions",
            "--include",
            "controls,commands",
            "--match",
            "settings.*",
            "--match",
            "Close",
            "--fields",
            "id,state",
            "--compact",
        ])
        else {
            panic!("actions");
        };
        assert_eq!(
            include,
            Some(vec![
                ui_shape::Section::Controls,
                ui_shape::Section::Commands
            ])
        );
        assert_eq!(patterns, ["settings.*", "Close"]);
        assert_eq!(
            shape.fields,
            Some(vec![ui_shape::Field::Id, ui_shape::Field::State])
        );
        assert!(shape.compact);
    }

    #[test]
    fn assert_predicates_become_a_once_spec() {
        let UiCmd::Assert {
            target,
            gone,
            predicates,
            ..
        } = parse(&[
            "assert",
            "settings.github.token",
            "--state",
            "checked=true",
            "--state",
            "value=a=b",
            "--text",
            "Token",
            "--count",
            "2",
            "--in-viewport",
        ])
        else {
            panic!("assert");
        };
        let spec = judge_spec(target, gone, 1_000, predicates, true);
        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            serde_json::json!({
                "target": "settings.github.token",
                "gone": false,
                "timeoutMs": 1000,
                "state": { "checked": "true", "value": "a=b" },
                "text": "Token",
                "count": 2,
                "inViewport": true,
                "once": true
            })
        );
    }

    #[test]
    fn predicate_flags_reject_bad_combinations() {
        let cases: [&[&str]; 6] = [
            &["ui", "assert", "x", "--state", "bogus=1"],
            &["ui", "assert", "x", "--state", "checked"],
            &["ui", "assert", "x", "--gone", "--count", "1"],
            &["ui", "assert", "x", "--occurrence", "0"],
            &["ui", "wait", "--idle", "--state", "checked=true"],
            &["ui", "wait", "x", "--gone", "--count", "1"],
        ];
        for args in cases {
            assert!(Harness::try_parse_from(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn plain_wait_has_no_predicates() {
        let UiCmd::Wait { predicates, .. } = parse(&["wait", "x"]) else {
            panic!("wait");
        };
        assert!(predicates.is_empty());
    }

    #[test]
    fn desktop_failure_keeps_details_and_action_id() {
        let response = serde_json::json!({
            "error": "no match",
            "code": "assert_failed",
            "details": { "matched": 0, "actual": [{ "id": "a", "label": "A", "role": "button" }] }
        });
        let error = response_error(&response, "id-1").expect("error");
        assert_eq!(error.code, "assert_failed");
        assert_eq!(error.exit_code(), ExitCode::Business);
        assert_eq!(error.details["actionId"], "id-1");
        assert_eq!(error.details["matched"], 0);

        let shape = ui_shape::ControlShape {
            fields: None,
            compact: true,
        };
        let Err(error) = shaped(Err(error), &shape) else {
            panic!("error");
        };
        assert_eq!(
            error.details["actual"],
            serde_json::json!([{ "id": "a", "role": "button" }])
        );

        let legacy = response_error(
            &serde_json::json!({ "error": "x", "code": "new_code" }),
            "id-2",
        )
        .expect("error");
        assert_eq!(legacy.code, "action_failed");
        assert_eq!(legacy.details, serde_json::json!({ "actionId": "id-2" }));
        assert!(response_error(&serde_json::json!({ "ok": true }), "id-3").is_none());
    }

    #[test]
    fn unknown_field_is_a_usage_error() {
        assert!(Harness::try_parse_from(["ui", "actions", "--fields", "secret"]).is_err());
    }
}
