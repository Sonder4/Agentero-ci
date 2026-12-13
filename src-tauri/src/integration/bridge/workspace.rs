//! Tablet workspace RPCs on the Host's paired Vault.

use super::host::vault_relative_path;
use crate::core::error::AppError;
use crate::features::paper::catalog::{self, commands::PaperListRow, papers, CapsCache};
use crate::features::vault::tree::{self, VaultTreeNode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) type AgentEventSink = Arc<dyn Fn(&str, Value) + Send + Sync>;
use tauri::{AppHandle, Manager};

const WORKSPACE_METHODS: &[&str] = &[
    "paper_open_bundle",
    "vault_tree_children",
    "paper_page_counts",
    "paper_reading_activity_batch",
    "catalog_list_properties",
    "agent_list_skills",
    "agent_resolve_citation",
    "agent_warm",
];

pub(super) const EVENTS: &[&str] = &[
    "agent:models",
    "agent:collaboration",
    "agent:effort",
    "agent:fast-mode",
    "agent:commands",
    "agent:session-info",
    "agent:ask-user-request",
    "agent:elicitation-request",
    "agent:registry-changed",
];

pub(super) const VAULT_EVENTS: &[&str] = &[
    "vault:file-changed",
    "paper:imported",
    "paper:assets-ready",
    "paper:renamed",
];

const CAPABILITIES: &[&str] = &[
    "vault_info",
    "vault_search",
    "vault_tree_build",
    "vault_tree_children",
    "vault_read_text",
    "vault_write_text",
    "paper_get",
    "paper_list",
    "paper_set_is_read",
    "paper_set_tags",
    "paper_open_bundle",
    "paper_page_counts",
    "paper_reading_activity_batch",
    "catalog_list_properties",
    "bridge_file_info",
    "bridge_paper_pdf_info",
    "bridge_read_bytes",
    "agent_list_agents",
    "agent_scan_catalog",
    "agent_probe_catalog",
    "agent_run_once",
    "agent_warm",
    "agent_cancel_run",
    "agent_steer_run",
    "agent_respond_permission",
    "agent_respond_elicitation",
    "agent_respond_ask_user",
    "agent_list_sessions",
    "agent_load_session",
    "agent_delete_session",
    "agent_list_skills",
    "agent_resolve_citation",
    "writing_project_list",
    "writing_tree_list",
    "writing_file_read",
    "writing_file_write",
    "writing_project_inspect",
    "writing_build_artifacts",
    "writing_compile_enqueue",
    "writing_compile_cancel",
    "writing_pdf_info",
    "vault_read_text_versioned",
    "vault_write_text_versioned",
    "paper_marks_list",
    "paper_mark_get",
    "paper_mark_apply",
    "paper_import_local_pdf",
    "path_list_trash",
    "path_trash",
    "path_restore_item",
    "latex_synctex_forward",
    "latex_synctex_backward",
];

pub(super) fn vault_info(root: &Path, vault_id: &str) -> Value {
    json!({
        "vaultId": vault_id,
        "vaultName": root.file_name().map(|name| name.to_string_lossy()).unwrap_or_default(),
        "capabilities": CAPABILITIES,
    })
}

pub(super) async fn dispatch(
    app: &AppHandle,
    root: &Path,
    method: &str,
    params: &Value,
    #[cfg_attr(target_os = "ios", allow(unused_variables))] request_sink: impl FnOnce()
        -> AgentEventSink,
) -> Option<Result<Value, AppError>> {
    let projection = method == "paper_list"
        && params.get("projection").and_then(Value::as_str) == Some("desktop");
    if !projection && method != "vault_tree_build" && !WORKSPACE_METHODS.contains(&method) {
        return None;
    }
    #[cfg(not(target_os = "ios"))]
    if method == "agent_warm" {
        return Some(warm(app, root, params, request_sink()).await);
    }
    #[cfg(target_os = "ios")]
    if method == "agent_warm" {
        return Some(Err(AppError::message(
            "Agent warm-up is unavailable on this target",
        )));
    }
    Some(read_workspace(app, root, method, params).await)
}

async fn read_workspace(
    app: &AppHandle,
    root: &Path,
    method: &str,
    params: &Value,
) -> Result<Value, AppError> {
    let app = app.clone();
    let root = root.to_path_buf();
    let method = method.to_string();
    let params = params.clone();
    tokio::task::spawn_blocking(move || read(&app, &root, &method, &params))
        .await
        .map_err(|error| AppError::message(format!("Bridge workspace task failed: {error}")))?
}

