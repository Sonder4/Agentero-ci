//! Headless plugin lifecycle. Packages and grants share the desktop registry;
//! execution uses the same broker and isolated worker as the desktop host.
use crate::error::{CliError, ExitCode};
use crate::resolve::{resolve_vault, GlobalOpts};
use agentero_core::plugins::{load_plugins, store_plugins, PluginsDocument};
use agentero_plugin_host::manifest;
#[cfg(test)]
use agentero_plugin_service::apply_schema;
use agentero_plugin_service::{Exposure, Package, Scope};
use clap::{CommandFactory, Subcommand};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Subcommand)]
pub enum PluginCmd {
    /// Install an immutable snapshot of a plugin directory.
    Install { directory: PathBuf },
    /// List installed plugins.
    List,
    /// Inspect a plugin directory without installing it.
    Inspect { directory: PathBuf },
    /// Show an installed plugin's manifest.
    Info { id: String },
    /// Enable a plugin for the current Vault without granting new permissions.
    Enable { id: String },
    /// Disable a plugin for the current Vault.
    Disable { id: String },
    /// Enable a plugin for the current Vault and grant declared permissions.
    Grant {
        id: String,
        #[arg(long = "permission", required = true)]
        permissions: Vec<String>,
    },
    /// Revoke permissions from the current Vault.
    Revoke {
        id: String,
        #[arg(long = "permission", required = true)]
        permissions: Vec<String>,
    },
    /// Remove a plugin; its private data is retained.
    #[command(alias = "uninstall")]
    Remove { id: String },
    /// Show this plugin's desktop execution records.
    Logs {
        id: String,
        #[arg(short = 'n', long = "lines", default_value_t = 200)]
        lines: usize,
        #[arg(long = "log-dir", env = "AGENTERO_LOG_DIR")]
        log_dir: Option<PathBuf>,
    },
    /// Run a declared headless command with JSON arguments.
    Run {
        id: String,
        command: String,
        #[arg(long = "args", default_value = "{}")]
        arguments: String,
    },
}

/// Error codes produced by the plugin host, service, broker and network layer,
/// passed through to `error.code` unchanged. Anything else (I/O, JSON, registry
/// load messages) becomes `plugin_failed`. Keep in step with the code table in
/// `docs/backend/plugins.md` and `docs/backend/cli.md`.
const PLUGIN_CODES: &[&str] = &[
    // Registry, install and grants.
    "plugin_not_installed",
    "plugin_not_enabled",
    "plugin_invalid_grant",
    "plugin_invalid_package",
    "plugin_invalid_registry",
    "plugin_install_limit",
    "plugin_namespace_conflict",
    "plugin_invalid_manifest",
    "plugin_manifest_limit",
    "plugin_incompatible_engine",
    "plugin_invalid_engine",
    "plugin_unsupported_permission",
    "plugin_invalid_cli",
    "plugin_invalid_commands",
    "plugin_invalid_event",
    "plugin_invalid_menu",
    "plugin_invalid_network",
    "plugin_invalid_setting",
    "plugin_invalid_settings",
    "plugin_invalid_asset",
    "plugin_asset_limit",
    "plugin_asset_too_large",
    "plugin_asset_outside_directory",
    "plugin_runtime_limits",
    "plugin_runtime_unsupported",
    // Arguments and results.
    "plugin_invalid_arguments",
    "plugin_invalid_argument",
    "plugin_invalid_schema",
    "plugin_invalid_result",
    "plugin_unknown_entry",
    // Worker process.
    "plugin_exception",
    "plugin_timeout",
    "plugin_cancelled",
    "plugin_worker_missing",
    "plugin_worker_failed",
    "plugin_worker_start_timeout",
    "plugin_frame_too_large",
    "plugin_invalid_frame",
    "plugin_call_limit",
    // Broker operations.
    "plugin_permission_denied",
    "plugin_operation_denied",
    "plugin_operation_unavailable",
    "plugin_cli_write_requires_editor_guard",
    "plugin_use_notes_write",
    "plugin_revision_conflict",
    "plugin_text_limit",
    "plugin_invalid_path",
    "plugin_symlink_denied",
    "plugin_managed_path",
    "plugin_managed_tag",
    "plugin_invalid_tags",
    "plugin_invalid_query",
    "plugin_invalid_page",
    "plugin_invalid_mode",
    "plugin_invalid_value",
    "plugin_invalid_key",
    "plugin_invalid_storage",
    "plugin_storage_limit",
    // Network, secrets and accounts.
    "plugin_invalid_url",
    "plugin_invalid_secret",
    "plugin_unknown_secret",
    "plugin_unknown_account",
    "plugin_no_account",
    "plugin_network_https_required",
    "plugin_network_address_denied",
    "plugin_network_dns_failed",
    "plugin_network_failed",
    "plugin_network_timeout",
    "plugin_network_status",
    "plugin_network_redirect_limit",
    "plugin_network_invalid_redirect",
    "plugin_network_response_too_large",
    "plugin_network_invalid_utf",
    "plugin_download_failed",
    "plugin_download_timeout",
];

