//! Build clap commands from installed plugin declarations without starting workers.

use super::plugin::{self, NamespaceArgs};
use agentero_plugin_host::manifest::{CliContribution, Manifest};
use clap::{error::ErrorKind, Arg, ArgAction, Command, CommandFactory};
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::path::PathBuf;

fn locale() -> &'static str {
    let language = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    if language.to_ascii_lowercase().starts_with("zh") {
        "zh-CN"
    } else {
        "en"
    }
}

fn namespace_command(manifest: &Manifest, cli: &CliContribution) -> Result<Command, String> {
    // The same validation runs before install/update. Check again for older
    // snapshots, but keep one source of truth for argument and flag rules.
    agentero_plugin_service::check_command_schemas(manifest)?;
    let mut namespace = Command::new(cli.namespace.clone())
        .about(
            manifest
                .name
                .get(locale())
                .or_else(|| manifest.name.get("en"))
                .cloned()
                .unwrap_or_default(),
        )
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .arg_required_else_help(true);
    for command in cli.commands.iter().filter(|command| command.headless) {
        let mut cmd = Command::new(command.id.clone()).about(
            command
                .summary
                .get(locale())
                .or_else(|| command.summary.get("en"))
                .cloned()
                .unwrap_or_default(),
        );
        let props = command
            .args
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut positionals = Vec::new();
        for (name, spec) in &props {
            if let Some(position) = spec.get("x-positional").and_then(Value::as_u64) {
                positionals.push((position, name, spec));
                continue;
            }
            let flag = spec
                .get("x-flag")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("--{name}"));
            let flag = flag.strip_prefix("--").ok_or("plugin_invalid_schema")?;
            let mut arg = Arg::new(format!("plugin:{name}"))
                .long(flag.to_owned())
                .action(ArgAction::Set);
            if matches!(
                spec.get("type").and_then(Value::as_str),
                Some("integer" | "number")
            ) {
                arg = arg.allow_negative_numbers(true);
            }
            if spec.get("type").and_then(Value::as_str) == Some("boolean") {
                arg = arg
                    .num_args(0..=1)
                    .require_equals(true)
                    .default_missing_value("true");
            }
            if let Some(help) = spec.get("description").and_then(Value::as_str) {
                arg = arg.help(help.to_string());
            }
            cmd = cmd.arg(arg);
        }
        positionals.sort_by_key(|(position, _, _)| *position);
        for (offset, (_, name, spec)) in positionals.into_iter().enumerate() {
            let mut arg = Arg::new(format!("plugin:{name}"))
                .index(offset + 1)
                .action(ArgAction::Set);
            if matches!(
                spec.get("type").and_then(Value::as_str),
                Some("integer" | "number")
            ) {
                arg = arg.allow_negative_numbers(true);
            }
            if let Some(help) = spec.get("description").and_then(Value::as_str) {
                arg = arg.help(help.to_string());
            }
            cmd = cmd.arg(arg);
        }
        namespace = namespace.subcommand(cmd);
    }
    Ok(namespace)
}

/// Include valid, non-conflicting installed namespaces in generated root help.
pub(crate) fn register(mut root: Command) -> Command {
    let Ok(packages) = plugin::packages() else {
        return root;
    };
    for package in &packages {
        let Some(cli) = &package.manifest.cli else {
            continue;
        };
        if agentero_plugin_host::manifest::validate(&package.manifest).is_err()
            || agentero_plugin_service::check_command_schemas(&package.manifest).is_err()
            || plugin::ensure_unique_namespace(&package.manifest, &packages).is_err()
        {
            continue;
        }
        if let Ok(command) = namespace_command(&package.manifest, cli) {
            root = root.subcommand(command);
        }
    }
    root
}

/// Parse one dynamic namespace using clap, then forward its typed arguments to
/// the same `plugin run` path used by scripts and MCP.
pub(super) fn parse(
    argv: Vec<OsString>,
    package: &agentero_plugin_service::Package,
) -> Result<NamespaceArgs, String> {
    let cli = package
        .manifest
        .cli
        .as_ref()
        .ok_or("plugin_unknown_entry")?;
    let root = crate::Cli::command()
        .subcommand(namespace_command(&package.manifest, cli)?)
        .color(clap::ColorChoice::Never);
    let matches = match root.try_get_matches_from(argv.clone()) {
        Ok(matches) => matches,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp
                    | ErrorKind::DisplayVersion
                    | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            ) =>
        {
            return Ok(NamespaceArgs::Help(error.to_string()))
        }
        Err(error) if error.kind() == ErrorKind::InvalidSubcommand => {
            return Err(format!("plugin_unknown_entry: {error}"))
        }
        Err(error) => return Err(format!("plugin_invalid_arguments: {error}")),
    };
    let (_, namespace) = matches.subcommand().ok_or("plugin_unknown_entry")?;
    let (id, matched) = namespace.subcommand().ok_or("plugin_unknown_entry")?;
    let command = cli
        .commands
        .iter()
        .find(|c| c.headless && c.id == id)
        .ok_or("plugin_unknown_entry")?;
    let props = command
        .args
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut parsed = Map::new();
    for (name, spec) in &props {
        let Some(raw) = matched.get_one::<String>(&format!("plugin:{name}")) else {
            continue;
        };
        let value = match spec.get("type").and_then(Value::as_str) {
            Some("string") => Value::String(raw.clone()),
            Some("integer") => raw
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| "plugin_invalid_arguments: expected integer")?,
            Some("number") => raw
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .ok_or("plugin_invalid_arguments: expected number")?,
            Some("boolean") => raw
                .parse::<bool>()
                .map(Value::Bool)
                .map_err(|_| "plugin_invalid_arguments: expected boolean")?,
            Some("array" | "object" | "null") => {
                serde_json::from_str(raw).map_err(|_| "plugin_invalid_arguments: expected JSON")?
            }
            _ => return Err("plugin_invalid_schema".into()),
        };
        parsed.insert(name.clone(), value);
    }
    let mut out = vec![argv[0].clone()];
    if let Some(path) = matches.get_one::<PathBuf>("vault") {
        out.push("--vault".into());
        out.push(path.as_os_str().to_owned());
    }
    for (id, flag) in [
        ("json", "--json"),
        ("pretty", "--pretty"),
        ("quiet", "--quiet"),
        ("yes", "--yes"),
    ] {
        if matches.get_flag(id) {
            out.push(flag.into());
        }
    }
    if let Some(url) = matches.get_one::<String>("translator_url") {
        out.push("--translator-url".into());
        out.push(url.into());
    }
    if let Some(format) = matches.get_one::<crate::OutputFormat>("output") {
        out.push("--output".into());
        out.push(
            match format {
                crate::OutputFormat::Json => "json",
                crate::OutputFormat::Text => "text",
            }
            .into(),
        );
    }
    if let Some(color) = matches.get_one::<crate::ColorWhen>("color") {
        out.push("--color".into());
        out.push(
            match color {
                crate::ColorWhen::Auto => "auto",
                crate::ColorWhen::Always => "always",
                crate::ColorWhen::Never => "never",
            }
            .into(),
        );
    }
    out.extend([
        "plugin".into(),
        "run".into(),
        package.id.clone().into(),
        id.into(),
        "--args".into(),
        Value::Object(parsed).to_string().into(),
    ]);
    Ok(NamespaceArgs::Arguments(out))
}
