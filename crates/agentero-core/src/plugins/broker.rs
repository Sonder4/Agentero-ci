//! Shared capability broker for trusted host adapters. Contract maturity does
//! not determine plugin access; grants and the core denylist do.
use crate::{
    features::paper::catalog::papers,
    fs::{atomic_write, sanitize_vault_rel},
};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub type Reply = Result<Value, String>;
pub type Handler = for<'a> fn(&Context<'a>, &Value, &str) -> Reply;

/// Host-owned state that cannot be safely inferred by a standalone process.
pub trait HostEnv {
    /// Reject writes if cancellation or unsaved editors make them unsafe.
    fn guard_write(&self, rel: &str) -> Result<(), String>;
    /// Move with host-specific editor and wiki-index coordination.
    fn move_paper(&self, vault: &Path, source: &str, destination: &str) -> Reply;
    /// Execute a semantic operation using the host's selected local model.
    fn paper_semantic(
        &self,
        _vault: &Path,
        _action: &str,
        _input: &str,
        _offset: usize,
        _limit: usize,
        _force: bool,
    ) -> Reply {
        Err("plugin_operation_unavailable".into())
    }
    /// OAuth account metadata for a declared `network.secrets` key.
    ///
    /// Default: no OAuth accounts are available in this host. The desktop host
    /// overrides it; a standalone broker has nothing to offer. Implementations
    /// must return metadata only — never a token, refresh token or client secret.
    fn oauth_accounts(&self, _key: &str) -> Result<Value, String> {
        Err("plugin_operation_unavailable".into())
    }
    /// Make one account the default for a declared key.
    fn oauth_set_default(&self, _key: &str, _account_id: &str) -> Result<Value, String> {
        Err("plugin_operation_unavailable".into())
    }
    /// Record that a plugin hit insufficient permission on this account.
    fn oauth_report_insufficient(&self, _key: &str, _account_id: &str) -> Result<Value, String> {
        Err("plugin_operation_unavailable".into())
    }
}

pub struct Context<'a> {
    pub vault: &'a Path,
    pub plugin_id: &'a str,
    pub grants: &'a [String],
    pub env: &'a dyn HostEnv,
}

