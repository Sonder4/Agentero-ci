//! Shared headless plugin execution for the CLI and the MCP server.
//!
//! Both entry points consult the same installed snapshot and Vault grants.
//! Filesystem writes that need desktop editor coordination fail closed here.

use agentero_core::plugins::broker::{self, Context, HostEnv, Reply};
use agentero_plugin_host::{manifest, Invocation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub enabled: bool,
    pub grants: Vec<String>,
    pub settings: BTreeMap<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub id: String,
    pub manifest: manifest::Manifest,
    pub source: String,
    #[serde(default)]
    pub modules: BTreeMap<String, String>,
    #[serde(default)]
    pub scopes: BTreeMap<String, Scope>,
}

/// Read immutable snapshots from the same registry as the desktop host.
pub fn packages() -> Result<Vec<Package>, String> {
    let doc = agentero_core::plugins::load_plugins(&agentero_core::paths::plugins_path())
        .map_err(|e| e.to_string())?;
    doc.as_value()["plugins"]
        .as_array()
        .ok_or("plugin_invalid_registry")?
        .iter()
        .filter(|entry| entry.get("manifest").is_some())
        .map(|entry| {
            serde_json::from_value(entry.clone())
                .map_err(|e| format!("plugin_invalid_package: {e}"))
        })
        .collect()
}

/// The agent exposure requires a separate, explicit grant in addition to the
/// capabilities required by the declared command.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    Cli,
    AgentTool,
}

#[derive(Default)]
struct HeadlessEnv<'a> {
    manifest: Option<&'a manifest::Manifest>,
}

impl HostEnv for HeadlessEnv<'_> {
    fn guard_write(&self, _: &str) -> Result<(), String> {
        Err("plugin_cli_write_requires_editor_guard".into())
    }
    fn move_paper(&self, _: &Path, _: &str, _: &str) -> Reply {
        Err("plugin_cli_write_requires_editor_guard".into())
    }
    /// Same metadata the desktop host returns: the built-in Drive accounts.
    fn oauth_accounts(&self, key: &str) -> Reply {
        oauth_secret(self.manifest.ok_or("plugin_unknown_secret")?, key)?;
        let accounts = drive_accounts()?;
        let default_id = accounts.first().map(|account| account.id.clone());
        Ok(json!({
            "key": key,
            "accounts": accounts.iter().map(|account| json!({
                "id": account.id,
                "label": account.label,
                "status": account.status,
                "scopeStale": account.scope_stale,
                "isDefault": default_id.as_deref() == Some(account.id.as_str()),
            })).collect::<Vec<_>>(),
            "defaultAccountId": default_id,
        }))
    }
}

fn drive_accounts() -> Result<Vec<agentero_core::features::google_drive::DriveAccount>, String> {
    agentero_core::features::google_drive::accounts().map_err(|e| e.to_string())
}

/// A declared `source: "oauth"` secret served by the host's built-in client.
fn oauth_secret<'m>(
    manifest: &'m manifest::Manifest,
    key: &str,
) -> Result<&'m manifest::NetworkSecret, String> {
    let secret = manifest
        .network
        .as_ref()
        .and_then(|network| network.secrets.iter().find(|secret| secret.key == key))
        .filter(|secret| secret.source == "oauth")
        .ok_or("plugin_unknown_secret")?;
    let declaration = secret.oauth.as_ref().ok_or("plugin_unknown_secret")?;
    // A plugin-declared client would need its own consent record.
    if declaration
        .client_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
    {
        return Err("plugin_unknown_secret".into());
    }
    Ok(secret)
}

