use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub api_version: u32,
    pub id: String,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub name: BTreeMap<String, String>,
    #[serde(default)]
    pub menus: Vec<Menu>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engines: Option<Engines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeOptions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<Network>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contributes: Option<Contributions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<CliContribution>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engines {
    pub agentero: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeOptions {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub memory_mi_b: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub loopback: bool,
    /// Host-held credentials this plugin may use. `source: "oauth"` is an account
    /// the user connects through the host; the plugin never sees the token.
    #[serde(default)]
    pub secrets: Vec<NetworkSecret>,
}

/// One credential the host attaches to outbound requests on the plugin's behalf.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkSecret {
    /// Stable key the plugin uses when selecting an account.
    pub key: String,
    /// Human label shown on the authorization page.
    #[serde(default)]
    pub label: BTreeMap<String, String>,
    /// `oauth` is the only source today.
    pub source: String,
    #[serde(default)]
    pub hint: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject: Option<SecretInject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OauthProviderDeclaration>,
}

/// How the host adds a credential to an outbound request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SecretInject {
    /// Header name, e.g. `Authorization`.
    pub header: String,
    /// Value template; `{value}` is replaced with the access token.
    pub format: String,
    /// Hosts that receive the header. Must also appear in `network.hosts`.
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// An OAuth provider a plugin declares. The host runs the flow; only scopes and
/// endpoints are declared here.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OauthProviderDeclaration {
    pub authorize_url: String,
    pub token_url: String,
    /// Client id, when the plugin ships its own client. Omitted means the host's
    /// built-in client for this provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// Not read from a manifest today: shipping a secret inside a plugin would
    /// make it public. Accepted so an existing manifest still parses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    pub scopes: Vec<String>,
    #[serde(default)]
    pub pkce: bool,
    /// Extra authorization parameters, e.g. `access_type=offline`.
    #[serde(default)]
    pub extra_authorize_params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<OauthIdentity>,
    /// Optional fixed callback port (some providers require one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback_port: Option<u16>,
    /// Optional fixed callback path; defaults to `/callback`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback_path: Option<String>,
}