fn read(app: &AppHandle, root: &Path, method: &str, params: &Value) -> Result<Value, AppError> {
    match method {
        "paper_list" => {
            let caps = app.state::<CapsCache>();
            encode(paper_rows(root, &caps)?)
        }
        "paper_open_bundle" => {
            let relative = string(params, "path")?;
            let caps = app.state::<CapsCache>();
            paper_bundle(root, relative, &caps)
        }
        "vault_tree_build" | "vault_tree_children" => {
            let caps = app.state::<CapsCache>();
            let nodes = if method == "vault_tree_build" {
                tree::build_tree(root, &caps)
            } else {
                let relative = string(params, "dirPath")?;
                let dir = if relative.is_empty() {
                    root.to_path_buf()
                } else {
                    visible_path(root, relative)?
                };
                tree::list_children(root, &dir, &caps)?
            };
            encode(relative_nodes(root, nodes))
        }
        "paper_page_counts" => encode(papers::list_page_counts(root)?),
        "paper_reading_activity_batch" => {
            let paths: Vec<String> =
                serde_json::from_value(params.get("paths").cloned().unwrap_or(Value::Null))?;
            let safe_paths: Vec<_> = paths
                .into_iter()
                .filter(|path| {
                    visible_path(root, path).is_ok_and(|dir| {
                        dir.is_dir()
                            && check_optional_path(root, &dir.join("marks")).is_ok()
                            && safe_marks(root, &dir.join("marks"))
                    })
                })
                .collect();
            encode(
                crate::features::pdf::marks::activity::collect_reading_activity(root, &safe_paths),
            )
        }
        "catalog_list_properties" => encode(catalog::properties::list_properties(root)?),
        "agent_list_skills" => encode(
            crate::features::agent::list_agent_skills(Some(&root.to_string_lossy()))
                .into_iter()
                .filter(|skill| {
                    matches!(
                        skill.source,
                        crate::features::agent::models::AgentSkillSource::Vault
                    )
                })
                .collect::<Vec<_>>(),
        ),
        "agent_resolve_citation" => {
            let source = string(params, "source")?;
            let (path, _) =
                agentero_core::features::pdf::citation::parse_citation_source(source)
                    .ok_or_else(|| AppError::message("A Vault-relative citation is required"))?;
            let target = visible_path(root, &path)?;
            let folder = if target.is_dir() {
                target.as_path()
            } else {
                target.parent().unwrap_or(root)
            };
            check_optional_path(root, &folder.join("marks"))?;
            if !safe_marks(root, &folder.join("marks")) {
                return Err(AppError::message("Citation data escapes the Vault"));
            }
            encode(crate::features::agent::citation::resolve_citation(
                root, source,
            )?)
        }
        _ => Err(AppError::message("Bridge workspace method is unavailable")),
    }
}

fn paper_rows(root: &Path, caps: &CapsCache) -> Result<Vec<PaperListRow>, AppError> {
    Ok(papers::list_all_unique_by_id(root)?
        .into_iter()
        .map(|paper| {
            let has_pdf = !paper.path.is_empty()
                && caps
                    .caps_for(root, &paper.path)
                    .pdf_path
                    .as_deref()
                    .and_then(|path| resource_reference(root, &path.to_string_lossy()))
                    .is_some();
            PaperListRow { paper, has_pdf }
        })
        .collect())
}

fn paper_bundle(root: &Path, relative: &str, caps: &CapsCache) -> Result<Value, AppError> {
    let folder = visible_path(root, relative)?;
    check_optional_path(root, &folder.join("NOTES.md"))?;
    let mut bundle = catalog::commands::paper_open_bundle_inner(root, relative, Some(caps))?;
    bundle.pdf_path = bundle
        .pdf_path
        .as_deref()
        .and_then(|path| resource_reference(root, path));
    encode(bundle)
}

fn visible_path(root: &Path, raw: &str) -> Result<PathBuf, AppError> {
    let path = vault_relative_path(root, raw, false)?;
    if scoped_relative(root, raw).is_none()
        || scoped_relative(root, &path.to_string_lossy()).is_none()
    {
        return Err(AppError::domain(
            "bridge_path_invalid",
            "Expected a visible path inside the shared Vault",
        ));
    }
    Ok(path)
}

fn resource_reference(root: &Path, raw: &str) -> Option<String> {
    let relative = scoped_relative(root, raw)?;
    visible_path(root, &relative).ok()?;
    Some(relative)
}

fn string<'a>(params: &'a Value, name: &str) -> Result<&'a str, AppError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::message(format!("{name} is required")))
}

fn encode(value: impl serde::Serialize) -> Result<Value, AppError> {
    serde_json::to_value(value).map_err(AppError::from)
}