fn encode(value: impl Serialize) -> Reply {
    serde_json::to_value(value).map_err(|e| e.to_string())
}
fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| s.len() <= 131072)
        .ok_or_else(|| format!("plugin_invalid_argument: {key}"))
}
fn fields(args: &Value, allowed: &[&str]) -> Result<(), String> {
    let object = args.as_object().ok_or("plugin_invalid_arguments")?;
    if object.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err("plugin_invalid_arguments".into());
    }
    Ok(())
}
fn revision(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}
fn paper(vault: &Path, args: &Value) -> Result<papers::PaperRecord, String> {
    match papers::lookup_paper_ref(vault, text(args, "ref")?).map_err(|e| e.to_string())? {
        papers::PaperRefLookup::Found(row) => Ok(*row),
        papers::PaperRefLookup::NotFound => Err("paper_not_found".into()),
        _ => Err("paper_ambiguous".into()),
    }
}
fn projection(row: papers::PaperRecord) -> Value {
    json!({"id":row.id,"path":row.path,"title":row.title,"authors":row.authors,"year":row.year,
        "abstract":row.abstract_text,"isRead":row.is_read,"tags":row.tags})
}
/// Reject hidden/managed paths and symlink traversal, including missing write targets.
///
/// Public so a host can validate a path for an operation it runs outside the
/// synchronous broker (for example `net.download`) with the same rules.
pub fn target(root: &Path, raw: &str) -> Result<PathBuf, String> {
    if raw.starts_with(['/', '\\']) || raw.contains(':') {
        return Err("plugin_invalid_path".into());
    }
    let rel = sanitize_vault_rel(raw)?;
    let mut path = root.to_path_buf();
    for segment in rel.split('/') {
        if segment.starts_with('.') || segment.eq_ignore_ascii_case("AGENTS.md") {
            return Err("plugin_managed_path".into());
        }
        path.push(segment);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err("plugin_symlink_denied".into()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(path)
}
fn read_text(path: &Path) -> Result<String, String> {
    match fs::metadata(path) {
        Ok(meta) if meta.len() > 128 * 1024 => return Err("plugin_text_limit".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e.to_string()),
        _ => {}
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}
fn authorize(grants: &[String], op: &str) -> Result<&'static crate::ops::OpSpec, String> {
    if crate::ops::is_plugin_operation_forbidden(op) {
        return Err("plugin_operation_denied".into());
    }
    let spec = crate::ops::get(op).ok_or("plugin_operation_denied")?;
    if spec.permission == crate::ops::OpPermission::Reserved
        || crate::ops::is_plugin_operation_forbidden(&spec.id)
    {
        return Err("plugin_operation_denied".into());
    }
    let permission = serde_json::to_value(spec.permission).map_err(|e| e.to_string())?;
    if !grants
        .iter()
        .any(|p| Some(p.as_str()) == permission.as_str())
    {
        return Err("plugin_permission_denied".into());
    }
    Ok(spec)
}

/// Research Lab registry and campaign access shared with the MCP server.
fn app_str(error: crate::error::AppError) -> String {
    format!("{}: {error}", error.code())
}

fn handle_lab(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    lab_operation(ctx.vault, args, op, Some(ctx.env))
}

/// Read Lab data from a Vault that the caller has already authorized.
pub fn read_lab(vault: &Path, args: &Value, op: &str) -> Reply {
    lab_operation(vault, args, op, None)
}

fn lab_operation(vault: &Path, args: &Value, op: &str, host: Option<&dyn HostEnv>) -> Reply {
    use crate::features::lab::machines::load_machines;
    use crate::features::lab::store::{LabStore, EXPERIMENTS_DIR};
    let store = LabStore::new(vault.to_path_buf());
    if op != "lab.machines.list" {
        target(vault, EXPERIMENTS_DIR)?;
    }
    match op {
        "lab.machines.list" => {
            fields(args, &["vault"])?;
            let items: Vec<_> = load_machines(Some(vault))
                .map_err(app_str)?
                .into_iter()
                .map(|machine| {
                    serde_json::json!({
                        "id": machine.id,
                        "kind": machine.kind,
                        "label": machine.label,
                        "tags": machine.tags,
                    })
                })
                .collect();
            Ok(serde_json::json!({ "items": items }))
        }
        "lab.campaigns.list" => {
            fields(args, &["vault"])?;
            let items = store.list_campaigns().map_err(app_str)?;
            Ok(serde_json::json!({ "items": items }))
        }
        "lab.campaigns.get" => {
            fields(args, &["vault", "campaign"])?;
            let campaign_id = text(args, "campaign")?;
            let campaign = store.load_campaign(campaign_id).map_err(app_str)?;
            let runs = store.list_runs(campaign_id).map_err(app_str)?;
            Ok(serde_json::json!({
                "campaign": campaign,
                "runs": runs,
                "resultsTable": LabStore::results_table_rel(campaign_id),
            }))
        }
        "lab.campaigns.create" => {
            fields(
                args,
                &[
                    "vault",
                    "title",
                    "goal",
                    "kind",
                    "autonomy",
                    "metric",
                    "direction",
                    "defaultMachine",
                    "maxRuns",
                ],
            )?;
            let title = text(args, "title")?;
            host.ok_or("plugin_operation_unavailable")?
                .guard_write(EXPERIMENTS_DIR)?;
            let kind = match args.get("kind").and_then(Value::as_str) {
                Some("eln") => crate::features::lab::model::CampaignKind::Eln,
                _ => crate::features::lab::model::CampaignKind::Ml,
            };
            let autonomy = match args.get("autonomy").and_then(Value::as_str) {
                Some("eln") => crate::features::lab::model::AutonomyMode::Eln,
                Some("autoresearch") | Some("autoResearch") => {
                    crate::features::lab::model::AutonomyMode::AutoResearch
                }
                _ => crate::features::lab::model::AutonomyMode::Copilot,
            };
            let primary_metric = args.get("metric").and_then(Value::as_str).map(|name| {
                crate::features::lab::model::PrimaryMetric {
                    name: name.to_string(),
                    direction: match args.get("direction").and_then(Value::as_str) {
                        Some("lower") => crate::features::lab::model::MetricDirection::Lower,
                        _ => crate::features::lab::model::MetricDirection::Higher,
                    },
                    baseline: None,
                    target: None,
                }
            });
            let default_machine = args
                .get("defaultMachine")
                .and_then(Value::as_str)
                .map(str::to_string);
            let mut allowed = Vec::new();
            if let Some(machine) = default_machine.clone() {
                allowed.push(machine);
            }
            let record = store
                .create_campaign(crate::features::lab::store::CreateCampaignInput {
                    id: None,
                    title: title.to_string(),
                    goal: args.get("goal").and_then(Value::as_str).map(str::to_string),
                    kind,
                    autonomy,
                    primary_metric,
                    default_machine,
                    allowed_machines: allowed,
                    repo_path: None,
                    base_branch: None,
                    env_cmd: None,
                    linked_papers: Vec::new(),
                    linked_notes: Vec::new(),
                    budget: crate::features::lab::model::CampaignBudget {
                        max_runs: args
                            .get("maxRuns")
                            .and_then(Value::as_u64)
                            .map(|value| value as u32),
                        max_duration_mins: None,
                    },
                    locale: None,
                })
                .map_err(app_str)?;
            Ok(serde_json::json!({
                "campaign": record,
                "resultsTable": LabStore::results_table_rel(&record.id),
            }))
        }
        "lab.runs.list" => {
            fields(args, &["vault", "campaign", "status"])?;
            let mut runs = match args.get("campaign").and_then(Value::as_str) {
                Some(campaign) => store.list_runs(campaign).map_err(app_str)?,
                None => store.list_all_runs().map_err(app_str)?,
            };
            if let Some(wanted) = args.get("status").and_then(Value::as_str) {
                runs.retain(|run| run.status.as_str() == wanted);
            }
            Ok(serde_json::json!({ "items": runs }))
        }
        _ => Err(format!("plugin_operation_unavailable: {op}")),
    }
}

/// Resolve a capability to its implementation when building the operation catalog.
pub(crate) fn handler_for(op: &str) -> Option<Handler> {
    match op {
        "vault.list" => Some(handle_vault_list),
        "paper.get" => Some(handle_paper_get),
        "paper.list" => Some(handle_paper_list),
        "paper.paths" => Some(handle_paper_paths),
        "paper.semantic.status" | "paper.semantic.rebuild" | "paper.semantic.query" => {
            Some(handle_paper_semantic)
        }
        "paper.set_read" => Some(handle_paper_set_read),
        "paper.set_meta" => Some(handle_paper_set_meta),
        "paper.tag.list" => Some(handle_paper_tag_list),
        "paper.tag.add" => Some(handle_paper_tag_add),
        "paper.tag.rm" => Some(handle_paper_tag_add),
        "paper.tag.set" => Some(handle_paper_tag_add),
        "file.list" => Some(handle_file_list),
        "file.read" => Some(handle_file_read),
        "file.write" => Some(handle_file_read),
        "paper.notes.get" => Some(handle_file_read),
        "paper.notes.write" => Some(handle_file_read),
        "vault.search" => Some(handle_vault_search),
        "page.read" => Some(handle_page_read),
        "paper.move" => Some(handle_paper_move),
        "layout.list" => Some(handle_layout_list),
        "layout.get" => Some(handle_layout_get),
        "table.query" => Some(handle_table_query),
        "table.upsert" | "table.update_cells" => Some(handle_table_write),
        "describe" => Some(handle_describe),
        "lab.machines.list"
        | "lab.campaigns.list"
        | "lab.campaigns.get"
        | "lab.campaigns.create"
        | "lab.runs.list" => Some(handle_lab),
        "feed.list" | "feed.items" | "feed.read" | "feed.remove" => Some(handle_feed),
        "oauth.accounts" => Some(handle_oauth_accounts),
        "oauth.connect" => Some(handle_oauth_connect),
        "oauth.disconnect" => Some(handle_oauth_disconnect),
        "oauth.setDefault" => Some(handle_oauth_set_default),
        "oauth.reportInsufficientScopes" => Some(handle_oauth_insufficient),
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        "mark.list" | "mark.get" => Some(handle_mark_read),
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        "mark.update" | "mark.delete" => Some(handle_mark_write),
        _ => None,
    }
}

/// Field names a plugin must never receive, at any depth. Account metadata is
/// allowed to describe a credential's state, never the credential.
const SECRET_FIELDS: &[&str] = &[
    "token",
    "accesstoken",
    "access_token",
    "refreshtoken",
    "refresh_token",
    "idtoken",
    "id_token",
    "clientsecret",
    "client_secret",
    "authorizationcode",
    "codeverifier",
    "code_verifier",
    "password",
    "secret",
    "apikey",
    "api_key",
];

fn scrubbed_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase().replace('-', "_");
    let collapsed = normalized.replace('_', "");
    SECRET_FIELDS
        .iter()
        .any(|bad| normalized == *bad || collapsed == bad.replace('_', ""))
}

/// Remove any secret-shaped field from an OAuth reply. Hosts already return
/// metadata only; this is the contract check that keeps a future host change
/// from leaking a token through the broker.
fn scrub_secrets(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(key, _)| !scrubbed_key(key))
                .map(|(key, value)| (key, scrub_secrets(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(scrub_secrets).collect()),
        other => other,
    }
}

fn oauth_key(args: &Value) -> Result<&str, String> {
    args.get("key")
        .and_then(Value::as_str)
        .filter(|key| !key.is_empty() && key.len() <= 64)
        .ok_or_else(|| "plugin_invalid_argument: key".into())
}

fn oauth_account_id(args: &Value) -> Result<&str, String> {
    args.get("accountId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 200)
        .ok_or_else(|| "plugin_invalid_argument: accountId".into())
}

fn handle_oauth_accounts(ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["key"])?;
    let key = oauth_key(args)?;
    Ok(scrub_secrets(ctx.env.oauth_accounts(key)?))
}

fn handle_oauth_set_default(ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["key", "accountId"])?;
    let key = oauth_key(args)?;
    let account_id = oauth_account_id(args)?;
    Ok(scrub_secrets(ctx.env.oauth_set_default(key, account_id)?))
}