fn failure(message: impl std::fmt::Display) -> CliError {
    let message = message.to_string();
    let prefix = message.split(':').next().unwrap_or("");
    let code = PLUGIN_CODES
        .iter()
        .copied()
        .find(|code| *code == prefix)
        .unwrap_or("plugin_failed");
    CliError::new(code, message, ExitCode::Business)
}

fn load() -> Result<Value, CliError> {
    load_plugins(&agentero_core::paths::plugins_path())
        .map(|doc| doc.as_value().clone())
        .map_err(failure)
}

fn save(value: Value) -> Result<(), CliError> {
    let doc = PluginsDocument::from_value(value).map_err(failure)?;
    store_plugins(&agentero_core::paths::plugins_path(), &doc).map_err(failure)
}

pub(super) fn packages() -> Result<Vec<Package>, CliError> {
    agentero_plugin_service::packages().map_err(failure)
}

/// Descriptions are read from snapshots without starting a worker.
pub(super) fn descriptions() -> Result<Vec<Value>, CliError> {
    let mut result = Vec::new();
    for package in packages()? {
        if let Some(cli) = package.manifest.cli {
            for command in cli.commands.into_iter().filter(|command| command.headless) {
                result.push(json!({
                    "id": format!("plugin.{}.{}", package.id, command.id),
                    "cli": format!("agentero {} {}", cli.namespace, command.id),
                    "summary": command.summary.get("en").cloned().unwrap_or_default(),
                    "permissions": command.permissions,
                    "input": command.args,
                    "output": command.output,
                    "stability": "experimental"
                }));
            }
        }
    }
    Ok(result)
}

fn vault_key(globals: &GlobalOpts) -> Result<(PathBuf, String), CliError> {
    let vault = resolve_vault(globals)?.canonicalize()?;
    // Same key as the desktop app: no Windows `\\?\` verbatim prefix.
    let key = agentero_core::plugins::scope_key(&vault);
    Ok((vault, key))
}

fn builtin_namespace(name: &str) -> bool {
    name.eq_ignore_ascii_case("help")
        || crate::Cli::command().get_subcommands().any(|cmd| {
            cmd.get_name().eq_ignore_ascii_case(name)
                || cmd
                    .get_all_aliases()
                    .any(|alias| alias.eq_ignore_ascii_case(name))
        })
}

pub(super) fn ensure_unique_namespace(
    plugin: &manifest::Manifest,
    packages: &[Package],
) -> Result<(), CliError> {
    let Some(cli) = &plugin.cli else {
        return Ok(());
    };
    let installed = packages
        .iter()
        .filter(|other| other.id != plugin.id)
        .filter_map(|other| other.manifest.cli.as_ref())
        .any(|other| other.namespace.eq_ignore_ascii_case(&cli.namespace));
    if builtin_namespace(&cli.namespace) || installed {
        return Err(failure("plugin_namespace_conflict"));
    }
    Ok(())
}

fn install(directory: &Path) -> Result<Value, CliError> {
    let plugin = manifest::load(directory).map_err(failure)?;
    manifest::check_engine(&plugin.manifest, env!("CARGO_PKG_VERSION")).map_err(failure)?;
    agentero_plugin_service::check_command_schemas(&plugin.manifest).map_err(failure)?;
    let path = agentero_core::paths::plugins_path();
    let _lock = agentero_core::fs::SidecarLock::acquire(&path).map_err(failure)?;
    ensure_unique_namespace(&plugin.manifest, &packages()?)?;
    let mut document = load()?;
    if plugin.manifest.api_version == 2 {
        document["schemaVersion"] = json!(2);
    }
    let entries = document["plugins"]
        .as_array_mut()
        .expect("validated registry");
    let id = plugin.manifest.id.clone();
    let value = serde_json::to_value(Package {
        id: id.clone(),
        manifest: plugin.manifest,
        source: plugin.source,
        modules: plugin.modules,
        scopes: BTreeMap::new(),
    })
    .map_err(failure)?;
    if let Some(old) = entries
        .iter_mut()
        .find(|entry| entry["id"].as_str() == Some(&id))
    {
        // Updating executable code revokes old grants, just like the desktop.
        old.as_object_mut()
            .ok_or_else(|| failure("plugin_invalid_package"))?
            .extend(value.as_object().expect("serialized package").clone());
    } else {
        if entries.len() >= 32 {
            return Err(failure("plugin_install_limit"));
        }
        entries.push(value);
    }
    save(document)?;
    Ok(json!({"id": id, "installed": true}))
}

