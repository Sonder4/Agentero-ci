//! Desktop adapter for the shared plugin capability broker.
use super::*;
use agentero_core::features::google_drive::{
    self as DriveAccount, DriveAccount as DriveAccountRecord,
};
use agentero_core::fs::sanitize_vault_rel;
use agentero_core::plugins::broker::{self, Context, HostEnv, Reply};
use std::path::Path;
use tauri::Emitter;

fn write_guard(
    loaded: &Loaded,
    app: &tauri::AppHandle,
    blocked: &[String],
    rel: &str,
) -> Result<(), String> {
    if loaded.cancel.is_cancelled() {
        return Err("plugin_cancelled".into());
    }
    // Until every editor can provide a cross-window transaction, never write
    // text while the same Vault is also open in a second window.
    if app
        .state::<VaultHolders>()
        .holder_count(&loaded.vault.to_string_lossy())
        > 1
    {
        return Err("plugin_vault_open_in_multiple_windows".into());
    }
    let rel = sanitize_vault_rel(rel)?;
    let manager = app.state::<PluginManager>();
    let editors = manager.2.lock().unwrap_or_else(|e| e.into_inner());
    if editors
        .values()
        .filter(|(vault, _)| vault == &loaded.vault)
        .flat_map(|(_, paths)| paths)
        .any(|p| p.replace('\\', "/").eq_ignore_ascii_case(&rel))
    {
        return Err("plugin_unsaved_editor".into());
    }
    if blocked
        .iter()
        .any(|p| p.replace('\\', "/").eq_ignore_ascii_case(&rel))
    {
        return Err("plugin_unsaved_editor".into());
    }
    Ok(())
}

struct DesktopEnv<'a> {
    loaded: &'a Loaded,
    app: &'a tauri::AppHandle,
    blocked: &'a [String],
}

/// Resolve a declared `network.secrets` key to the plugin's OAuth declaration.
fn oauth_declaration<'a>(
    loaded: &'a Loaded,
    key: &str,
) -> Result<&'a manifest::OauthProviderDeclaration, String> {
    let secret = loaded
        .plugin
        .manifest
        .network
        .as_ref()
        .and_then(|network| network.secrets.iter().find(|secret| secret.key == key))
        .ok_or("plugin_unknown_secret")?;
    if secret.source != "oauth" {
        return Err("plugin_unknown_secret".into());
    }
    secret
        .oauth
        .as_ref()
        .ok_or_else(|| "plugin_unknown_secret".to_string())
}

/// Account metadata only. `DriveAccount` never holds a token, and this mapping
/// keeps the reply to the documented `oauth.accounts` fields.
fn account_json(account: &DriveAccountRecord, default_id: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "id": account.id,
        "label": account.label,
        "status": account.status,
        "scopeStale": account.scope_stale,
        "isDefault": default_id == Some(account.id.as_str()),
    })
}

/// Resolve the access token for one declared secret.
///
/// Today `source: "oauth"` maps to the built-in Google Drive accounts. The token
/// stays in this scope and is handed straight to the request builder.
async fn resolve_secret_value(
    loaded: &Loaded,
    secret: &manifest::NetworkSecret,
    account_id: Option<&str>,
) -> Result<String, String> {
    if secret.source != "oauth" {
        return Err("plugin_unknown_secret".into());
    }
    let declaration = secret
        .oauth
        .as_ref()
        .ok_or_else(|| "plugin_unknown_secret".to_string())?;
    // Only the host's built-in client is served. A plugin-declared client would
    // need its own consent record, which does not exist yet.
    if declaration
        .client_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
    {
        return Err("plugin_unknown_secret".into());
    }
    let accounts = DriveAccount::accounts().map_err(|e| e.to_string())?;
    // A named account must exist; otherwise the default (first) one is used.
    let account = match account_id {
        Some(id) => accounts
            .iter()
            .find(|account| account.id == id)
            .ok_or("plugin_unknown_account")?,
        None => accounts.first().ok_or("plugin_no_account")?,
    };
    let client = DriveAccount::DriveClient::for_account(&account.id).map_err(|e| e.to_string())?;
    let _ = loaded;
    client.token().await.map_err(|e| e.to_string())
}