fn handle_oauth_insufficient(ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["key", "accountId"])?;
    let key = oauth_key(args)?;
    let account_id = oauth_account_id(args)?;
    Ok(scrub_secrets(
        ctx.env.oauth_report_insufficient(key, account_id)?,
    ))
}

/// Sign-in opens a browser and waits for a redirect, so the host owns it: a
/// synchronous broker call cannot hold that flow. The interactive entry point is
/// the app's own settings UI; see docs/development/plugin-platform.md.
fn handle_oauth_connect(_ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["key"])?;
    oauth_key(args)?;
    Err("plugin_operation_unavailable".into())
}

/// Disconnect revokes the grant over the network before clearing local state, so
/// it is async for the same reason as sign-in.
fn handle_oauth_disconnect(_ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["key", "accountId"])?;
    oauth_key(args)?;
    oauth_account_id(args)?;
    Err("plugin_operation_unavailable".into())
}

fn handle_describe(_ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    fields(args, &["op"])?;
    match args.get("op") {
        None | Some(Value::Null) => encode(crate::ops::summaries()),
        Some(Value::String(id)) => encode(crate::ops::get(id).ok_or("operation_not_found")?),
        _ => Err("plugin_invalid_argument: op".into()),
    }
}

/// Reuse the same query implementation as the built-in CLI and MCP tool.
fn handle_table_query(ctx: &Context<'_>, args: &Value, _op: &str) -> Reply {
    use crate::features::research_table::{query, QueryFilter};
    fields(
        args,
        &[
            "path",
            "registryId",
            "field",
            "equals",
            "includeArchived",
            "limit",
            "offset",
        ],
    )?;
    let path = text(args, "path")?;
    target(ctx.vault, path)?;
    let optional_text = |name| -> Result<Option<String>, String> {
        match args.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) if value.len() <= 131072 => Ok(Some(value.clone())),
            _ => Err(format!("plugin_invalid_argument: {name}")),
        }
    };
    let optional_integer = |name| -> Result<Option<i64>, String> {
        match args.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_i64()
                .map(Some)
                .ok_or_else(|| format!("plugin_invalid_argument: {name}")),
        }
    };
    let include_archived = match args.get("includeArchived") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err("plugin_invalid_argument: includeArchived".into()),
    };
    let filter = QueryFilter {
        registry_id: optional_text("registryId")?,
        field: optional_text("field")?,
        equals: args.get("equals").cloned(),
        include_archived,
        limit: optional_integer("limit")?,
        offset: optional_integer("offset")?,
    };
    encode(query(ctx.vault, path, &filter).map_err(|e| e.to_string())?)
}

/// Row and cell writes reuse the core mutation used by `agentero table` and the
/// MCP tools. The host write guard runs first, so headless hosts fail closed.
fn handle_table_write(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    use crate::features::research_table::{update_cells, upsert, CellUpdate, RowInput};
    let items = if op == "table.upsert" {
        "rows"
    } else {
        "cells"
    };
    fields(
        args,
        &[
            "path",
            "expectedRevision",
            items,
            "idempotencyKey",
            "includeArchived",
        ],
    )?;
    let path = text(args, "path")?;
    target(ctx.vault, path)?;
    let expected = args
        .get("expectedRevision")
        .and_then(Value::as_u64)
        .ok_or("plugin_invalid_argument: expectedRevision")?;
    let key = match args.get("idempotencyKey") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if value.len() <= 256 => Some(value.as_str()),
        _ => return Err("plugin_invalid_argument: idempotencyKey".into()),
    };
    let include_archived = match args.get("includeArchived") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err("plugin_invalid_argument: includeArchived".into()),
    };
    let list = args
        .get(items)
        .and_then(Value::as_array)
        .filter(|list| list.len() <= 1000)
        .ok_or_else(|| format!("plugin_invalid_argument: {items}"))?;
    let registry_id = |item: &Value| -> Result<Option<String>, String> {
        match item.get("registryId") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(id)) if id.len() <= 256 => Ok(Some(id.clone())),
            _ => Err("plugin_invalid_argument: registryId".into()),
        }
    };
    ctx.env.guard_write(path)?;
    let out = if op == "table.upsert" {
        let rows = list
            .iter()
            .map(|row| {
                fields(row, &["registryId", "values"])?;
                let values = row
                    .get("values")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or("plugin_invalid_argument: values")?;
                Ok(RowInput {
                    registry_id: registry_id(row)?,
                    values,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        upsert(ctx.vault, path, expected, &rows, key, include_archived)
    } else {
        let cells = list
            .iter()
            .map(|cell| {
                fields(cell, &["registryId", "field", "value"])?;
                Ok(CellUpdate {
                    registry_id: registry_id(cell)?.ok_or("plugin_invalid_argument: registryId")?,
                    field: text(cell, "field")?.to_owned(),
                    value: cell.get("value").cloned().unwrap_or(Value::Null),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        update_cells(ctx.vault, path, expected, &cells, key, include_archived)
    };
    encode(out.map_err(|e| e.to_string())?)
}

/// Execute a single broker request. Callers must serialize this operation with
/// grant revocation and maintain their own host/editor locking.
pub fn dispatch(ctx: &Context<'_>, op: &str, args: &Value) -> Reply {
    if !ctx
        .plugin_id
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase)
        || ctx.plugin_id.len() > 80
        || !ctx
            .plugin_id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b".-".contains(&c))
    {
        return Err("plugin_invalid_manifest".into());
    }
    if op.starts_with("storage.") {
        return storage(ctx, op, args);
    }
    let spec = authorize(ctx.grants, op)?;
    if spec.id != op {
        return Err("plugin_operation_denied".into());
    }
    let handler = spec.plugin_handler.ok_or("plugin_operation_unavailable")?;
    handler(ctx, args, &spec.id)
}

fn handle_vault_list(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &[])?;
    Ok(json!([{"id":"current","name":root.file_name().unwrap_or_default().to_string_lossy()}]))
}

fn handle_paper_get(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref"])?;
    Ok(projection(paper(root, args)?))
}

fn handle_paper_list(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["query", "offset", "limit"])?;
    let query = args["query"].as_str().unwrap_or("").to_lowercase();
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(50).min(100) as usize;
    let rows = papers::list_all(root).map_err(|e| e.to_string())?;
    Ok(
        json!({"items":rows.into_iter().filter(|p| p.title.to_lowercase().contains(&query)).skip(offset).take(limit).map(projection).collect::<Vec<_>>()}),
    )
}

fn handle_paper_semantic(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let number = |key: &str, default: usize| -> Result<usize, String> {
        args.get(key).map_or(Ok(default), |v| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("plugin_invalid_argument: {key}"))
        })
    };
    match op {
        "paper.semantic.status" => {
            fields(args, &[])?;
            encode(
                crate::features::paper::discovery::semantic_index::status(root, None)
                    .map_err(|e| e.to_string())?,
            )
        }
        "paper.semantic.rebuild" => {
            fields(args, &["prefix", "offset", "limit", "force"])?;
            let prefix = if args.get("prefix").is_some() {
                text(args, "prefix")?
            } else {
                "papers"
            };
            target(root, prefix)?;
            let force = args.get("force").map_or(Ok(false), |v| {
                v.as_bool().ok_or("plugin_invalid_argument: force")
            })?;
            ctx.env.guard_write(prefix)?;
            ctx.env.paper_semantic(
                root,
                "rebuild",
                prefix,
                number("offset", 0)?,
                number("limit", 10)?,
                force,
            )
        }
        _ => {
            fields(args, &["query", "topK"])?;
            ctx.env.paper_semantic(
                root,
                "query",
                text(args, "query")?,
                0,
                number("topK", 10)?,
                false,
            )
        }
    }
}

fn handle_paper_paths(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref"])?;
    let row = paper(root, args)?;
    let dir = target(root, &row.path)?;
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())?.take(100) {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && !entry.file_type().map_err(|e| e.to_string())?.is_symlink() {
            files.push(format!("{}/{name}", row.path));
        }
    }
    Ok(json!({"path":row.path,"files":files}))
}