fn change_grants(
    id: &str,
    permissions: Vec<String>,
    globals: &GlobalOpts,
    revoke: bool,
) -> Result<Value, CliError> {
    let (_, vault) = vault_key(globals)?;
    let path = agentero_core::paths::plugins_path();
    let _lock = agentero_core::fs::SidecarLock::acquire(&path).map_err(failure)?;
    let mut doc = load()?;
    let entry = doc["plugins"]
        .as_array_mut()
        .expect("validated registry")
        .iter_mut()
        .find(|entry| entry["id"].as_str() == Some(id))
        .ok_or_else(|| failure("plugin_not_installed"))?;
    let package: Package = serde_json::from_value(entry.clone()).map_err(failure)?;
    manifest::validate(&package.manifest).map_err(failure)?;
    if permissions
        .iter()
        .any(|permission| !package.manifest.permissions.contains(permission))
    {
        return Err(failure("plugin_invalid_grant"));
    }
    let mut scope = package.scopes.get(&vault).cloned().unwrap_or(Scope {
        enabled: false,
        grants: Vec::new(),
        settings: BTreeMap::new(),
    });
    if revoke {
        scope.grants.retain(|p| !permissions.contains(p));
    } else {
        scope.enabled = true;
        for permission in permissions {
            if !scope.grants.contains(&permission) {
                scope.grants.push(permission);
            }
        }
    }
    if !entry["scopes"].is_object() {
        entry["scopes"] = json!({});
    }
    entry["scopes"][&vault] = serde_json::to_value(&scope).map_err(failure)?;
    save(doc)?;
    Ok(json!({"id":id,"vault":vault,"enabled":scope.enabled,"grants":scope.grants}))
}

fn set_enabled(id: &str, enabled: bool, globals: &GlobalOpts) -> Result<Value, CliError> {
    let (_, vault) = vault_key(globals)?;
    let path = agentero_core::paths::plugins_path();
    let _lock = agentero_core::fs::SidecarLock::acquire(&path).map_err(failure)?;
    let mut doc = load()?;
    let entry = doc["plugins"]
        .as_array_mut()
        .expect("validated registry")
        .iter_mut()
        .find(|entry| entry["id"].as_str() == Some(id))
        .ok_or_else(|| failure("plugin_not_installed"))?;
    let package: Package = serde_json::from_value(entry.clone()).map_err(failure)?;
    manifest::validate(&package.manifest).map_err(failure)?;
    let mut scope = package.scopes.get(&vault).cloned().unwrap_or(Scope {
        enabled: false,
        grants: Vec::new(),
        settings: BTreeMap::new(),
    });
    scope.enabled = enabled;
    if !entry["scopes"].is_object() {
        entry["scopes"] = json!({});
    }
    entry["scopes"][&vault] = serde_json::to_value(&scope).map_err(failure)?;
    save(doc)?;
    Ok(json!({"id":id,"vault":vault,"enabled":enabled}))
}

pub enum NamespaceArgs {
    Arguments(Vec<OsString>),
    Help(String),
}

/// Resolve an installed namespace before clap's path shorthand. Values are
/// translated to the same JSON input used by `plugin run`; built-in commands
/// always retain precedence.
pub fn rewrite_namespace(argv: Vec<OsString>) -> Result<NamespaceArgs, String> {
    let Some(position) = crate::args_rewrite::first_positional_index(argv.get(1..).unwrap_or(&[]))
    else {
        return Ok(NamespaceArgs::Arguments(argv));
    };
    let index = position + 1;
    let Some(namespace) = argv[index].to_str() else {
        return Ok(NamespaceArgs::Arguments(argv));
    };
    // A stale registry can predate a newly added built-in command. It must
    // never prevent the built-in from running, even if its plugin now clashes.
    if builtin_namespace(namespace) {
        return Ok(NamespaceArgs::Arguments(argv));
    }
    let available = match packages() {
        Ok(value) => value,
        Err(_) => return Ok(NamespaceArgs::Arguments(argv)),
    };
    let Some(package) = available.iter().find(|p| {
        p.manifest
            .cli
            .as_ref()
            .is_some_and(|c| c.namespace == namespace)
    }) else {
        return Ok(NamespaceArgs::Arguments(argv));
    };
    ensure_unique_namespace(&package.manifest, &available).map_err(|e| e.to_string())?;
    super::plugin_clap::parse(argv, package)
}

async fn invoke(
    id: &str,
    command: &str,
    args: Value,
    globals: &GlobalOpts,
) -> Result<Value, CliError> {
    let (vault, _) = vault_key(globals)?;
    agentero_plugin_service::invoke(
        &vault,
        id,
        command,
        args,
        Exposure::Cli,
        CancellationToken::new(),
    )
    .await
    .map_err(failure)
}