/// Resolve `{secret, account}` to the header the host attaches. The token stays
/// in this process and never reaches the plugin.
async fn headless_credential(
    manifest: &manifest::Manifest,
    object: &serde_json::Map<String, Value>,
) -> Result<Option<(manifest::SecretInject, String)>, String> {
    let Some(key) = object.get("secret") else {
        if object.contains_key("account") {
            return Err("plugin_invalid_arguments".into());
        }
        return Ok(None);
    };
    let key = key.as_str().ok_or("plugin_invalid_secret")?;
    let secret = oauth_secret(manifest, key)?;
    let inject = secret.inject.clone().ok_or("plugin_unknown_secret")?;
    let account = match object.get("account") {
        None => None,
        Some(value) => Some(value.as_str().ok_or("plugin_invalid_arguments")?),
    };
    let accounts = drive_accounts()?;
    let account = match account {
        Some(id) => accounts
            .iter()
            .find(|candidate| candidate.id == id)
            .ok_or("plugin_unknown_account")?,
        None => accounts.first().ok_or("plugin_no_account")?,
    };
    let token = agentero_core::features::google_drive::DriveClient::for_account(&account.id)
        .map_err(|e| e.to_string())?
        .token()
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some((inject, token)))
}

/// Accept only `allowed` keys, with `url` required.
fn net_object<'v>(
    args: &'v Value,
    allowed: &[&str],
) -> Result<&'v serde_json::Map<String, Value>, String> {
    let object = args.as_object().ok_or("plugin_invalid_arguments")?;
    if !object.contains_key("url") || object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err("plugin_invalid_arguments".into());
    }
    Ok(object)
}

/// Check the entire supported schema before using it, including optional
/// properties and array items that are absent from this particular value.
pub fn check_schema(schema: &Value) -> Result<(), String> {
    let spec = schema.as_object().ok_or("plugin_invalid_schema")?;
    for key in spec.keys() {
        if !matches!(
            key.as_str(),
            "type"
                | "enum"
                | "minimum"
                | "maximum"
                | "format"
                | "items"
                | "properties"
                | "additionalProperties"
                | "required"
                | "default"
                | "title"
                | "description"
                | "x-flag"
                | "x-positional"
        ) {
            return Err("plugin_invalid_schema".into());
        }
    }
    if spec.get("type").is_some_and(|v| {
        !matches!(
            v.as_str(),
            Some("object" | "array" | "string" | "integer" | "number" | "boolean" | "null")
        )
    }) || spec
        .get("enum")
        .is_some_and(|v| v.as_array().is_none_or(Vec::is_empty))
        || ["minimum", "maximum"]
            .iter()
            .any(|key| spec.get(*key).is_some_and(|v| !v.is_number()))
        || spec
            .get("format")
            .is_some_and(|v| v.as_str() != Some("date"))
        || spec
            .get("additionalProperties")
            .is_some_and(|v| !v.is_boolean())
        || spec.get("required").is_some_and(|v| {
            v.as_array()
                .is_none_or(|a| a.iter().any(|v| !v.is_string()))
        })
        || ["title", "description", "x-flag"]
            .iter()
            .any(|key| spec.get(*key).is_some_and(|v| !v.is_string()))
        || spec
            .get("x-positional")
            .is_some_and(|v| v.as_u64().is_none())
    {
        return Err("plugin_invalid_schema".into());
    }
    if let (Some(min), Some(max)) = (
        spec.get("minimum").and_then(Value::as_f64),
        spec.get("maximum").and_then(Value::as_f64),
    ) {
        if min > max {
            return Err("plugin_invalid_schema".into());
        }
    }
    if let Some(properties) = spec.get("properties") {
        for property in properties
            .as_object()
            .ok_or("plugin_invalid_schema")?
            .values()
        {
            check_schema(property)?;
        }
    }
    if let Some(items) = spec.get("items") {
        check_schema(items)?;
    }
    Ok(())
}

/// Reject unsupported command schemas before a package can be installed.
pub fn check_command_schemas(manifest: &manifest::Manifest) -> Result<(), String> {
    if let Some(cli) = &manifest.cli {
        for command in &cli.commands {
            check_schema(&command.args)?;
            check_schema(&command.output)?;
            check_cli_arguments(&command.args)?;
        }
    }
    Ok(())
}