fn handle_paper_set_read(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref", "isRead"])?;
    let row = paper(root, args)?;
    let value = args["isRead"].as_bool().ok_or("plugin_invalid_arguments")?;
    papers::set_is_read(root, &row.path, value)
        .map(projection)
        .map_err(|e| e.to_string())
}

fn handle_paper_set_meta(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(
        args,
        &[
            "ref",
            "publication",
            "title",
            "date",
            "doi",
            "arxivId",
            "authors",
        ],
    )?;
    let row = paper(root, args)?;
    let patch: papers::PaperMetaPatch =
        serde_json::from_value(args.clone()).map_err(|_| "plugin_invalid_arguments")?;
    target(root, &row.path)?;
    target(root, &format!("{}/metadata.json", row.path))?;
    if patch.title.is_some() {
        let notes = format!("{}/NOTES.md", row.path);
        target(root, &notes)?;
        ctx.env.guard_write(&notes)?;
    }
    let updated = papers::update_meta(root, &row.path, &patch).map_err(|e| e.to_string())?;
    let mut result = projection(updated.clone());
    result["publication"] = json!(updated.publication);
    result["date"] = json!(updated.date);
    result["doi"] = json!(updated.doi);
    result["arxivId"] = json!(updated.arxiv_id);
    Ok(result)
}

fn handle_paper_tag_list(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &[])?;
    Ok(json!(papers::list_tags(root, false)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|tag| json!({"name":tag.name,"count":tag.count}))
        .collect::<Vec<_>>()))
}

fn handle_paper_tag_add(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref", "tags"])?;
    let row = paper(root, args)?;
    let raw: Vec<String> =
        serde_json::from_value(args["tags"].clone()).map_err(|_| "plugin_invalid_tags")?;
    if raw.len() > 100 {
        return Err("plugin_invalid_tags".into());
    }
    let tags = raw
        .iter()
        .map(|t| papers::parse_tag_spec(t).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    if tags.iter().any(|t| papers::is_internal_tag_name(&t.name)) {
        return Err("plugin_managed_tag".into());
    }
    let row = match op {
        "paper.tag.add" => papers::add_tags(root, &row.path, &tags),
        "paper.tag.rm" => papers::remove_tags(root, &row.path, &raw),
        _ => papers::set_user_tags(root, &row.path, &tags),
    }
    .map_err(|e| e.to_string())?;
    Ok(projection(row))
}

fn handle_file_list(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["path"])?;
    let rel = args["path"].as_str().unwrap_or("");
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        target(root, rel)?
    };
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())?.take(200) {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        entries.push(json!({"path":if rel.is_empty(){name.clone()}else{format!("{rel}/{name}")},"name":name,"isDirectory":kind.is_dir()}));
    }
    Ok(json!({"entries":entries}))
}

fn handle_file_read(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    let writing = op.ends_with("write");
    let notes = op.starts_with("paper.");
    fields(
        args,
        if notes {
            &["ref", "content", "expectedRevision", "mode"]
        } else {
            &["path", "content", "expectedRevision", "mode"]
        },
    )?;
    let rel = if notes {
        format!("{}/NOTES.md", paper(root, args)?.path)
    } else {
        text(args, "path")?.to_owned()
    };
    let path = target(root, &rel)?;
    if !notes
        && path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("NOTES.md"))
        && writing
    {
        return Err("plugin_use_notes_write".into());
    }
    let existing = read_text(&path)?;
    if !writing {
        return Ok(json!({"path":rel,"content":existing,"revision":revision(&existing)}));
    }
    ctx.env.guard_write(&rel)?;
    let next = write_snapshot(&path, &existing, args, notes)?;
    Ok(json!({"path":rel,"revision":revision(&next)}))
}

fn handle_vault_search(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["query", "limit"])?;
    let query = text(args, "query")?;
    if query.len() > 512 {
        return Err("plugin_invalid_query".into());
    }
    encode(
        crate::features::markdown::search::vault_search(
            crate::features::markdown::search::VaultSearchArgs {
                vault_path: root.to_string_lossy().into_owned(),
                query: query.into(),
                limit: Some(args["limit"].as_u64().unwrap_or(30).min(100) as usize),
                year: None,
                publication: None,
                doi: None,
                is_read: None,
            },
        )
        .map_err(|e| e.to_string())?,
    )
}

fn handle_page_read(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref", "page"])?;
    let row = paper(root, args)?;
    let page = args["page"]
        .as_u64()
        .filter(|p| *p > 0 && *p <= u32::MAX as u64)
        .ok_or("plugin_invalid_page")? as u32;
    use crate::features::pdf::layout_index;
    let layout = layout_index::load_raw_layout(root, &row.path).map_err(|e| e.to_string())?;
    let regions = layout_index::page_regions(&layout, page - 1)
        .into_iter()
        .map(|r| json!({"kind":r.kind,"text":r.text}))
        .collect::<Vec<_>>();
    Ok(json!({"page":page,"pageCount":layout_index::page_count(&layout),"regions":regions}))
}

fn handle_paper_move(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref", "destination"])?;
    let row = paper(root, args)?;
    let destination = text(args, "destination")?;
    target(root, &row.path)?;
    target(root, destination)?;
    ctx.env.guard_write(&row.path)?;
    ctx.env.move_paper(root, &row.path, destination)
}

fn handle_layout_list(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref"])?;
    let row = paper(root, args)?;
    encode(
        crate::features::pdf::layout_index::list_regions(root, &row.path, &[], None)
            .map_err(|e| e.to_string())?,
    )
}