pub async fn run(cmd: PluginCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    match cmd {
        PluginCmd::Install { directory } => install(&directory),
        PluginCmd::Inspect { directory } => {
            let plugin = manifest::load(&directory).map_err(failure)?;
            manifest::check_engine(&plugin.manifest, env!("CARGO_PKG_VERSION")).map_err(failure)?;
            agentero_plugin_service::check_command_schemas(&plugin.manifest).map_err(failure)?;
            ensure_unique_namespace(&plugin.manifest, &packages()?)?;
            serde_json::to_value(plugin.manifest).map_err(failure)
        }
        PluginCmd::List => {
            Ok(json!({"items": packages()?.iter().map(|p| &p.manifest).collect::<Vec<_>>() }))
        }
        PluginCmd::Info { id } => {
            let package = packages()?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| failure("plugin_not_installed"))?;
            serde_json::to_value(package.manifest).map_err(failure)
        }
        PluginCmd::Enable { id } => set_enabled(&id, true, globals),
        PluginCmd::Disable { id } => set_enabled(&id, false, globals),
        PluginCmd::Grant { id, permissions } => change_grants(&id, permissions, globals, false),
        PluginCmd::Revoke { id, permissions } => change_grants(&id, permissions, globals, true),
        PluginCmd::Remove { id } => {
            let path = agentero_core::paths::plugins_path();
            let _lock = agentero_core::fs::SidecarLock::acquire(&path).map_err(failure)?;
            let mut doc = load()?;
            let entries = doc["plugins"].as_array_mut().expect("validated registry");
            let before = entries.len();
            entries.retain(|entry| entry["id"].as_str() != Some(&id));
            if entries.len() == before {
                return Err(failure("plugin_not_installed"));
            }
            save(doc)?;
            Ok(json!({"id":id,"removed":true}))
        }
        PluginCmd::Logs { id, lines, log_dir } => super::logs::run(super::logs::LogsCmd::Tail {
            since: None,
            level: None,
            grep: Some(format!("plugin={id} ")),
            lines,
            log_dir,
        }),
        PluginCmd::Run {
            id,
            command,
            arguments,
        } => {
            let args = serde_json::from_str(&arguments)
                .map_err(|_| failure("plugin_invalid_arguments"))?;
            invoke(&id, &command, args, globals).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_validate_defaults_bounds_and_output_required_fields() {
        let schema = json!({"type":"object","additionalProperties":false,"properties":{
            "limit":{"type":"integer","default":20,"minimum":1,"maximum":100},
            "date":{"type":"string","format":"date"}}});
        let mut args = json!({"date":"2026-11-26"});
        apply_schema(&mut args, &schema, true).unwrap();
        assert_eq!(args["limit"], 20);
        for mut invalid in [
            json!({"limit":0}),
            json!({"limit":101}),
            json!({"limit":"20"}),
            json!({"date":"2026-02-30"}),
            json!({"unknown":true}),
        ] {
            assert!(
                apply_schema(&mut invalid, &schema, true).is_err(),
                "{invalid}"
            );
        }
        assert!(apply_schema(
            &mut json!({}),
            &json!({"type":"object","required":["items"]}),
            false
        )
        .is_err());
        assert!(apply_schema(
            &mut json!({"items":[]}),
            &json!({"type":"object","required":["items"]}),
            false
        )
        .is_ok());
    }

    #[test]
    fn namespace_reservations_track_builtin_commands() {
        for command in crate::Cli::command().get_subcommands() {
            assert!(
                manifest::RESERVED_CLI_NAMES.contains(&command.get_name()),
                "{}",
                command.get_name()
            );
        }
    }

    #[test]
    fn plugin_error_codes_pass_through_instead_of_plugin_failed() {
        for code in PLUGIN_CODES {
            assert_eq!(failure(code).code, *code);
            assert_eq!(failure(format!("{code}: detail")).code, *code);
        }
        // Status codes carry their HTTP status after the colon.
        assert_eq!(
            failure("plugin_network_status:404").code,
            "plugin_network_status"
        );
        // Unknown text is still folded, so guest or OS text cannot pick a code.
        assert_eq!(failure("No such file or directory").code, "plugin_failed");
        assert_eq!(failure("plugin_made_up").code, "plugin_failed");
    }

    #[test]
    fn every_code_documented_for_plugins_is_passed_through() {
        let doc = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/backend/plugins.md"),
        )
        .expect("plugins.md");
        let mut documented = Vec::new();
        for chunk in doc.split('`').skip(1).step_by(2) {
            let code = chunk.split(':').next().unwrap_or("");
            if code.starts_with("plugin_")
                && code.len() > "plugin_".len()
                && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            {
                documented.push(code.to_string());
            }
        }
        assert!(!documented.is_empty());
        for code in documented {
            assert!(
                PLUGIN_CODES.contains(&code.as_str()),
                "{code} missing from PLUGIN_CODES"
            );
        }
    }
}