/// Validate argument names and collisions before persisting a plugin snapshot.
/// These restrictions match the dynamic clap namespace, including its global
/// options, regardless of whether installation comes from CLI or desktop.
fn check_cli_arguments(schema: &Value) -> Result<(), String> {
    let Some(properties) = schema.get("properties") else {
        return Ok(());
    };
    let properties = properties.as_object().ok_or("plugin_invalid_schema")?;
    if properties.len() > 64 {
        return Err("plugin_invalid_schema".into());
    }
    let valid_name = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    };
    let mut flags = HashSet::new();
    let mut positions = HashSet::new();
    for (name, property) in properties {
        if !valid_name(name)
            || !matches!(
                property.get("type").and_then(Value::as_str),
                Some("string" | "integer" | "number" | "boolean" | "array" | "object" | "null")
            )
        {
            return Err("plugin_invalid_schema".into());
        }
        if let Some(position) = property.get("x-positional").and_then(Value::as_u64) {
            if property.get("x-flag").is_some() || !positions.insert(position) {
                return Err("plugin_invalid_schema".into());
            }
            continue;
        }
        let flag = property
            .get("x-flag")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("--{name}"));
        let flag = flag.strip_prefix("--").ok_or("plugin_invalid_schema")?;
        if !valid_name(flag)
            || !flags.insert(flag.to_owned())
            || [
                "help",
                "version",
                "vault",
                "json",
                "output",
                "pretty",
                "quiet",
                "yes",
                "translator-url",
                "color",
            ]
            .contains(&flag)
        {
            return Err("plugin_invalid_schema".into());
        }
    }
    Ok(())
}

/// Validate the supported JSON Schema subset and optionally insert defaults.
/// Unknown or malformed keywords fail closed, even for absent properties.
pub fn apply_schema(value: &mut Value, schema: &Value, defaults: bool) -> Result<(), String> {
    check_schema(schema)?;
    apply_validated_schema(value, schema, defaults)
}

fn apply_validated_schema(value: &mut Value, schema: &Value, defaults: bool) -> Result<(), String> {
    let spec = schema.as_object().ok_or("plugin_invalid_schema")?;
    let valid = match spec.get("type").and_then(Value::as_str) {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("number") => value.is_number(),
        Some("boolean") => value.is_boolean(),
        Some("null") => value.is_null(),
        None if !spec.contains_key("type") => true,
        _ => return Err("plugin_invalid_schema".into()),
    };
    if !valid
        || spec
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|choices| !choices.contains(value))
    {
        return Err("plugin_invalid_arguments".into());
    }
    if let Some(number) = value.as_f64() {
        if spec
            .get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|min| number < min)
            || spec
                .get("maximum")
                .and_then(Value::as_f64)
                .is_some_and(|max| number > max)
        {
            return Err("plugin_invalid_arguments".into());
        }
    }
    if let Some(format) = spec.get("format") {
        match (format.as_str(), value.as_str()) {
            (Some("date"), Some(text))
                if chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_err() =>
            {
                return Err("plugin_invalid_arguments".into())
            }
            (Some("date"), _) => {}
            _ => return Err("plugin_invalid_schema".into()),
        }
    }
    if let Some(array) = value.as_array_mut() {
        if let Some(item_schema) = spec.get("items") {
            for item in array {
                apply_validated_schema(item, item_schema, defaults)?;
            }
        }
    }
    if let Some(object) = value.as_object_mut() {
        let properties = spec.get("properties").and_then(Value::as_object);
        for (key, property) in properties.into_iter().flatten() {
            if defaults && !object.contains_key(key) {
                if let Some(default) = property.get("default") {
                    object.insert(key.clone(), default.clone());
                }
            }
            if let Some(value) = object.get_mut(key) {
                apply_validated_schema(value, property, defaults)?;
            }
        }
        if spec.get("additionalProperties") == Some(&Value::Bool(false))
            && object
                .keys()
                .any(|key| properties.is_none_or(|p| !p.contains_key(key)))
        {
            return Err("plugin_invalid_arguments".into());
        }
        if spec
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|required| {
                required
                    .iter()
                    .any(|key| key.as_str().is_none_or(|key| !object.contains_key(key)))
            })
        {
            return Err("plugin_invalid_arguments".into());
        }
    }
    Ok(())
}