fn handle_layout_get(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    let root = ctx.vault;
    let _ = (root, op);
    fields(args, &["ref", "id"])?;
    let row = paper(root, args)?;
    encode(
        crate::features::pdf::layout_index::get_region(root, &row.path, text(args, "id")?)
            .map_err(|e| e.to_string())?,
    )
}
/// Feed subscriptions are app-wide (not vault-scoped), hence `system:*` grants.
fn handle_feed(_ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    use crate::features::paper::discovery::feeds;
    let err = |e: crate::error::AppError| e.to_string();
    let opt_text = |key: &str| args.get(key).map(|_| text(args, key)).transpose();
    let opt_bool = |key: &str| -> Result<bool, String> {
        args.get(key)
            .map(|v| v.as_bool().ok_or(format!("plugin_invalid_argument: {key}")))
            .transpose()
            .map(Option::unwrap_or_default)
    };
    match op {
        "feed.list" => {
            fields(args, &[])?;
            encode(feeds::list().map_err(err)?)
        }
        "feed.items" => {
            fields(args, &["subscription", "filter", "limit", "full"])?;
            let filter = opt_text("filter")?.unwrap_or("all");
            if !["all", "unread", "paper", "other"].contains(&filter) {
                return Err("plugin_invalid_argument: filter".into());
            }
            let limit = match args.get("limit") {
                None => 50,
                Some(v) => v
                    .as_u64()
                    .filter(|n| (1..=200).contains(n))
                    .ok_or("plugin_invalid_argument: limit")? as u32,
            };
            let full = opt_bool("full")?;
            let subscription = opt_text("subscription")?;
            let mut page =
                encode(feeds::items(subscription, filter, limit, None, None).map_err(err)?)?;
            if !full {
                for item in page["items"].as_array_mut().into_iter().flatten() {
                    if let Some(object) = item.as_object_mut() {
                        object.remove("contentHtml");
                        object.remove("bodyMarkdown");
                    }
                }
            }
            Ok(page)
        }
        "feed.read" => {
            fields(args, &["id", "unread"])?;
            let read = !opt_bool("unread")?;
            encode(feeds::set_read(text(args, "id")?, read).map_err(err)?)
        }
        _ => {
            fields(args, &["id"])?;
            let id = text(args, "id")?;
            feeds::remove(id).map_err(err)?;
            Ok(json!({"id":id,"removed":true}))
        }
    }
}

/// Mark ids are nanoids / UUIDs; anything else could escape `marks/`.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn mark_id(args: &Value) -> Result<&str, String> {
    let id = text(args, "id")?;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        || id == "annotations"
    {
        return Err("plugin_invalid_argument: id".into());
    }
    Ok(id)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn annotation_of<'v>(items: &'v [Value], id: &str) -> Option<&'v Value> {
    items
        .iter()
        .find(|i| i["annotation"]["id"].as_str() == Some(id))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn read_mark_file(path: &Path) -> Result<Value, String> {
    serde_json::from_str(&read_text(path)?).map_err(|_| "mark_invalid".into())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn handle_mark_read(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    read_paper_marks(ctx.vault, args, op)
}

/// Run a read-only mark operation in an already authorized Vault.
/// The same path and argument validation applies to MCP and plugin callers.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn read_paper_marks(root: &Path, args: &Value, op: &str) -> Reply {
    use crate::features::pdf::locate::annotations;
    let listing = match op {
        "mark.list" => true,
        "mark.get" => false,
        _ => return Err("plugin_invalid_arguments".into()),
    };
    fields(
        args,
        if listing {
            &["ref", "kind"]
        } else {
            &["ref", "id"]
        },
    )?;
    let row = paper(root, args)?;
    let dir = target(root, &row.path)?;
    let annotations_rel = format!("{}/marks/annotations.json", row.path);
    target(root, &annotations_rel)?;
    if !listing {
        let id = mark_id(args)?;
        let rel = format!("{}/marks/{id}.json", row.path);
        let file = target(root, &rel)?;
        if file.is_file() {
            let raw = read_mark_file(&file)?;
            return Ok(
                json!({"paperPath":row.path,"path":rel,"mark":raw,"quote":annotations::quote(&raw)}),
            );
        }
        let items = annotations::load(&dir);
        let item = annotation_of(&items, id).ok_or("mark_not_found")?;
        return Ok(
            json!({"paperPath":row.path,"path":annotations_rel,"mark":item,"quote":annotations::quote(item)}),
        );
    }
    let kind = args.get("kind").map(|_| text(args, "kind")).transpose()?;
    let mut marks = Vec::new();
    let marks_dir = target(root, &format!("{}/marks", row.path))?;
    if let Ok(entries) = fs::read_dir(&marks_dir) {
        for entry in entries.flatten().take(2000) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json") else {
                continue;
            };
            if id == "annotations" || !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let Ok(raw) = read_mark_file(&entry.path()) else {
                continue;
            };
            let k = raw["kind"].as_str().unwrap_or_default();
            if kind.is_some_and(|f| !k.eq_ignore_ascii_case(f)) {
                continue;
            }
            let page = raw["page"]
                .as_u64()
                .or_else(|| raw["anchor"]["page"].as_u64());
            let quote = annotations::quote(&raw);
            marks.push(json!({"id":id,"kind":k,"page":page,"quote":quote,
                "path":format!("{}/marks/{name}", row.path)}));
        }
    }
    if kind.is_none_or(|k| k.eq_ignore_ascii_case("highlight")) {
        for item in annotations::load(&dir) {
            let anno = &item["annotation"];
            let Some(id) = anno["id"].as_str() else {
                continue;
            };
            marks.push(json!({"id":id,"kind":"highlight",
                "page":anno["pageIndex"].as_u64().map(|p| p + 1),
                "quote":annotations::quote(&item),"path":annotations_rel}));
        }
    }
    marks.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(json!({"paperPath":row.path,"marks":marks}))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn handle_mark_write(ctx: &Context<'_>, args: &Value, op: &str) -> Reply {
    use crate::features::pdf::locate::annotations;
    let root = ctx.vault;
    let deleting = op == "mark.delete";
    fields(
        args,
        if deleting {
            &["ref", "id"]
        } else {
            &["ref", "id", "comment", "markColor"]
        },
    )?;
    let row = paper(root, args)?;
    let id = mark_id(args)?;
    let dir = target(root, &row.path)?;
    let rel = format!("{}/marks/{id}.json", row.path);
    let file = target(root, &rel)?;
    let annotations_rel = format!("{}/marks/annotations.json", row.path);
    target(root, &annotations_rel)?;
    let in_annotations = annotation_of(&annotations::load(&dir), id).is_some();
    if deleting {
        if in_annotations {
            ctx.env.guard_write(&annotations_rel)?;
            annotations::remove(&dir, id).map_err(|e| e.to_string())?;
        } else if file.is_file() {
            ctx.env.guard_write(&rel)?;
            fs::remove_file(&file).map_err(|e| e.to_string())?;
        } else {
            return Err("mark_not_found".into());
        }
        return Ok(json!({"id":id,"deleted":true}));
    }
    let comment = args
        .get("comment")
        .map(|_| text(args, "comment"))
        .transpose()?;
    let color = args
        .get("markColor")
        .map(|_| text(args, "markColor"))
        .transpose()?;
    if comment.is_none() && color.is_none() {
        return Err("plugin_invalid_arguments".into());
    }
    if in_annotations {
        ctx.env.guard_write(&annotations_rel)?;
        annotations::update(&dir, id, comment, color).map_err(|e| e.to_string())?;
        return Ok(json!({"id":id,"path":annotations_rel}));
    }
    if !file.is_file() {
        return Err("mark_not_found".into());
    }
    let mut raw = read_mark_file(&file)?;
    if color.is_some() && raw["kind"].as_str() != Some("highlight") {
        return Err("mark_color_highlight_only".into());
    }
    let object = raw.as_object_mut().ok_or("mark_invalid")?;
    match comment.map(str::trim) {
        Some("") => {
            object.remove("comment");
        }
        Some(c) => {
            object.insert("comment".into(), json!(c));
        }
        None => {}
    }
    object.insert("updatedAt".into(), json!(annotations::now_iso()));
    let body = format!(
        "{}\n",
        serde_json::to_string_pretty(&raw).map_err(|e| e.to_string())?
    );
    if body.len() > 128 * 1024 {
        return Err("plugin_text_limit".into());
    }
    ctx.env.guard_write(&rel)?;
    atomic_write(&file, body.as_bytes()).map_err(|e| e.to_string())?;
    Ok(json!({"id":id,"path":rel,"mark":raw}))
}