fn check_optional_path(root: &Path, path: &Path) -> Result<(), AppError> {
    match path.symlink_metadata() {
        Ok(_) => {
            let resolved = path.canonicalize()?;
            if !resolved.starts_with(root) {
                return Err(AppError::message("Bridge path escapes the Vault"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn safe_marks(root: &Path, dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .into_iter()
            .all(|entry| entry.is_ok_and(|entry| check_optional_path(root, &entry.path()).is_ok())),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

fn scoped_relative(root: &Path, raw: &str) -> Option<String> {
    let relative = crate::core::fs::vault_relative(root, raw)?;
    if relative.is_empty()
        || relative
            .split('/')
            .any(|part| part.starts_with('.') || part.contains(':'))
    {
        return None;
    }
    Some(relative)
}

fn relative_nodes(root: &Path, nodes: Vec<VaultTreeNode>) -> Vec<VaultTreeNode> {
    nodes
        .into_iter()
        .filter_map(|mut node| {
            node.path = scoped_relative(root, &node.path)?;
            if let Some(children) = node.children.take() {
                node.children = Some(relative_nodes(root, children));
            }
            Some(node)
        })
        .collect()
}

fn vault_event(root: &Path, payload: &Value) -> Option<Value> {
    let paths: Vec<_> = payload
        .get("paths")?
        .as_array()?
        .iter()
        .filter_map(|path| {
            let path = path.as_str()?;
            PathBuf::from(path)
                .is_absolute()
                .then(|| scoped_relative(root, path))
                .flatten()
        })
        .collect();
    if paths.is_empty() {
        return None;
    }
    let mut event = json!({"paths": paths, "kind": payload.get("kind")?.as_str()?});
    if let Some(rename) = payload.get("rename") {
        let relative = |key| {
            let path = rename.get(key)?.as_str()?;
            Path::new(path)
                .is_absolute()
                .then(|| scoped_relative(root, path))
                .flatten()
        };
        if let (Some(from), Some(to)) = (relative("from"), relative("to")) {
            event["rename"] = json!({"from": from, "to": to});
        }
    }
    Some(event)
}

pub(super) fn scoped_event(
    root: &Path,
    vault_id: &str,
    name: &str,
    payload: &Value,
) -> Option<Value> {
    if name == "vault:file-changed" {
        return vault_event(root, payload);
    }
    let origin = payload.get("vaultId")?.as_str()?;
    if crate::core::fs::canonicalize_best_effort(Path::new(origin)) != *root {
        return None;
    }
    let mut event = payload.clone();
    event["vaultId"] = Value::String(vault_id.to_string());
    for field in ["path", "oldPath", "newPath"] {
        if let Some(path) = event.get(field).and_then(Value::as_str) {
            if path.is_empty() && field == "path" {
                continue;
            }
            event[field] = Value::String(scoped_relative(root, path)?);
        }
    }
    if let Some(sources) = event.get("updatedSources") {
        let sources = sources
            .as_array()?
            .iter()
            .map(|source| scoped_relative(root, source.as_str()?))
            .collect::<Option<Vec<_>>>()?;
        event["updatedSources"] = serde_json::to_value(sources).ok()?;
    }
    Some(event)
}

#[cfg(not(target_os = "ios"))]
async fn warm(
    app: &AppHandle,
    root: &Path,
    params: &Value,
    sink: AgentEventSink,
) -> Result<Value, AppError> {
    use crate::features::agent::AgentEventEmitter;
    use crate::features::agent::{
        models::WarmRequest, service, AgentRegistry, AgentWarmGate, AgentWarmPool, RemoteAgentHosts,
    };

    let mut request: WarmRequest =
        serde_json::from_value(params.get("request").unwrap_or(params).clone())?;
    let registry = app.state::<AgentRegistry>();
    let enabled = service::list_enabled_agents(registry.inner())?;
    let agent_id = request
        .agent_id
        .take()
        .or(enabled.default_id)
        .ok_or_else(|| AppError::message("No Agent is enabled for Bridge"))?;
    if !enabled.enabled || !enabled.agents.iter().any(|agent| agent.id == agent_id) {
        return Err(AppError::message("This Agent is disabled for Bridge"));
    }
    request.agent_id = Some(agent_id);
    request.vault_path = Some(root.to_string_lossy().into_owned());
    let events = AgentEventEmitter::new(app.clone(), "bridge-agent-warm").with_sink(sink);
    let remote = app.state::<Arc<dyn RemoteAgentHosts>>();
    let response = crate::features::agent::commands::warm_with_events(
        events,
        &registry,
        remote.inner().as_ref(),
        &app.state::<AgentWarmGate>(),
        app.state::<Arc<AgentWarmPool>>().inner().clone(),
        request,
    )
    .await;
    encode(response)
}