/// Run a headless plugin command. Revocation or package updates cancel the
/// worker, including an in-flight network operation.
pub async fn invoke(
    vault: &Path,
    id: &str,
    command: &str,
    mut args: Value,
    exposure: Exposure,
    cancel: CancellationToken,
) -> Result<Value, String> {
    let vault: PathBuf = vault.canonicalize().map_err(|e| e.to_string())?;
    let key = vault.to_string_lossy().into_owned();
    let package = packages()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("plugin_not_installed")?;
    manifest::validate(&package.manifest)?;
    manifest::check_engine(&package.manifest, env!("CARGO_PKG_VERSION"))?;
    if package.manifest.id != package.id
        || package.source.len() > 128 * 1024
        || package.modules.len() > 128
        || package.modules.values().map(String::len).sum::<usize>() + package.source.len()
            > 192 * 1024
    {
        return Err("plugin_invalid_package".into());
    }
    let declaration = package
        .manifest
        .cli
        .as_ref()
        .and_then(|cli| cli.commands.iter().find(|c| c.id == command && c.headless));
    let legacy = exposure == Exposure::Cli
        && package.manifest.api_version <= 1
        && package.manifest.commands.iter().any(|c| c.id == command);
    if declaration.is_none() && !legacy {
        return Err("plugin_unknown_entry".into());
    }
    let scope = package
        .scopes
        .get(&agentero_core::plugins::scope_key(&vault))
        .filter(|s| s.enabled)
        .ok_or("plugin_not_enabled")?;
    if exposure == Exposure::AgentTool
        && (!package
            .manifest
            .permissions
            .iter()
            .any(|p| p == "agent:tools")
            || !scope.grants.iter().any(|p| p == "agent:tools"))
    {
        return Err("plugin_permission_denied".into());
    }
    if let Some(decl) = declaration {
        if decl.permissions.iter().any(|p| !scope.grants.contains(p)) {
            return Err("plugin_permission_denied".into());
        }
        apply_schema(&mut args, &decl.args, true)?;
    }
    let output_schema = declaration.map(|d| d.output.clone());
    let manifest = package.manifest.clone();
    let grants: Vec<_> = scope
        .grants
        .iter()
        .filter(|p| declaration.is_none_or(|d| d.permissions.contains(p)))
        .cloned()
        .collect();
    let settings = scope.settings.clone();
    let fingerprint = serde_json::to_vec(&package).map_err(|e| e.to_string())?;
    let input = Invocation {
        source: package.source,
        modules: package.modules,
        entrypoint: manifest
            .main
            .clone()
            .or_else(|| (manifest.api_version == 2).then(|| "main.js".into())),
        command: command.to_owned(),
        context: if declaration.is_some() {
            json!({"kind":"cli", "args":args, "ctx":{"vaultId":key,"settings":settings},
                "timeoutMs":manifest.runtime.as_ref().and_then(|r| r.timeout_ms).unwrap_or(30000)})
        } else {
            json!({"kind":"command", "apiVersion":manifest.api_version, "vaultId":key,
                "paperRef":"", "locale":"en", "payload":args, "settings":settings})
        },
    };
    let executable = agentero_plugin_host::resolve_plugin_worker()?;
    // Set while a `net.download` is in flight, so a worker timeout that cuts
    // the transfer short reports the download limit, not a bare `plugin_timeout`.
    let downloading = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker = agentero_plugin_host::run(&executable, input, cancel.clone(), |request| {
        let downloading = downloading.clone();
        let vault = vault.clone();
        let grants = grants.clone();
        let manifest = manifest.clone();
        async move {
            if request.op == "net.fetch" {
                let object = net_object(&request.args, &["url", "secret", "account"])?;
                let url = object
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|s| s.len() <= 8192)
                    .ok_or("plugin_invalid_url")?;
                let hosts = manifest
                    .network
                    .as_ref()
                    .map(|n| n.hosts.as_slice())
                    .unwrap_or(&[]);
                let resolved = headless_credential(&manifest, object).await?;
                let credential = resolved.as_ref().map(|(inject, value)| {
                    agentero_core::plugins::net::Credential {
                        header: &inject.header,
                        value,
                        hosts: &inject.hosts,
                    }
                });
                let response = agentero_core::plugins::net::fetch(
                    &manifest.id,
                    url,
                    hosts,
                    &grants,
                    credential,
                )
                .await?;
                return serde_json::to_value(response).map_err(|e| e.to_string());
            }
            if request.op == "net.download" {
                let object = net_object(&request.args, &["url", "path", "secret", "account"])?;
                if !object.contains_key("path") {
                    return Err("plugin_invalid_argument: path".into());
                }
                let url = object
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|s| s.len() <= 8192)
                    .ok_or("plugin_invalid_argument: url")?;
                let raw = object
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("plugin_invalid_argument: path")?;
                let rel = agentero_core::fs::sanitize_vault_rel(raw)?;
                let dest = broker::target(&vault, &rel)?;
                // Headless has no editor state, so it refuses every plugin write;
                // a download writes into the Vault and must be refused the same way.
                HeadlessEnv::default().guard_write(&rel)?;
                let hosts = manifest
                    .network
                    .as_ref()
                    .map(|n| n.hosts.as_slice())
                    .unwrap_or(&[]);
                let resolved = headless_credential(&manifest, object).await?;
                let credential = resolved.as_ref().map(|(inject, value)| {
                    agentero_core::plugins::net::Credential {
                        header: &inject.header,
                        value,
                        hosts: &inject.hosts,
                    }
                });
                downloading.store(true, std::sync::atomic::Ordering::Relaxed);
                let response = agentero_core::plugins::net::download(
                    agentero_core::plugins::net::DownloadRequest {
                        plugin_id: &manifest.id,
                        url,
                        declared_hosts: hosts,
                        grants: &grants,
                        rel: &rel,
                        dest: &dest,
                        max_bytes: agentero_core::plugins::net::MAX_DOWNLOAD_BYTES,
                    },
                    credential,
                )
                .await;
                downloading.store(false, std::sync::atomic::Ordering::Relaxed);
                return serde_json::to_value(response?).map_err(|e| e.to_string());
            }
            broker::dispatch(
                &Context {
                    vault: &vault,
                    plugin_id: &manifest.id,
                    grants: &grants,
                    env: &HeadlessEnv {
                        manifest: Some(&manifest),
                    },
                },
                &request.op,
                &request.args,
            )
        }
    });
    let watch = async {
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let unchanged = packages()
                .ok()
                .and_then(|p| p.into_iter().find(|p| p.id == id))
                .and_then(|p| serde_json::to_vec(&p).ok())
                .is_some_and(|now| now == fingerprint);
            if !unchanged {
                return Err::<agentero_plugin_host::RunOutput, String>("plugin_cancelled".into());
            }
        }
    };
    let result = tokio::select! { result = worker => result, result = watch => result }
        .map_err(|error| timeout_during_download(error, &downloading))?;
    let mut output = result.value;
    if let Some(schema) = output_schema {
        apply_schema(&mut output, &schema, false).map_err(|_| "plugin_invalid_result")?;
    }
    Ok(output)
}