/// Endpoint that names the signed-in account (usually the email).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OauthIdentity {
    pub url: String,
    /// Dotted path to the label inside the JSON, e.g. `email`.
    pub label_path: String,
    /// Dotted path to a stable id; defaults to the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_path: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contributions {
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub menus: Vec<Menu>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub settings: serde_json::Value,
    #[serde(default)]
    pub plaza: Vec<serde_json::Value>,
    #[serde(default)]
    pub panels: Vec<serde_json::Value>,
    #[serde(default)]
    pub status_bar: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliContribution {
    pub namespace: String,
    pub commands: Vec<CliCommand>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliCommand {
    pub id: String,
    pub summary: BTreeMap<String, String>,
    pub args: serde_json::Value,
    pub output: serde_json::Value,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub headless: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub title: BTreeMap<String, String>,
}

fn default_version() -> String {
    "0.1.0".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Menu {
    pub command: String,
    pub menu: String,
    #[serde(default)]
    pub order: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    pub title: BTreeMap<String, String>,
    pub kind: String,
    pub default: serde_json::Value,
}

pub const PERMISSIONS: &[&str] = &[
    "vault:read",
    "catalog:write",
    "vault:notes:write",
    "vault:write",
];
const V2_PERMISSIONS: &[&str] = &[
    "vault:delete",
    "system:read",
    "system:write",
    "network:provider",
    "ui:control",
    "agent:tools",
    // OAuth account metadata and sign-in control. Neither grants token access.
    "oauth:accounts",
    "oauth:connect",
];
/// Built-in names and the clap help pseudo-command cannot be claimed by a plugin.
pub const RESERVED_CLI_NAMES: &[&str] = &[
    "vault",
    "sync",
    "describe",
    "paper",
    "plugin",
    "import",
    "discover",
    "feed",
    "export",
    "doctor",
    "settings",
    "layout",
    "mark",
    "mcp",
    "logs",
    "ui",
    "table",
    "translate",
    "open",
    "machine",
    "campaign",
    "run",
    "help",
];
pub const EVENTS: &[&str] = &[
    "vault:opened",
    "paper:opened",
    "paper:imported",
    "paper:assets-ready",
    "paper:renamed",
];

#[derive(Clone)]
pub struct DevelopmentPlugin {
    pub manifest: Manifest,
    pub source: String,
    /// Additional module sources captured at install time.
    pub modules: BTreeMap<String, String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b".-".contains(&c))
        && id.as_bytes()[0].is_ascii_lowercase()
}

fn read_asset(root: &Path, name: &str, limit: u64) -> Result<String, String> {
    let path = root.join(name).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(root) || !path.is_file() {
        return Err("plugin_asset_outside_directory".into());
    }
    let mut text = String::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > limit {
        return Err("plugin_asset_too_large".into());
    }
    Ok(text)
}

fn read_v2_asset(root: &Path, name: &str, limit: u64) -> Result<String, String> {
    use std::path::Component;
    // Snapshot only regular files inside the package, without following even
    // in-package symlinks. All components must be ordinary relative names.
    if name.is_empty() || name.contains(['\\', ':']) {
        return Err("plugin_asset_outside_directory".into());
    }
    let mut path = root.to_path_buf();
    for component in Path::new(name).components() {
        let Component::Normal(segment) = component else {
            return Err("plugin_asset_outside_directory".into());
        };
        path.push(segment);
        let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if metadata.file_type().is_symlink() {
            return Err("plugin_asset_outside_directory".into());
        }
    }
    read_asset(root, name, limit)
}

/// Snapshot modules without passing any filesystem access to the worker.
fn snapshot_modules(
    root: &Path,
    entrypoint: &str,
    source_size: usize,
) -> Result<BTreeMap<String, String>, String> {
    const MAX_ENTRIES: usize = 2048;
    const MAX_MODULES: usize = 128;
    const MAX_BYTES: usize = 192 * 1024;
    let mut pending = vec![root.to_path_buf()];
    let mut visited = 0;
    let mut total = source_size;
    let mut modules = BTreeMap::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            visited += 1;
            if visited > MAX_ENTRIES {
                return Err("plugin_asset_limit".into());
            }
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            // Never follow a symlink, including one inside the package.
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                pending.push(path);
                continue;
            }
            if !metadata.is_file()
                || !matches!(
                    path.extension().and_then(|v| v.to_str()),
                    Some("js" | "mjs")
                )
            {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "plugin_asset_outside_directory")?;
            let name = relative
                .components()
                .map(|part| part.as_os_str().to_str().ok_or("plugin_invalid_asset"))
                .collect::<Result<Vec<_>, _>>()?
                .join("/");
            if name == entrypoint {
                continue;
            }
            if modules.len() >= MAX_MODULES {
                return Err("plugin_asset_limit".into());
            }
            let text = read_v2_asset(root, &name, MAX_BYTES as u64)?;
            total = total
                .checked_add(text.len())
                .ok_or("plugin_asset_too_large")?;
            if total > MAX_BYTES {
                return Err("plugin_asset_too_large".into());
            }
            modules.insert(name, text);
        }
    }
    Ok(modules)
}