impl HostEnv for DesktopEnv<'_> {
    fn paper_semantic(
        &self,
        vault: &Path,
        action: &str,
        input: &str,
        offset: usize,
        limit: usize,
        force: bool,
    ) -> Reply {
        use crate::features::paper::discovery::recommend::commands::semantic_dispatch;
        tauri::async_runtime::block_on(async {
            tokio::select! {
                biased;
                _ = self.loaded.cancel.cancelled() => Err("plugin_cancelled".into()),
                result = semantic_dispatch(self.app, vault, action, input, offset, limit, force) => result.map_err(|error| error.to_string()),
            }
        })
    }

    fn guard_write(&self, rel: &str) -> Result<(), String> {
        write_guard(self.loaded, self.app, self.blocked, rel)
    }

    fn move_paper(&self, root: &Path, source: &str, destination: &str) -> Reply {
        let handle = self
            .app
            .state::<crate::features::markdown::wiki::WikiIndexState>()
            .handle();
        let mut index = handle.lock().map_err(|e| e.to_string())?;
        let result = agentero_core::features::paper::catalog::move_paper::move_with_index(
            root,
            source,
            destination,
            self.blocked,
            &mut index,
        )
        .map_err(|e| e.to_string())?;
        serde_json::to_value(result).map_err(|e| e.to_string())
    }

    fn oauth_accounts(&self, key: &str) -> Reply {
        oauth_declaration(self.loaded, key)?;
        let accounts = DriveAccount::accounts().map_err(|e| e.to_string())?;
        let default_id = accounts.first().map(|account| account.id.clone());
        Ok(serde_json::json!({
            "key": key,
            "accounts": accounts
                .iter()
                .map(|account| account_json(account, default_id.as_deref()))
                .collect::<Vec<_>>(),
            "defaultAccountId": default_id,
        }))
    }

    fn oauth_set_default(&self, key: &str, account_id: &str) -> Reply {
        oauth_declaration(self.loaded, key)?;
        let accounts = DriveAccount::accounts().map_err(|e| e.to_string())?;
        let account = accounts
            .iter()
            .find(|account| account.id == account_id)
            .ok_or("plugin_unknown_account")?;
        Ok(serde_json::json!({
            "key": key,
            "defaultAccountId": account.id,
            "label": account.label,
        }))
    }

    fn oauth_report_insufficient(&self, key: &str, account_id: &str) -> Reply {
        oauth_declaration(self.loaded, key)?;
        let account =
            DriveAccount::report_insufficient_scopes(account_id).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({
            "key": key,
            "accountId": account.id,
            "needsReconnect": account.scope_stale,
        }))
    }
}