/// Map a worker timeout that interrupted a `net.download` to the download's own
/// error. The broker future is dropped with the worker, which drops the sibling
/// temporary file, so no partial file is left in the Vault either way.
fn timeout_during_download(error: String, downloading: &std::sync::atomic::AtomicBool) -> String {
    let timed_out = error.split(':').next() == Some("plugin_timeout");
    if timed_out && downloading.load(std::sync::atomic::Ordering::Relaxed) {
        agentero_core::plugins::net::download_timeout_error()
    } else {
        error
    }
}

#[cfg(test)]
mod net_args_tests {
    use super::net_object;
    use serde_json::json;

    #[test]
    fn a_worker_timeout_during_a_download_names_the_download_limit() {
        use std::sync::atomic::AtomicBool;
        let error = super::timeout_during_download("plugin_timeout".into(), &AtomicBool::new(true));
        assert!(error.starts_with("plugin_download_timeout:"), "{error}");
        assert!(error.contains("30 s"), "{error}");
        // Other failures, and timeouts outside a download, are unchanged.
        assert_eq!(
            super::timeout_during_download("plugin_timeout".into(), &AtomicBool::new(false)),
            "plugin_timeout"
        );
        assert_eq!(
            super::timeout_during_download("plugin_exception: x".into(), &AtomicBool::new(true)),
            "plugin_exception: x"
        );
    }