fn normalize_v2(manifest: &mut Manifest) -> Result<(), String> {
    if manifest.api_version != 2 {
        return Ok(());
    }
    if let Some(contributes) = &manifest.contributes {
        manifest.commands = contributes.commands.clone();
        manifest.menus = contributes.menus.clone();
        manifest.events = contributes.events.clone();
        if !contributes.settings.is_null() {
            let schema = contributes
                .settings
                .as_object()
                .ok_or("plugin_invalid_settings")?;
            if schema.get("type").and_then(serde_json::Value::as_str) != Some("object") {
                return Err("plugin_invalid_settings".into());
            }
            let properties = schema
                .get("properties")
                .and_then(serde_json::Value::as_object)
                .ok_or("plugin_invalid_settings")?;
            manifest.settings = properties
                .iter()
                .map(|(key, spec)| {
                    let kind = match spec.get("type").and_then(serde_json::Value::as_str) {
                        Some("string") => "string",
                        Some("boolean") => "boolean",
                        Some("number" | "integer") => "number",
                        _ => return Err("plugin_invalid_settings".to_string()),
                    };
                    let title = spec
                        .get("title")
                        .and_then(serde_json::Value::as_object)
                        .map(|o| {
                            o.iter()
                                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                                .collect()
                        })
                        .unwrap_or_else(|| {
                            BTreeMap::from([
                                ("en".into(), key.clone()),
                                ("zh-CN".into(), key.clone()),
                            ])
                        });
                    Ok(Setting {
                        key: key.clone(),
                        title,
                        kind: kind.into(),
                        default: spec
                            .get("default")
                            .cloned()
                            .ok_or("plugin_invalid_settings")?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
        }
    }
    Ok(())
}

/// Capture the source at explicit load time. Editing files never changes the
/// code behind an existing grant; the developer must load the directory again.
pub fn load(directory: &Path) -> Result<DevelopmentPlugin, String> {
    let root = directory.canonicalize().map_err(|e| e.to_string())?;
    let mut manifest: Manifest =
        serde_json::from_str(&read_asset(&root, "manifest.json", 64 * 1024)?)
            .map_err(|e| e.to_string())?;
    normalize_v2(&mut manifest)?;
    validate(&manifest)?;
    let source = if manifest.api_version == 2 {
        read_v2_asset(
            &root,
            manifest.main.as_deref().unwrap_or("main.js"),
            128 * 1024,
        )?
    } else {
        read_asset(&root, "main.js", 128 * 1024)?
    };
    let modules = if manifest.api_version == 2 {
        snapshot_modules(
            &root,
            manifest.main.as_deref().unwrap_or("main.js"),
            source.len(),
        )?
    } else {
        BTreeMap::new()
    };
    Ok(DevelopmentPlugin {
        manifest,
        source,
        modules,
    })
}

pub fn validate(manifest: &Manifest) -> Result<(), String> {
    if manifest.api_version > 2 || !valid_id(&manifest.id) || manifest.version.len() > 80 {
        return Err("plugin_invalid_manifest".into());
    }
    if manifest.permissions.iter().any(|permission| {
        !PERMISSIONS.contains(&permission.as_str())
            && !(manifest.api_version == 2 && V2_PERMISSIONS.contains(&permission.as_str()))
            && !(manifest.api_version == 2 && valid_network_permission(permission))
    }) {
        return Err("plugin_unsupported_permission".into());
    }
    if (manifest.commands.is_empty()
        && manifest
            .cli
            .as_ref()
            .is_none_or(|cli| cli.commands.is_empty()))
        || manifest.commands.len() > 16
    {
        return Err("plugin_invalid_commands".into());
    }
    let mut ids = HashSet::new();
    for command in &manifest.commands {
        if !valid_id(&command.id)
            || !ids.insert(&command.id)
            || !["en", "zh-CN"]
                .iter()
                .all(|locale| command.title.contains_key(*locale))
            || command.title.len() > 16
            || command
                .title
                .values()
                .any(|title| title.trim().is_empty() || title.len() > 240)
        {
            return Err("plugin_invalid_commands".into());
        }
    }
    if manifest.menus.len() > 32
        || manifest.events.len() > EVENTS.len()
        || manifest.settings.len() > 32
    {
        return Err("plugin_manifest_limit".into());
    }
    for menu in &manifest.menus {
        if !["fileTree.item", "library.row", "pdf.selection"].contains(&menu.menu.as_str())
            || !manifest.commands.iter().any(|c| c.id == menu.command)
        {
            return Err("plugin_invalid_menu".into());
        }
    }
    if manifest
        .events
        .iter()
        .any(|e| !EVENTS.contains(&e.as_str()))
    {
        return Err("plugin_invalid_event".into());
    }
    let mut keys = HashSet::new();
    for setting in &manifest.settings {
        if !valid_id(&setting.key)
            || !keys.insert(&setting.key)
            || !["en", "zh-CN"].iter().all(|locale| {
                setting
                    .title
                    .get(*locale)
                    .is_some_and(|v| !v.is_empty() && v.len() <= 240)
            })
            || !valid_setting(setting, &setting.default)
        {
            return Err("plugin_invalid_setting".into());
        }
    }
    if manifest.api_version < 2
        && (manifest.main.is_some()
            || manifest.engines.is_some()
            || manifest.runtime.is_some()
            || manifest.network.is_some()
            || manifest.contributes.is_some()
            || manifest.cli.is_some())
    {
        return Err("plugin_invalid_manifest".into());
    }
    if let Some(engines) = &manifest.engines {
        semver::VersionReq::parse(&engines.agentero).map_err(|_| "plugin_invalid_engine")?;
    }
    if let Some(runtime) = &manifest.runtime {
        if runtime
            .mode
            .as_deref()
            .is_some_and(|m| !["once", "oneshot", "one-shot"].contains(&m))
        {
            return Err("plugin_runtime_unsupported".into());
        }
        if runtime.timeout_ms.is_some_and(|n| n == 0 || n > 30000)
            || runtime.memory_mi_b.is_some_and(|n| n == 0 || n > 32)
        {
            return Err("plugin_runtime_limits".into());
        }
    }
    if let Some(network) = &manifest.network {
        if network.loopback
            || network.hosts.len() > 32
            || network.hosts.iter().any(|h| !valid_host(h, true))
        {
            return Err("plugin_invalid_network".into());
        }
    }
    if let Some(cli) = &manifest.cli {
        if RESERVED_CLI_NAMES
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&cli.namespace))
        {
            return Err("plugin_namespace_conflict".into());
        }
        if !valid_id(&cli.namespace) || cli.commands.is_empty() || cli.commands.len() > 32 {
            return Err("plugin_invalid_cli".into());
        }
        let mut commands = HashSet::new();
        for command in &cli.commands {
            if !valid_id(&command.id)
                || !commands.insert(&command.id)
                || !["en", "zh-CN"].iter().all(|locale| {
                    command
                        .summary
                        .get(*locale)
                        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 240)
                })
                || command.args.get("type").and_then(serde_json::Value::as_str) != Some("object")
                || !command.output.is_object()
                || command
                    .permissions
                    .iter()
                    .any(|p| !manifest.permissions.contains(p))
            {
                return Err("plugin_invalid_cli".into());
            }
        }
    }
    Ok(())
}

fn valid_host(raw: &str, allow_wildcard: bool) -> bool {
    let host = if allow_wildcard {
        raw.strip_prefix("*.").unwrap_or(raw)
    } else {
        raw
    };
    !host.is_empty()
        && host.len() <= 253
        && host == host.to_ascii_lowercase()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn valid_network_permission(permission: &str) -> bool {
    permission
        .strip_prefix("net:")
        .is_some_and(|host| valid_host(host, false))
}

/// Refuse installation on an incompatible Agentero version.
pub fn check_engine(manifest: &Manifest, host_version: &str) -> Result<(), String> {
    if let Some(engines) = &manifest.engines {
        let requirement =
            semver::VersionReq::parse(&engines.agentero).map_err(|_| "plugin_invalid_engine")?;
        let version = semver::Version::parse(host_version).map_err(|_| "plugin_invalid_engine")?;
        if !requirement.matches(&version) {
            return Err("plugin_incompatible_engine".into());
        }
    }
    Ok(())
}

pub fn valid_setting(setting: &Setting, value: &serde_json::Value) -> bool {
    match setting.kind.as_str() {
        "string" => value.as_str().is_some_and(|s| s.len() <= 4096),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        _ => false,
    }
}

/// M0 deliberately implements just paper.get. No wildcard delegation to Tauri
/// or internal ops; extra fields cannot smuggle a different vault into a call.
pub fn paper_ref(manifest: &Manifest, request: crate::Request) -> Result<String, String> {
    if !manifest.permissions.iter().any(|p| p == "vault:read") {
        return Err("plugin_permission_denied".into());
    }
    if request.op != "paper.get" {
        return Err("plugin_operation_denied".into());
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        r#ref: String,
    }
    let args: Args =
        serde_json::from_value(request.args).map_err(|_| "plugin_invalid_arguments")?;
    if args.r#ref.is_empty() || args.r#ref.len() > 1024 {
        return Err("plugin_invalid_arguments".into());
    }
    Ok(args.r#ref)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_manifest_without_network_secrets_still_parses() {
        // Existing plugins predate OAuth; the new field must stay optional.
        let manifest: Manifest = serde_json::from_value(json!({
            "apiVersion": 2,
            "id": "hf-daily",
            "permissions": ["net:huggingface.co"],
            "network": {"hosts": ["huggingface.co"], "loopback": false},
        }))
        .unwrap();
        assert!(manifest.network.unwrap().secrets.is_empty());
    }

    #[test]
    fn an_oauth_secret_declaration_parses_with_defaults() {
        let manifest: Manifest = serde_json::from_value(json!({
            "apiVersion": 2,
            "id": "google-drive",
            "permissions": ["net:www.googleapis.com", "oauth:accounts", "oauth:connect"],
            "network": {
                "hosts": ["www.googleapis.com", "oauth2.googleapis.com"],
                "secrets": [{
                    "key": "drive",
                    "label": {"en": "Google Drive", "zh-CN": "Google 云端硬盘"},
                    "source": "oauth",
                    "inject": {
                        "header": "Authorization",
                        "format": "Bearer {value}",
                        "hosts": ["www.googleapis.com"],
                    },
                    "oauth": {
                        "authorizeUrl": "https://accounts.google.com/o/oauth2/v2/auth",
                        "tokenUrl": "https://oauth2.googleapis.com/token",
                        "scopes": ["https://www.googleapis.com/auth/drive.file"],
                        "pkce": true,
                        "extraAuthorizeParams": {"access_type": "offline"},
                        "identity": {
                            "url": "https://www.googleapis.com/oauth2/v3/userinfo",
                            "labelPath": "email",
                        },
                    },
                }],
            },
        }))
        .unwrap();
        let secret = &manifest.network.unwrap().secrets[0];
        assert_eq!(secret.key, "drive");
        assert_eq!(secret.source, "oauth");
        assert_eq!(secret.inject.as_ref().unwrap().header, "Authorization");
        let oauth = secret.oauth.as_ref().unwrap();
        assert!(oauth.pkce);
        assert_eq!(oauth.extra_authorize_params["access_type"], "offline");
        assert_eq!(oauth.identity.as_ref().unwrap().label_path, "email");
        assert!(oauth.client_id.is_none());
    }

    #[test]
    fn a_secret_using_an_unknown_source_is_still_readable_but_not_oauth() {
        // Parsing does not police `source`; the host refuses to serve unknown
        // sources at request time, so a manifest stays forward-compatible.
        let secret: NetworkSecret = serde_json::from_value(json!({
            "key": "k", "source": "vault", "label": {},
        }))
        .unwrap();
        assert_eq!(secret.source, "vault");
        assert!(secret.oauth.is_none());
    }

    #[test]
    fn v2_cli_manifest_loads_a_bounded_nested_entry_and_checks_engine() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("dist")).unwrap();
        std::fs::write(root.path().join("dist/main.js"), "export const cli = {};").unwrap();
        let document = json!({"apiVersion":2,"id":"hf-daily","version":"1.0.0",
            "name":{"en":"HF","zh-CN":"HF"}, "main":"dist/main.js",
            "engines":{"agentero":">=0.9"}, "permissions":["net:huggingface.co"],
            "network":{"hosts":["huggingface.co"],"loopback":false},
            "cli":{"namespace":"hf","commands":[{"id":"daily",
                "summary":{"en":"Daily","zh-CN":"每日"}, "args":{"type":"object"},
                "output":{"type":"object"},"permissions":["net:huggingface.co"],"headless":true}]}});
        std::fs::write(root.path().join("manifest.json"), document.to_string()).unwrap();
        let plugin = load(root.path()).unwrap();
        assert_eq!(plugin.manifest.cli.unwrap().namespace, "hf");
        assert_eq!(plugin.source, "export const cli = {};");
        let manifest: Manifest = serde_json::from_value(document).unwrap();
        assert!(check_engine(&manifest, "0.16.2").is_ok());
        assert!(check_engine(&manifest, "0.8.9").is_err());
        assert!(read_v2_asset(root.path(), "../outside.js", 1024).is_err());
    }

    #[test]
    fn permissions_and_operation_allowlist_are_enforced() {
        let mut manifest = Manifest {
            api_version: 0,
            id: "demo".into(),
            permissions: vec![],
            commands: vec![],
            version: default_version(),
            name: BTreeMap::new(),
            menus: vec![],
            events: vec![],
            settings: vec![],
            ..Default::default()
        };
        let request = || crate::Request {
            op: "paper.get".into(),
            args: json!({"ref":"demo"}),
        };
        assert_eq!(
            paper_ref(&manifest, request()).unwrap_err(),
            "plugin_permission_denied"
        );
        manifest.permissions.push("vault:read".into());
        assert_eq!(paper_ref(&manifest, request()).unwrap(), "demo");
        assert!(paper_ref(
            &manifest,
            crate::Request {
                op: "file.write".into(),
                args: json!({})
            }
        )
        .is_err());
        assert!(paper_ref(
            &manifest,
            crate::Request {
                op: "paper.get".into(),
                args: json!({"ref":"demo","vault":"/other"})
            }
        )
        .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn source_symlink_cannot_escape_plugin_directory() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::NamedTempFile::new().unwrap();
        std::os::unix::fs::symlink(other.path(), root.path().join("main.js")).unwrap();
        assert_eq!(
            read_asset(root.path(), "main.js", 128).unwrap_err(),
            "plugin_asset_outside_directory"
        );
    }
}