pub async fn dispatch(
    loaded: Arc<Loaded>,
    request: agentero_plugin_host::Request,
    mut blocked: Vec<String>,
    app: tauri::AppHandle,
) -> Reply {
    if request.op == "net.fetch" || request.op == "net.download" {
        let download = request.op == "net.download";
        let args = request.args.as_object().ok_or("plugin_invalid_arguments")?;
        let allowed = if download {
            &["url", "path", "secret", "account"][..]
        } else {
            &["url", "secret", "account"][..]
        };
        if args.is_empty()
            || args.len() > allowed.len()
            || args.keys().any(|k| !allowed.contains(&k.as_str()))
        {
            return Err("plugin_invalid_arguments".into());
        }
        let url = args
            .get("url")
            .and_then(serde_json::Value::as_str)
            .filter(|url| url.len() <= 8192)
            .ok_or("plugin_invalid_argument: url")?;
        let network = loaded.plugin.manifest.network.as_ref();
        let hosts = network.map(|n| n.hosts.as_slice()).unwrap_or(&[]);
        // Bound outside the match so the borrowed value outlives the credential.
        let mut resolved = None;
        if let Some(key) = args.get("secret").and_then(serde_json::Value::as_str) {
            let secret = network
                .and_then(|n| n.secrets.iter().find(|secret| secret.key == key))
                .ok_or("plugin_unknown_secret")?;
            let account = args.get("account").and_then(serde_json::Value::as_str);
            resolved = Some((
                secret,
                resolve_secret_value(&loaded, secret, account).await?,
            ));
        }
        let credential = match resolved.as_ref() {
            None => None,
            Some((secret, value)) => {
                let inject = secret.inject.as_ref().ok_or("plugin_unknown_secret")?;
                Some(agentero_core::plugins::net::Credential {
                    header: &inject.header,
                    value,
                    hosts: &inject.hosts,
                })
            }
        };
        if !download {
            let response = tokio::select! {
                _ = loaded.cancel.cancelled() => return Err("plugin_cancelled".into()),
                response = agentero_core::plugins::net::fetch(&loaded.plugin.manifest.id, url, hosts, &loaded.grants, credential) => response?,
            };
            return serde_json::to_value(response).map_err(|error| error.to_string());
        }

        // Download: resolve the destination inside the Vault and run the same
        // write guard as any other plugin write before touching the network.
        let raw = args
            .get("path")
            .and_then(serde_json::Value::as_str)
            .ok_or("plugin_invalid_argument: path")?;
        let rel = agentero_core::fs::sanitize_vault_rel(raw)?;
        let dest = broker::target(&loaded.vault, &rel)?;
        let manager = app.state::<PluginManager>();
        let blocked = {
            let mut all = blocked.clone();
            all.extend(
                manager
                    .2
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .values()
                    .filter(|(vault, _)| vault == &loaded.vault)
                    .flat_map(|(_, paths)| paths.clone()),
            );
            all
        };
        write_guard(&loaded, &app, &blocked, &rel)?;
        let response = tokio::select! {
            _ = loaded.cancel.cancelled() => return Err("plugin_cancelled".into()),
            response = agentero_core::plugins::net::download(
                agentero_core::plugins::net::DownloadRequest {
                    plugin_id: &loaded.plugin.manifest.id,
                    url,
                    declared_hosts: hosts,
                    grants: &loaded.grants,
                    rel: &rel,
                    dest: &dest,
                    max_bytes: agentero_core::plugins::net::MAX_DOWNLOAD_BYTES,
                },
                credential,
            ) => response?,
        };
        return serde_json::to_value(response).map_err(|error| error.to_string());
    }
    tokio::task::spawn_blocking(move || {
        let manager = app.state::<PluginManager>();
        // Keep revocation, configuration and plugin mutations serialized.
        let _lock = (!request.op.starts_with("paper.semantic."))
            .then(|| manager.1.lock().unwrap_or_else(|e| e.into_inner()));
        if loaded.cancel.is_cancelled() {
            return Err("plugin_cancelled".into());
        }
        blocked.extend(
            manager
                .2
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .filter(|(vault, _)| vault == &loaded.vault)
                .flat_map(|(_, paths)| paths.clone()),
        );
        let env = DesktopEnv {
            loaded: &loaded,
            app: &app,
            blocked: &blocked,
        };
        let ctx = Context {
            vault: &loaded.vault,
            plugin_id: &loaded.plugin.manifest.id,
            grants: &loaded.grants,
            env: &env,
        };
        let output = broker::dispatch(&ctx, &request.op, &request.args)?;
        if !request.op.starts_with("storage.")
            && agentero_core::ops::get(&request.op).is_some_and(|spec| {
                matches!(
                    spec.side_effects,
                    agentero_core::ops::OpSideEffect::Write
                        | agentero_core::ops::OpSideEffect::Destructive
                )
            })
        {
            let _ = app.emit(
                "plugins:data-changed",
                loaded.vault.to_string_lossy().to_string(),
            );
        }
        Ok(output)
    })
    .await
    .map_err(|e| e.to_string())?
}
