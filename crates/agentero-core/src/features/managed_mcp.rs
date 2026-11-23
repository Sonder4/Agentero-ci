//! Global MCP servers and their project configuration.

mod merge;

use crate::error::AppError;
use crate::fs::{json_store_with, AtomicOpts, SidecarLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const MASK: &str = "********";
const LOOPBACK: &str = "agentero-loopback";
type Servers = BTreeMap<String, Value>;

#[derive(Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum McpTransport {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

#[derive(Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ManagedMcpServer {
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransport,
}

impl McpTransport {
    fn credentials(&self) -> &BTreeMap<String, String> {
        match self {
            Self::Stdio { env, .. } => env,
            Self::Http { headers, .. } => headers,
        }
    }

    fn credentials_mut(&mut self) -> &mut BTreeMap<String, String> {
        match self {
            Self::Stdio { env, .. } => env,
            Self::Http { headers, .. } => headers,
        }
    }
}

pub fn store_path() -> PathBuf {
    crate::paths::agentero_config_dir().join("mcp-servers.json")
}

pub fn read(path: &Path) -> Result<Vec<ManagedMcpServer>, AppError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let servers: Vec<ManagedMcpServer> = serde_json::from_slice(&bytes)
                .map_err(|_| AppError::message("Invalid MCP settings file"))?;
            for server in &servers {
                validate(server)?;
            }
            Ok(servers)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

pub fn configured_loopback() -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Settings {
        mcp_enabled: bool,
        mcp_port: u16,
    }
    let bytes = std::fs::read(crate::paths::settings_path()).ok()?;
    let settings: Settings = serde_json::from_slice(&bytes).ok()?;
    (settings.mcp_enabled && settings.mcp_port != 0)
        .then(|| format!("http://127.0.0.1:{}/mcp", settings.mcp_port))
}

pub fn list() -> Result<Vec<ManagedMcpServer>, AppError> {
    let mut servers = read(&store_path())?;
    for server in &mut servers {
        for secret in server.transport.credentials_mut().values_mut() {
            *secret = MASK.into();
        }
    }
    Ok(servers)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 23
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && name != "loopback"
}