fn write_snapshot(
    path: &Path,
    existing: &str,
    args: &Value,
    notes: bool,
) -> Result<String, String> {
    if text(args, "expectedRevision")? != revision(existing) {
        return Err("plugin_revision_conflict".into());
    }
    let content = text(args, "content")?;
    let mode = args["mode"].as_str().unwrap_or("replace");
    let next = match mode {
        "append" => format!("{existing}{content}"),
        "replace" if notes => {
            let (front, _) =
                crate::features::markdown::frontmatter::split_off_frontmatter(existing);
            let (_, body) = crate::features::markdown::frontmatter::split_off_frontmatter(content);
            format!("{front}{body}")
        }
        "replace" => content.to_owned(),
        _ => return Err("plugin_invalid_mode".into()),
    };
    if next.len() > 128 * 1024 || next.contains('\0') {
        return Err("plugin_text_limit".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    atomic_write(path, next.as_bytes()).map_err(|e| e.to_string())?;
    Ok(next)
}

fn storage(ctx: &Context<'_>, op: &str, args: &Value) -> Reply {
    fields(
        args,
        if op == "storage.set" {
            &["key", "value"]
        } else {
            &["key"]
        },
    )?;
    let key = text(args, "key")?;
    if key.len() > 128 || key.is_empty() {
        return Err("plugin_invalid_key".into());
    }
    let root = crate::paths::agentero_data_dir()
        .join("plugins")
        .join(ctx.plugin_id);
    let path = root.join(format!("{}.json", revision(&ctx.vault.to_string_lossy())));
    let mut data: Value = if path.exists() {
        serde_json::from_str(&read_text(&path)?).map_err(|e| e.to_string())?
    } else {
        json!({})
    };
    match op {
        "storage.get" => Ok(data.get(key).cloned().unwrap_or(Value::Null)),
        "storage.set" | "storage.delete" => {
            let object = data.as_object_mut().ok_or("plugin_invalid_storage")?;
            if op == "storage.set" {
                object.insert(
                    key.into(),
                    args.get("value").cloned().ok_or("plugin_invalid_value")?,
                );
            } else {
                object.remove(key);
            }
            let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
            if bytes.len() > 128 * 1024 {
                return Err("plugin_storage_limit".into());
            }
            fs::create_dir_all(root).map_err(|e| e.to_string())?;
            atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        _ => Err("plugin_operation_denied".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct TestEnv;
    impl HostEnv for TestEnv {
        fn guard_write(&self, _: &str) -> Result<(), String> {
            Err("unexpected_write".into())
        }
        fn move_paper(&self, _: &Path, _: &str, _: &str) -> Reply {
            Err("unexpected_write".into())
        }
    }

    #[test]
    fn semantic_plugin_operations_enforce_scope_and_grants() {
        let root = tempfile::tempdir().unwrap();
        let denied = Context {
            vault: root.path(),
            plugin_id: "test",
            grants: &[],
            env: &TestEnv,
        };
        assert_eq!(
            dispatch(&denied, "paper.semantic.query", &json!({"query":"test"})).unwrap_err(),
            "plugin_permission_denied"
        );
        let grants = ["vault:read".into(), "catalog:write".into()];
        let allowed = Context {
            grants: &grants,
            ..denied
        };
        assert_eq!(
            dispatch(&allowed, "paper.semantic.status", &json!({})).unwrap(),
            json!({"documents":0,"fragments":0})
        );
        assert_eq!(
            dispatch(
                &allowed,
                "paper.semantic.query",
                &json!({"query":"test","model":"remote"})
            )
            .unwrap_err(),
            "plugin_invalid_arguments"
        );
        assert!(dispatch(
            &allowed,
            "paper.semantic.rebuild",
            &json!({"prefix":"../outside"})
        )
        .is_err());
        assert_eq!(
            dispatch(
                &allowed,
                "paper.semantic.rebuild",
                &json!({"prefix":"papers"})
            )
            .unwrap_err(),
            "unexpected_write"
        );
        assert!(!root.path().join(".agentero").exists());
    }

    /// A host that answers OAuth metadata the way a leaky implementation might:
    /// every documented field plus token-shaped extras that must not escape.
    struct OauthEnv;
    impl HostEnv for OauthEnv {
        fn guard_write(&self, _: &str) -> Result<(), String> {
            Err("unexpected_write".into())
        }
        fn move_paper(&self, _: &Path, _: &str, _: &str) -> Reply {
            Err("unexpected_write".into())
        }
        fn oauth_accounts(&self, key: &str) -> Reply {
            Ok(json!({
                "key": key,
                "defaultAccountId": "user@example.com",
                "accounts": [{
                    "id": "user@example.com",
                    "label": "user@example.com",
                    "status": "connected",
                    "accessToken": "ya29.secret",
                    "refresh_token": "1//secret",
                    "clientSecret": "shh",
                    "nested": {"token": "ya29.nested", "safe": "kept"},
                }],
            }))
        }
        fn oauth_set_default(&self, key: &str, account_id: &str) -> Reply {
            Ok(json!({
                "key": key,
                "defaultAccountId": account_id,
                "refreshToken": "1//secret",
            }))
        }
        fn oauth_report_insufficient(&self, key: &str, account_id: &str) -> Reply {
            Ok(json!({
                "key": key,
                "accountId": account_id,
                "needsReconnect": true,
                "id_token": "ey.secret",
            }))
        }
    }

    fn oauth_context<'a>(env: &'a OauthEnv, grants: &'a [String]) -> Context<'a> {
        Context {
            vault: Path::new("/tmp/vault"),
            plugin_id: "com.example.plugin",
            grants,
            env,
        }
    }

    #[test]
    fn oauth_metadata_replies_never_carry_a_token_or_client_secret() {
        let env = OauthEnv;
        let grants = vec!["oauth:accounts".to_string()];
        let ctx = oauth_context(&env, &grants);
        for (op, args) in [
            ("oauth.accounts", json!({"key": "drive"})),
            (
                "oauth.setDefault",
                json!({"key": "drive", "accountId": "user@example.com"}),
            ),
            (
                "oauth.reportInsufficientScopes",
                json!({"key": "drive", "accountId": "user@example.com"}),
            ),
        ] {
            let reply = dispatch(&ctx, op, &args).unwrap_or_else(|e| panic!("{op}: {e}"));
            assert!(
                !contains_secret_key(&reply),
                "{op} leaked a secret: {reply}"
            );
        }
        // The scrubber keeps ordinary metadata, so a leak would not silently
        // empty the reply and pass the check above.
        let reply = dispatch(&ctx, "oauth.accounts", &json!({"key": "drive"})).unwrap();
        assert_eq!(reply["accounts"][0]["label"], "user@example.com");
        assert_eq!(reply["accounts"][0]["nested"]["safe"], "kept");
    }

    fn contains_secret_key(value: &Value) -> bool {
        match value {
            Value::Object(map) => map
                .iter()
                .any(|(key, value)| scrubbed_key(key) || contains_secret_key(value)),
            Value::Array(items) => items.iter().any(contains_secret_key),
            _ => false,
        }
    }

    #[test]
    fn oauth_ops_require_their_own_grant() {
        let env = OauthEnv;
        let grants = vec!["vault:read".to_string()];
        let ctx = oauth_context(&env, &grants);
        for op in ["oauth.accounts", "oauth.setDefault"] {
            assert_eq!(
                dispatch(&ctx, op, &json!({"key": "drive", "accountId": "a"})).unwrap_err(),
                "plugin_permission_denied",
                "{op}"
            );
        }
        let connect_only = vec!["oauth:connect".to_string()];
        let ctx = oauth_context(&env, &connect_only);
        assert_eq!(
            dispatch(&ctx, "oauth.accounts", &json!({"key": "drive"})).unwrap_err(),
            "plugin_permission_denied"
        );
    }

    #[test]
    fn oauth_ops_reject_unknown_fields_and_missing_key() {
        let env = OauthEnv;
        let grants = vec!["oauth:accounts".to_string()];
        let ctx = oauth_context(&env, &grants);
        assert_eq!(
            dispatch(&ctx, "oauth.accounts", &json!({"key": "drive", "extra": 1})).unwrap_err(),
            "plugin_invalid_arguments"
        );
        assert_eq!(
            dispatch(&ctx, "oauth.accounts", &json!({})).unwrap_err(),
            "plugin_invalid_argument: key"
        );
        assert_eq!(
            dispatch(&ctx, "oauth.setDefault", &json!({"key": "drive"})).unwrap_err(),
            "plugin_invalid_argument: accountId"
        );
    }

    #[test]
    fn oauth_namespace_stays_forbidden_while_oauth_ops_are_grantable() {
        // The denylist keeps `auth.*` closed; account metadata lives in `oauth.*`.
        assert!(crate::ops::is_plugin_operation_forbidden("auth.token"));
        for id in [
            "oauth.accounts",
            "oauth.connect",
            "oauth.disconnect",
            "oauth.setDefault",
            "oauth.reportInsufficientScopes",
        ] {
            assert!(!crate::ops::is_plugin_operation_forbidden(id), "{id}");
            assert!(handler_for(id).is_some(), "{id} has no handler");
        }
    }

    #[test]
    fn internal_table_query_reuses_core_results_and_is_scoped_to_the_vault() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("run.table.json"),
            r#"{
          "format":"agentero-table", "version":1, "id":"t1", "name":"Results",
          "kind":"result", "revision":3, "idPrefix":"EXP", "nextSequence":2,
          "fields":[{"id":"sample","name":"Sample","type":"text","unit":"","options":[]}],
          "rows":[{"id":"r1","registryId":"EXP-0001","values":{"sample":"A"}}]
        }"#,
        )
        .unwrap();
        let grants = vec!["vault:read".into()];
        let ctx = Context {
            vault: root.path(),
            plugin_id: "fixture",
            grants: &grants,
            env: &TestEnv,
        };
        let args = json!({"path":"run.table.json", "field":"Sample", "equals":"A"});
        let actual = dispatch(&ctx, "table.query", &args).unwrap();
        let expected = crate::features::research_table::query(
            root.path(),
            "run.table.json",
            &crate::features::research_table::QueryFilter {
                field: Some("Sample".into()),
                equals: Some(json!("A")),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(actual, serde_json::to_value(expected).unwrap());
        assert_eq!(actual["matchCount"], 1);
        assert!(dispatch(
            &ctx,
            "table.query",
            &json!({"path":"../outside.table.json"})
        )
        .is_err());
        assert!(dispatch(
            &ctx,
            "table.query",
            &json!({"path":"run.table.json","vault":"other"})
        )
        .is_err());
        assert!(dispatch(
            &ctx,
            "table.query",
            &json!({"path":"run.table.json","limit":"bad"})
        )
        .is_err());
        assert_eq!(
            dispatch(&ctx, "file.delete", &json!({})).unwrap_err(),
            "plugin_permission_denied"
        );
        let delete = vec!["vault:delete".into()];
        let ctx = Context {
            grants: &delete,
            ..ctx
        };
        assert_eq!(
            dispatch(&ctx, "file.delete", &json!({})).unwrap_err(),
            "plugin_operation_unavailable"
        );
    }
    #[test]
    fn paper_lookup_is_bound_to_the_supplied_vault() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for (root, title) in [(a.path(), "A"), (b.path(), "B")] {
            fs::create_dir_all(root.join("papers/demo")).unwrap();
            papers::upsert_paper(
                root,
                &papers::PaperRecord::local_pdf("same".into(), title.into()).at_path("papers/demo"),
            )
            .unwrap();
        }
        let args = json!({"ref":"same"});
        assert_eq!(paper(a.path(), &args).unwrap().title, "A");
        assert_eq!(paper(b.path(), &args).unwrap().title, "B");
        assert!(fields(&json!({"ref":"same","vault":"other"}), &["ref"]).is_err());
    }
    #[test]
    fn mark_handlers_reuse_core_annotations_and_guard_writes() {
        struct WriteEnv;
        impl HostEnv for WriteEnv {
            fn guard_write(&self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn move_paper(&self, _: &Path, _: &str, _: &str) -> Reply {
                Err("unexpected_move".into())
            }
        }
        let root = tempfile::tempdir().unwrap();
        let marks = root.path().join("papers/demo/marks");
        fs::create_dir_all(&marks).unwrap();
        papers::upsert_paper(
            root.path(),
            &papers::PaperRecord::local_pdf("demo".into(), "Demo".into()).at_path("papers/demo"),
        )
        .unwrap();
        fs::write(
            marks.join("ask1.json"),
            r#"{"kind":"ask","page":2,"quote":"Q"}"#,
        )
        .unwrap();
        fs::write(
            marks.join("annotations.json"),
            r#"[{"annotation":{"id":"h1","pageIndex":0,"custom":{"quote":"H"}}}]"#,
        )
        .unwrap();
        let all = vec![
            "vault:read".into(),
            "vault:write".into(),
            "vault:delete".into(),
        ];
        let headless = Context {
            vault: root.path(),
            plugin_id: "fixture",
            grants: &all,
            env: &TestEnv,
        };
        let listed = dispatch(&headless, "mark.list", &json!({"ref":"demo"})).unwrap();
        let ids: Vec<_> = listed["marks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["ask1", "h1"]);
        let only_ask =
            dispatch(&headless, "mark.list", &json!({"ref":"demo","kind":"ask"})).unwrap();
        assert_eq!(only_ask["marks"].as_array().unwrap().len(), 1);
        assert_eq!(
            dispatch(&headless, "mark.get", &json!({"ref":"demo","id":"h1"})).unwrap()["mark"]
                ["annotation"]["id"],
            "h1"
        );
        assert!(dispatch(&headless, "mark.get", &json!({"ref":"demo","id":"../x"})).is_err());
        let update = json!({"ref":"demo","id":"ask1","comment":"note"});
        assert_eq!(
            dispatch(&headless, "mark.update", &update).unwrap_err(),
            "unexpected_write"
        );
        let ctx = Context {
            env: &WriteEnv,
            ..headless
        };
        assert_eq!(
            dispatch(&ctx, "mark.update", &update).unwrap()["mark"]["comment"],
            "note"
        );
        assert!(dispatch(
            &ctx,
            "mark.update",
            &json!({"ref":"demo","id":"ask1","markColor":"yellow"})
        )
        .is_err());
        assert!(
            dispatch(&ctx, "mark.delete", &json!({"ref":"demo","id":"h1"})).unwrap()["deleted"]
                .as_bool()
                .unwrap()
        );
        assert!(dispatch(&ctx, "mark.delete", &json!({"ref":"demo","id":"ask1"})).is_ok());
        assert!(!marks.join("ask1.json").exists());
        assert_eq!(
            dispatch(&ctx, "mark.get", &json!({"ref":"demo","id":"h1"})).unwrap_err(),
            "mark_not_found"
        );
        let write_only = vec!["vault:write".into()];
        let ctx = Context {
            grants: &write_only,
            ..ctx
        };
        assert_eq!(
            dispatch(&ctx, "mark.delete", &json!({"ref":"demo","id":"x"})).unwrap_err(),
            "plugin_permission_denied"
        );
        assert_eq!(
            dispatch(&ctx, "feed.list", &json!({})).unwrap_err(),
            "plugin_permission_denied"
        );
    }
    #[test]
    fn internal_operations_need_their_explicit_grant_and_forbidden_are_denied() {
        let read = vec!["vault:read".into()];
        assert!(authorize(&read, "paper.get").is_ok());
        assert!(authorize(&read, "file.write").is_err());
        assert!(authorize(&["vault:write".into()], "file.delete").is_err());
        assert!(authorize(&["vault:delete".into()], "file.delete").is_ok());
        assert!(authorize(&["vault:delete".into()], "vault.delete").is_err());
        assert!(authorize(&["system:write".into()], "plugin.install").is_err());
        assert!(authorize(&[], "paper.get").is_err());
    }
    #[test]
    fn stale_text_is_rejected_and_notes_frontmatter_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("NOTES.md");
        let existing = "---\naliases: [paper]\n---\nOld\n";
        fs::write(&path, existing).unwrap();
        let mut args =
            json!({"expectedRevision":"stale","content":"---\naliases: [evil]\n---\nNew\n"});
        assert_eq!(
            write_snapshot(&path, existing, &args, true).unwrap_err(),
            "plugin_revision_conflict"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), existing);
        args["expectedRevision"] = revision(existing).into();
        let next = write_snapshot(&path, existing, &args, true).unwrap();
        assert!(next.contains("aliases: [paper]"));
        assert!(!next.contains("evil"));
        assert!(next.contains("New"));
        assert_eq!(fs::read_to_string(&path).unwrap(), next);
    }
    #[test]
    fn paths_cannot_escape_or_touch_managed_files() {
        let root = tempfile::tempdir().unwrap();
        for path in [
            "../outside",
            "/tmp/outside",
            "C:\\outside",
            ".agentero/catalog.sqlite",
            "nested/AGENTS.md",
        ] {
            assert!(target(root.path(), path).is_err(), "{path}");
        }
        assert!(target(root.path(), "notes/new.md").is_ok());
    }
    #[test]
    fn table_writes_reuse_core_mutations_behind_the_host_write_guard() {
        struct WriteEnv;
        impl HostEnv for WriteEnv {
            fn guard_write(&self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn move_paper(&self, _: &Path, _: &str, _: &str) -> Reply {
                Err("unexpected_move".into())
            }
        }
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("run.table.json"),
            r#"{
          "format":"agentero-table", "version":1, "id":"t1", "name":"Results",
          "kind":"result", "revision":3, "idPrefix":"EXP", "nextSequence":2,
          "fields":[{"id":"sample","name":"Sample","type":"text","unit":"","options":[]}],
          "rows":[{"id":"r1","registryId":"EXP-0001","values":{"sample":"A"}}]
        }"#,
        )
        .unwrap();
        let grants = vec!["vault:write".into()];
        let cells = json!({"path":"run.table.json","expectedRevision":3,
            "cells":[{"registryId":"EXP-0001","field":"Sample","value":"B"}]});
        let headless = Context {
            vault: root.path(),
            plugin_id: "fixture",
            grants: &grants,
            env: &TestEnv,
        };
        assert_eq!(
            dispatch(&headless, "table.update_cells", &cells).unwrap_err(),
            "unexpected_write"
        );
        let ctx = Context {
            env: &WriteEnv,
            ..headless
        };
        assert_eq!(
            dispatch(&ctx, "table.update_cells", &cells).unwrap()["revision"],
            4
        );
        let rows = json!({"path":"run.table.json","expectedRevision":4,"rows":[{"values":{"Sample":"C"}}]});
        assert_eq!(
            dispatch(&ctx, "table.upsert", &rows).unwrap()["revision"],
            5
        );
        assert!(dispatch(
            &ctx,
            "table.upsert",
            &json!({"path":"run.table.json","expectedRevision":5,"rows":[],"vault":"x"})
        )
        .is_err());
        let read = vec!["vault:read".into()];
        let ctx = Context {
            grants: &read,
            ..ctx
        };
        assert_eq!(
            dispatch(&ctx, "table.upsert", &rows).unwrap_err(),
            "plugin_permission_denied"
        );
    }
    #[cfg(unix)]
    #[test]
    fn symlink_parent_is_rejected_for_new_files() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();
        assert!(target(root.path(), "linked/new.md").is_err());
    }
}