    #[test]
    fn download_deadline_matches_the_longest_invocation_budget() {
        // The broker call runs inside the worker's invocation timeout, so a
        // longer `net.download` deadline could never fire (code review batch 5 #9).
        assert_eq!(
            agentero_core::plugins::net::DOWNLOAD_TIMEOUT,
            agentero_plugin_host::CLI_TIME_LIMIT
        );
        assert!(agentero_core::plugins::net::DOWNLOAD_TIMEOUT >= agentero_plugin_host::TIME_LIMIT);
    }

    #[test]
    fn net_arguments_accept_only_declared_keys() {
        let fetch = ["url", "secret", "account"];
        assert!(net_object(&json!({"url":"u"}), &fetch).is_ok());
        assert!(net_object(&json!({"url":"u","secret":"drive","account":"a"}), &fetch).is_ok());
        // `url` is required and unknown keys are refused.
        assert!(net_object(&json!({"secret":"drive"}), &fetch).is_err());
        assert!(net_object(&json!({"url":"u","token":"x"}), &fetch).is_err());
        assert!(net_object(&json!({"url":"u","path":"p"}), &fetch).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_schema, check_cli_arguments};
    use serde_json::json;

    #[test]
    fn cli_argument_collisions_are_rejected_before_installation() {
        let schema = |properties| json!({"type":"object","properties":properties});
        assert!(check_cli_arguments(&schema(json!({
            "count": {"type":"integer", "x-flag":"--count"},
            "name": {"type":"string", "x-positional":0}
        })))
        .is_ok());
        for properties in [
            json!({"a":{"type":"string","x-flag":"--vault"}}),
            json!({"a":{"type":"string","x-flag":"--same"},"b":{"type":"string","x-flag":"--same"}}),
            json!({"a":{"type":"string","x-positional":0},"b":{"type":"integer","x-positional":0}}),
            json!({"a":{"type":"string","x-flag":"--a","x-positional":0}}),
            json!({"a":{"type":"string","x-flag":"-x"}}),
            json!({"a":{}}),
        ] {
            assert_eq!(
                check_cli_arguments(&schema(properties)).unwrap_err(),
                "plugin_invalid_schema"
            );
        }
    }

    #[test]
    fn validates_absent_properties_and_item_schemas() {
        for schema in [
            json!({"type":"object","properties":{"absent":{"pattern":"x"}}}),
            json!({"type":"array","items":{"minimum":"one"}}),
            json!({"type":"object","additionalProperties":{"type":"string"}}),
            json!({"enum":"invalid"}),
        ] {
            let mut value = if schema["type"] == "array" {
                json!([])
            } else {
                json!({})
            };
            assert_eq!(
                apply_schema(&mut value, &schema, false).unwrap_err(),
                "plugin_invalid_schema"
            );
        }
    }

    #[test]
    fn applies_defaults_and_rejects_invalid_values() {
        let schema = json!({"type":"object", "additionalProperties":false, "properties":{
            "limit":{"type":"integer","default":20,"minimum":1,"maximum":100,"x-positional":0},
            "date":{"type":"string","format":"date"}}});
        let mut value = json!({"date":"2026-11-26"});
        apply_schema(&mut value, &schema, true).unwrap();
        assert_eq!(value["limit"], 20);
        for mut value in [
            json!({"limit":0}),
            json!({"date":"not-a-date"}),
            json!({"extra":true}),
        ] {
            assert_eq!(
                apply_schema(&mut value, &schema, true).unwrap_err(),
                "plugin_invalid_arguments"
            );
        }
    }
}