fn env_name(name: &str) -> bool {
    let valid = name
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    valid
        && name.starts_with(|ch: char| ch.is_ascii_uppercase())
        && name.len() <= 96
        && ![
            "PATH",
            "HOME",
            "APPDATA",
            "COMSPEC",
            "SHELL",
            "TMP",
            "TEMP",
            "USERPROFILE",
            "SYSTEMROOT",
            "WINDIR",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
        ]
        .contains(&name)
        && ![
            "NODE_",
            "LD_",
            "DYLD_",
            "BASH",
            "PYTHON",
            "AGENTERO_",
            "PI_",
            "DSH_",
            "XDG_",
            "CODEX_",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn validate(server: &ManagedMcpServer) -> Result<(), AppError> {
    if !valid_name(&server.name) {
        return Err(AppError::message(
            "Invalid MCP server name (1–23 lowercase letters, digits or hyphens)",
        ));
    }
    let credentials = server.transport.credentials();
    if credentials.len() > 64
        || credentials
            .values()
            .any(|val| val.len() > 8192 || val.contains(['\0', '\r', '\n']))
    {
        return Err(AppError::message("Invalid MCP credential value"));
    }
    match &server.transport {
        McpTransport::Stdio { command, args, env } => {
            if command.trim().is_empty()
                || command.contains('\0')
                || args.iter().any(|arg| arg.contains('\0'))
                || env.keys().any(|key| !env_name(key))
            {
                return Err(AppError::message(
                    "Invalid executable, arguments or reserved environment name",
                ));
            }
        }
        McpTransport::Http { url, headers } => {
            let endpoint =
                url::Url::parse(url).map_err(|_| AppError::message("Invalid MCP HTTP URL"))?;
            if !matches!(endpoint.scheme(), "http" | "https")
                || endpoint.host().is_none()
                || !endpoint.username().is_empty()
                || endpoint.password().is_some()
                || endpoint.fragment().is_some()
                || headers.keys().any(|key| !header_name(key))
            {
                return Err(AppError::message("Invalid MCP endpoint or header name"));
            }
        }
    }
    Ok(())
}

fn header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

pub fn save(mut server: ManagedMcpServer) -> Result<(), AppError> {
    validate(&server)?;
    let path = store_path();
    let _guard = SidecarLock::acquire(&path)?;
    let mut servers = read(&path)?;
    let existing = servers.iter_mut().find(|other| other.name == server.name);
    let transport = std::mem::discriminant(&server.transport);
    for (key, value) in server.transport.credentials_mut() {
        if *value == MASK {
            *value = existing
                .as_ref()
                .filter(|old| std::mem::discriminant(&old.transport) == transport)
                .and_then(|old| old.transport.credentials().get(key))
                .cloned()
                .ok_or_else(|| AppError::message("Enter a value for the new MCP credential"))?;
        }
    }
    if let Some(existing) = existing {
        *existing = server;
    } else {
        servers.push(server);
    }
    let mut env = HashMap::new();
    for server in servers.iter().filter(|server| server.enabled) {
        if let McpTransport::Stdio { env: values, .. } = &server.transport {
            for (name, value) in values {
                if env.insert(name, value).is_some_and(|old| old != value) {
                    return Err(AppError::message("Enabled stdio MCP servers use different values for the same environment variable"));
                }
            }
        }
    }
    json_store_with(&path, &servers, &AtomicOpts::OWNER_ONLY)
}

pub fn remove(name: &str) -> Result<(), AppError> {
    let path = store_path();
    let _guard = SidecarLock::acquire(&path)?;
    let mut servers = read(&path)?;
    servers.retain(|server| server.name != name);
    json_store_with(&path, &servers, &AtomicOpts::OWNER_ONLY)
}

fn reference(server: &str, field: &str) -> String {
    format!(
        "AGENTERO_MCP_{}_{}",
        hex::encode(server),
        hex::encode(field)
    )
}

/// Only credentials consumed by the chosen adapter are handed to that process.
pub fn add_credentials(env: &mut HashMap<String, String>, codex: bool) -> Result<bool, AppError> {
    let mut has_secrets = false;
    for server in read(&store_path())?
        .into_iter()
        .filter(|server| server.enabled)
    {
        let stdio = matches!(&server.transport, McpTransport::Stdio { .. });
        for (field, value) in server.transport.credentials() {
            let key = if codex && stdio {
                field.clone()
            } else {
                reference(&server.name, field)
            };
            if codex
                && stdio
                && env.iter().any(|(existing, secret)| {
                    existing.eq_ignore_ascii_case(&key) && secret != value
                })
            {
                return Err(AppError::message(format!(
                    "MCP stdio credential conflicts with Codex environment variable {key}"
                )));
            }
            env.insert(key, value.clone());
            has_secrets = true;
        }
    }
    Ok(has_secrets)
}

fn values(server: &ManagedMcpServer, codex: bool) -> Value {
    let reference_map = |secret: &BTreeMap<String, String>| {
        secret
            .keys()
            .map(|key| {
                let name = reference(&server.name, key);
                (
                    key.clone(),
                    if codex { name } else { format!("${{{name}}}") },
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    match &server.transport {
        McpTransport::Stdio { command, args, env } if codex => {
            json!({ "command": command, "args": args, "env_vars": env.keys().collect::<Vec<_>>() })
        }
        McpTransport::Stdio { command, args, env } => {
            json!({ "type": "stdio", "command": command, "args": args, "env": reference_map(env) })
        }
        McpTransport::Http { url, headers } if codex => {
            json!({ "url": url, "env_http_headers": reference_map(headers) })
        }
        McpTransport::Http { url, headers } => {
            json!({ "type": "http", "url": url, "headers": reference_map(headers) })
        }
    }
}

fn entries(servers: &[ManagedMcpServer], loopback: Option<&str>, codex: bool) -> Servers {
    let mut result = servers
        .iter()
        .filter(|server| server.enabled)
        .map(|server| (format!("agentero-{}", server.name), values(server, codex)))
        .collect::<Servers>();
    if let Some(url) = loopback {
        result.insert(
            LOOPBACK.into(),
            if codex {
                json!({"url": url})
            } else {
                json!({"type": "http", "url": url})
            },
        );
    }
    result
}

pub fn sync_project(root: &Path, loopback: Option<&str>) -> Result<(), AppError> {
    let path = store_path();
    let _guard = SidecarLock::acquire(&path)?;
    let servers = read(&path)?;
    let json = entries(&servers, loopback, false);
    let toml = entries(&servers, loopback, true);
    let mut failures = Vec::new();
    for (relative, desired, format) in [
        (".mcp.json", &json, merge::Format::Json),
        (".codex/config.toml", &toml, merge::Format::Toml),
        (".pi/mcp.json", &json, merge::Format::Json),
    ] {
        if let Err(error) = merge::sync(root, relative, desired, format) {
            failures.push(format!("{relative}: {error}"));
        }
    }
    if let Err(error) = merge::sync_patch(root, dsh_patch(&servers, loopback).as_deref()) {
        failures.push(format!(".dsh/agentero-mcp.patch.yml: {error}"));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::message(failures.join("\n")))
    }
}

pub fn sync_pi(home: &Path, loopback: Option<&str>) -> Result<(), AppError> {
    let path = store_path();
    let _guard = SidecarLock::acquire(&path)?;
    let servers = read(&path)?;
    merge::sync(
        home,
        "mcp.json",
        &entries(&servers, loopback, false),
        merge::Format::Json,
    )
}

// Cordis patch rows insert private MCP clients into the selected composition.
fn dsh_patch(servers: &[ManagedMcpServer], loopback: Option<&str>) -> Option<String> {
    let entries = entries(servers, loopback, false);
    if entries.is_empty() {
        return None;
    }
    let mut patch = String::from("- insert:\n");
    for (name, config) in entries {
        let transport = if config["type"] == "stdio" {
            "stdio"
        } else {
            "streamable-http"
        };
        patch.push_str(&format!("    - id: {name}\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: {name}\n        transport: {transport}\n"));
        for key in ["url", "command", "args"] {
            if let Some(value) = config.get(key) {
                patch.push_str(&format!("        {key}: {value}\n"));
            }
        }
        for key in ["env", "headers"] {
            if let Some(fields) = config[key].as_object().filter(|fields| !fields.is_empty()) {
                patch.push_str(&format!("        {key}:\n"));
                for (field, value) in fields {
                    let variable = value
                        .as_str()
                        .and_then(|value| value.strip_prefix("${"))
                        .and_then(|value| value.strip_suffix('}'))
                        .unwrap_or_default();
                    let field = json!(field);
                    patch.push_str(&format!("          {field}: !!js process.env.{variable}\n"));
                }
            }
        }
    }
    Some(patch)
}

pub fn dsh_launch_patch(loopback: Option<&str>) -> Result<Option<PathBuf>, AppError> {
    let path = store_path();
    let _guard = SidecarLock::acquire(&path)?;
    let Some(patch) = dsh_patch(&read(&path)?, loopback) else {
        return Ok(None);
    };
    // Launch reads an app-owned copy, so a project cannot inject Cordis code.
    let path = crate::paths::agentero_config_dir().join("agentero-mcp.dsh.patch.yml");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(patch.as_str()) {
        crate::fs::atomic_write_with(&path, patch.as_bytes(), &AtomicOpts::OWNER_ONLY)?;
    }
    Ok(Some(path))
}
