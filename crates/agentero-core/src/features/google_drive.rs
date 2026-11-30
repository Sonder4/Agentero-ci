//! Google Drive OAuth accounts and file operations shared by the desktop and CLI.

use crate::error::AppError;
use crate::features::oauth::{
    self, KeychainTokenStore, OAuthProvider, PendingAuthorization, TokenStore,
};
use crate::fs::{json_store_with, AtomicOpts};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

const DRIVE_API: &str = "https://www.googleapis.com/drive/v3";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Read Drive files, write app-created sync objects, and identify the account.
const SCOPES: &[&str] = &[
    "openid",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/drive.readonly",
    "https://www.googleapis.com/auth/drive.file",
];
const IDENTITY_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
/// Keychain service name; one entry per account id.
const KEYCHAIN_SERVICE: &str = "Agentero Google Drive";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
pub const PDF_MIME: &str = "application/pdf";

/// Why an account stopped working. `None` while connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DriveExpiredReason {
    /// The provider rejected the grant (`invalid_grant`): revoked, expired, or
    /// the account password changed.
    GrantRejected,
    /// The account was connected with a different OAuth client than the one in
    /// use now (e.g. own client → built-in). Its refresh token cannot be used.
    ClientChanged,
    /// No refresh token is stored for this account.
    MissingToken,
    /// The provider refused the OAuth client itself (`invalid_client` /
    /// `unauthorized_client`), e.g. a misconfigured or disabled built-in
    /// client. Runtime only: never written to disk, because a fixed client or
    /// build recovers the account without a reconnect.
    ClientRejected,
}

/// Account metadata. Never carries token bytes, client ids or secrets — this is
/// what the settings pane and (in phase B) plugins see.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveAccount {
    pub id: String,
    /// Opaque connection generation, renewed on every successful sign-in.
    #[serde(default)]
    pub connection_generation: String,
    /// Display label (the Google account email).
    pub label: String,
    /// `connected` or `expired`.
    pub status: String,
    /// Set when `status` is `expired`.
    #[serde(default)]
    pub expired_reason: Option<DriveExpiredReason>,
    pub nickname: String,
    /// The stored grant does not cover the scopes this build declares, or an API
    /// call reported insufficient permission. A hint, not a block.
    #[serde(default)]
    pub scope_stale: bool,
    #[serde(default)]
    pub mobile_access: bool,
}

/// One connected account on disk.
///
/// The refresh token is **not** here: it lives in the OS keychain under
/// `KEYCHAIN_SERVICE` + account id. `legacy_refresh_token` only exists so an
/// account written by an older build can be migrated once, then cleared.
#[derive(Deserialize, Serialize)]
struct AccountRecord {
    account: DriveAccount,
    /// Empty when the account uses the built-in client.
    #[serde(default)]
    client_id: String,
    /// Only kept for accounts the user connected with their own OAuth client;
    /// Google does not treat installed-app secrets as confidential.
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    refresh_token: String,
    /// Key of the in-memory token cache. Every build since the first wrote it;
    /// a file without one is unreadable rather than sharing the nil key.
    session: Uuid,
    /// Scopes the provider granted at connect time (may be fewer than asked).
    #[serde(default)]
    scopes: Vec<String>,
    /// Unix seconds when the cached access token expires (already skewed).
    #[serde(default)]
    expires_at: i64,
    /// Set when the grant is unusable; cleared on a successful connect.
    #[serde(default)]
    expired_reason: Option<DriveExpiredReason>,
}

struct CachedToken {
    token: String,
    expires: Instant,
}

static ACCOUNTS: Mutex<()> = Mutex::new(());
/// One lock per account id for the synchronous record edits (rename, mobile
/// access, scope hints).
static ACCOUNT_LOCKS: LazyLock<Mutex<HashMap<String, std::sync::Arc<Mutex<()>>>>> =
    LazyLock::new(Mutex::default);

/// Serialise work on one account.
fn account_lock(id: &str) -> std::sync::Arc<Mutex<()>> {
    let mut locks = ACCOUNT_LOCKS.lock().expect("Drive account lock registry");
    locks
        .entry(id.to_owned())
        .or_insert_with(|| std::sync::Arc::new(Mutex::new(())))
        .clone()
}

/// One async lock per account id, held from the cache check until a refresh has
/// been persisted. A provider that rotates refresh tokens rejects the old one
/// (`invalid_grant`), so two refreshes racing with the same token would mark a
/// healthy account expired.
static REFRESH_LOCKS: LazyLock<Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(Mutex::default);

fn refresh_lock(id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut locks = REFRESH_LOCKS.lock().expect("Drive refresh lock registry");
    locks
        .entry(id.to_owned())
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// A cached access token for `session` that has not expired yet.
fn cached_token(session: Uuid) -> Option<String> {
    TOKENS
        .lock()
        .expect("Drive token lock")
        .get(&session)
        .filter(|entry| entry.expires > Instant::now())
        .map(|entry| entry.token.clone())
}
static TOKENS: LazyLock<Mutex<HashMap<Uuid, CachedToken>>> = LazyLock::new(Mutex::default);
/// Rejections seen this run, by session, with the reason the pane shows.
static EXPIRED: LazyLock<Mutex<HashMap<Uuid, DriveExpiredReason>>> = LazyLock::new(Mutex::default);

fn drive_error(code: &'static str, message: &'static str) -> AppError {
    AppError::domain(code, message)
}

fn auth_error() -> AppError {
    drive_error("gdrive_reconnect", "reconnect your Google Drive account")
}

fn network_error() -> AppError {
    drive_error("gdrive_network", "could not reach Google Drive")
}

fn response_error() -> AppError {
    drive_error(
        "gdrive_response",
        "Google Drive returned an invalid response",
    )
}

fn id_is_valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn directory() -> PathBuf {
    crate::paths::agentero_config_dir().join("google-drive")
}

fn account_path(id: &str) -> Result<PathBuf, AppError> {
    if id_is_valid(id) {
        Ok(directory().join(format!("{id}.json")))
    } else {
        Err(auth_error())
    }
}

fn load(id: &str) -> Result<AccountRecord, AppError> {
    let path = account_path(id)?;
    let raw = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            auth_error()
        } else {
            e.into()
        }
    })?;
    // The serde message can quote field values; keep it out of the error.
    parse_record(&raw).map_err(|_| {
        drive_error(
            ACCOUNT_CORRUPT,
            "a saved Google Drive account is unreadable; connect it again",
        )
    })
}

/// Domain code of an account file that exists but no longer parses.
const ACCOUNT_CORRUPT: &str = "gdrive_account_corrupt";

/// The record a connect replaces. A file that no longer parses is treated as
/// absent and overwritten, so reconnecting repairs it; nothing is revoked then.
fn previous_record(id: &str) -> Result<Option<AccountRecord>, AppError> {
    if !account_path(id)?.try_exists()? {
        return Ok(None);
    }
    match load(id) {
        Ok(record) => Ok(Some(record)),
        Err(error) if error.code() == ACCOUNT_CORRUPT => {
            log::warn!("replacing an unreadable Google Drive account file on reconnect");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Decode an account file, including the shape written before the keychain
/// migration.
///
/// Older builds stored `account.email` (now `label`) and
/// `account.needsReconnect` instead of `status` + `expiredReason`. The legacy
/// keys are rewritten here rather than through serde attributes on
/// `DriveAccount`, so its generated TS type stays one shape. A legacy
/// `needsReconnect: true` becomes an expiry reason on the record so the account
/// keeps showing as needing a reconnect: `GrantRejected` when the file still
/// carries a refresh token (Google refused it), `MissingToken` when it does not.
/// Only reading is lenient; `save` always writes the current shape.
fn parse_record(raw: &[u8]) -> Result<AccountRecord, serde_json::Error> {
    let mut value: serde_json::Value = serde_json::from_slice(raw)?;
    let mut legacy_needs_reconnect = None;
    if let Some(account) = value
        .get_mut("account")
        .and_then(serde_json::Value::as_object_mut)
    {
        legacy_needs_reconnect = account
            .remove("needsReconnect")
            .and_then(|flag| flag.as_bool());
        if !account.contains_key("label") {
            if let Some(email) = account.remove("email") {
                account.insert("label".into(), email);
            }
        }
        // `present_account` recomputes it; any value parses.
        account
            .entry("status")
            .or_insert_with(|| serde_json::Value::from("connected"));
    }
    let mut record: AccountRecord = serde_json::from_value(value)?;
    if legacy_needs_reconnect == Some(true) && record.expired_reason.is_none() {
        record.expired_reason = Some(if record.refresh_token.is_empty() {
            DriveExpiredReason::MissingToken
        } else {
            DriveExpiredReason::GrantRejected
        });
    }
    Ok(record)
}

fn save(record: &AccountRecord) -> Result<(), AppError> {
    fs::create_dir_all(directory())?;
    json_store_with(
        &account_path(&record.account.id)?,
        record,
        &AtomicOpts::OWNER_ONLY,
    )?;
    Ok(())
}

/// Metadata view of a stored record: status, expiry reason and scope staleness.
///
/// `expired_reason` comes from the record (set when a refresh was rejected or the
/// client changed) and from the in-memory set (a rejection seen this run).
fn present_account(record: &AccountRecord) -> DriveAccount {
    let mut account = record.account.clone();
    account.connection_generation = record.session.to_string();
    let runtime_reason = EXPIRED
        .lock()
        .expect("Drive status lock")
        .get(&record.session)
        .copied();
    // A client change is the most specific explanation, so it wins over a
    // generic grant rejection recorded earlier. A refused client stays
    // `ClientRejected`: reconnecting through the same broken client would not
    // help, so the pane must not ask for it.
    let reason = if client_changed(record) {
        Some(DriveExpiredReason::ClientChanged)
    } else {
        record.expired_reason.or(runtime_reason)
    };
    account.expired_reason = reason;
    account.status = if reason.is_some() {
        "expired".to_owned()
    } else {
        "connected".to_owned()
    };
    account.scope_stale = grant_is_stale(record);
    account
}

/// True when the stored grant predates a scope this build now requires.
///
/// Accounts connected by an older build asked for fewer scopes; they keep
/// working for Drive reads but cannot label themselves, so the pane offers a
/// one-click reconnect. A record with no stored scopes is treated as current so
/// brand-new connections never show the hint.
fn grant_is_stale(record: &AccountRecord) -> bool {
    if record.scopes.is_empty() {
        // No recorded grant: treat as current so a brand-new connection never
        // shows the hint.
        return false;
    }
    SCOPES
        .iter()
        .any(|required| !record.scopes.iter().any(|have| have == required))
}

/// True when the account was connected with a different OAuth client than the
/// one that would be used now (own client → built-in, or a different own client).
///
/// The refresh token is bound to the client that issued it, so switching clients
/// makes the old grant unusable. Detecting this lets the pane explain why.
fn client_changed(record: &AccountRecord) -> bool {
    let stored_id = record.client_id.trim();
    match builtin_client() {
        // Built-in client available. An account with no stored client uses it, so
        // it only changed when the record names a *different* own client.
        Some((id, _)) => !stored_id.is_empty() && stored_id != id,
        // No built-in client. An account that relied on it has no usable client.
        None => stored_id.is_empty(),
    }
}

/// The client id a stored `client_id` stands for: "" means the built-in
/// client, so it resolves to that id (or stays "" when this build has none).
fn effective_client_id(stored: &str) -> String {
    let stored = stored.trim();
    if stored.is_empty() {
        builtin_client().map(|(id, _)| id).unwrap_or_default()
    } else {
        stored.to_owned()
    }
}

/// Exchange a verified code, label the account, and persist it.
///
/// Split from the browser flow so the host can own listener lifetime and the
/// cancellation path, while everything that touches Google stays testable here.
pub async fn connect(
    pending: PendingAuthorization,
    code: &str,
    client_id: Option<&str>,
    client_secret: Option<&str>,
) -> Result<DriveAccount, AppError> {
    connect_with(
        pending,
        code,
        client_id,
        client_secret,
        &token_store(),
        REVOKE_URL,
        &save,
    )
    .await
}

/// A grant issued to a different OAuth client than the one a reconnect used,
/// revoked once the new grant is stored.
struct ReplacedGrant {
    refresh_token: String,
    client_id: String,
    client_secret: String,
}

/// Writes the account record; injected so tests can make it fail.
type PersistRecord<'a> = dyn Fn(&AccountRecord) -> Result<(), AppError> + Sync + 'a;

/// `connect` with the token store, revocation endpoint and record writer
/// injected for tests.
///
/// Every connect asks Google for a fresh refresh token (`prompt=consent`).
/// Revoking at Google drops the whole grant of that account on that client,
/// not one token: revoking the replaced token after a reconnect on the same
/// client would also kill the token just issued, and the account's grants on
/// other devices. So only a grant from a different client (own client ↔
/// built-in, or another own client) is revoked, after the new one is stored.
/// Google itself retires the oldest token past 100 per account and client.
async fn connect_with(
    pending: PendingAuthorization,
    code: &str,
    client_id: Option<&str>,
    client_secret: Option<&str>,
    store: &dyn TokenStore,
    revoke_url: &str,
    persist: &PersistRecord<'_>,
) -> Result<DriveAccount, AppError> {
    let tokens = pending.finish(code).await?;
    let id = if tokens.identity.trim().is_empty() {
        tokens.label.trim().to_owned()
    } else {
        tokens.identity.trim().to_owned()
    };
    if !id_is_valid(&id) || tokens.label.trim().is_empty() {
        return Err(response_error());
    }
    let client_id = client_id
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or_default()
        .to_owned();
    let client_secret = client_secret
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or_default()
        .to_owned();
    let granted = if tokens.granted_scope.is_empty() {
        SCOPES.iter().map(|s| (*s).to_owned()).collect()
    } else {
        tokens.granted_scope.clone()
    };
    let (account, session, replaced) = {
        // The locks `rename` & co. take, in the same order, so a concurrent
        // edit cannot write the previous record back over this one. Held for
        // this synchronous block only, never across an await.
        let lock = account_lock(&id);
        let _held = lock.lock().expect("Drive account lock");
        let _all = ACCOUNTS.lock().expect("Drive account lock");
        let previous = previous_record(&id)?;
        let session = Uuid::new_v4();
        let account = DriveAccount {
            id: id.clone(),
            connection_generation: session.to_string(),
            label: tokens.label.trim().to_owned(),
            status: "connected".into(),
            expired_reason: None,
            nickname: previous
                .as_ref()
                .map(|record| record.account.nickname.clone())
                .unwrap_or_default(),
            scope_stale: false,
            mobile_access: previous
                .as_ref()
                .is_some_and(|record| record.account.mobile_access),
        };
        let record = AccountRecord {
            account: account.clone(),
            // Keep the user's own client so a later refresh does not silently
            // switch to the built-in one; empty means "built-in".
            client_id,
            client_secret,
            refresh_token: String::new(),
            session,
            scopes: granted,
            expires_at: tokens.expires_at,
            expired_reason: None,
        };
        // Read what the new token overwrites, to restore it if the record
        // cannot be written and to revoke it after a client change.
        let prior_token = store.get(&id)?;
        let replaced = previous.as_ref().and_then(|previous| {
            // Compare the clients actually in effect: "" stands for the
            // built-in one, so an own client with the built-in id is the
            // same client and its revocation would kill the new grant.
            if effective_client_id(&previous.client_id) == effective_client_id(&record.client_id) {
                return None;
            }
            // A record from before the keychain may still carry it inline.
            prior_token
                .clone()
                .or_else(|| Some(previous.refresh_token.clone()))
                .filter(|old| !old.is_empty() && *old != tokens.refresh_token)
                .map(|refresh_token| ReplacedGrant {
                    refresh_token,
                    client_id: previous.client_id.trim().to_owned(),
                    client_secret: previous.client_secret.clone(),
                })
        });
        store.put(&id, &tokens.refresh_token)?;
        if let Err(error) = persist(&record) {
            // Put the keychain back so it matches the record still on disk.
            let restored = match &prior_token {
                Some(old) => store.put(&id, old),
                None => store.delete(&id),
            };
            if let Err(restore) = restored {
                log::warn!(
                    "could not restore the Google Drive keychain entry after a failed save: {}",
                    restore.code()
                );
            }
            return Err(error);
        }
        if let Some(previous) = previous {
            forget_token(previous.session);
        }
        (account, record.session, replaced)
    };
    remember_token_at(session, tokens.access_token, tokens.expires_at);
    if let Some(replaced) = replaced {
        revoke_replaced_grant(revoke_url, &replaced).await;
    }
    Ok(account)
}

/// Best-effort revocation of a grant a reconnect replaced. The new grant is
/// already stored, so a failure here only costs one slot of Google's per-client
/// token limit; it is logged and never fails the connect.
async fn revoke_replaced_grant(revoke_url: &str, replaced: &ReplacedGrant) {
    // The token is bound to the client that issued it; an empty stored client
    // means the built-in one.
    let client = if replaced.client_id.trim().is_empty() {
        builtin_client()
    } else {
        Some((
            replaced.client_id.trim().to_owned(),
            replaced.client_secret.trim().to_owned(),
        ))
    };
    let Some((client_id, client_secret)) = client else {
        log::warn!("not revoking the replaced Google Drive grant: its OAuth client is unavailable");
        return;
    };
    let secret = Some(client_secret.as_str()).filter(|v| !v.is_empty());
    if let Err(error) =
        oauth::revoke_token(revoke_url, &client_id, secret, &replaced.refresh_token).await
    {
        log::warn!(
            "could not revoke the replaced Google Drive grant: {}",
            error.code()
        );
    }
}

/// List account metadata without sending credentials to the caller or contacting Google.
pub fn accounts() -> Result<Vec<DriveAccount>, AppError> {
    let entries = match fs::read_dir(directory()) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut accounts = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        // One unreadable or malformed file must not hide every other account.
        let record = match load(id) {
            Ok(record) => record,
            Err(_) => {
                log::warn!(
                    "skipping unreadable Google Drive account record code=record_unreadable"
                );
                continue;
            }
        };
        let account = present_account(&record);
        accounts.push(account);
    }
    accounts.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
    Ok(accounts)
}

/// Set a local display label for a connected account.
pub fn rename(id: &str, nickname: &str) -> Result<DriveAccount, AppError> {
    let nickname = nickname.trim();
    if nickname.chars().count() > 100 || nickname.chars().any(char::is_control) {
        return Err(drive_error(
            "gdrive_invalid_nickname",
            "invalid account nickname",
        ));
    }
    let lock = account_lock(id);
    let _held = lock.lock().expect("Drive account lock");
    let _all = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    record.account.nickname = nickname.to_owned();
    save(&record)?;
    Ok(present_account(&record))
}

/// Allow or revoke access to this connection from the paired mobile client.
pub fn set_mobile_access(id: &str, enabled: bool) -> Result<DriveAccount, AppError> {
    let lock = account_lock(id);
    let _held = lock.lock().expect("Drive account lock");
    let _all = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    record.account.mobile_access = enabled;
    save(&record)?;
    Ok(present_account(&record))
}

/// Record that an API call was refused for insufficient permission.
///
/// The grant may have been narrowed by the user at Google, or the build may now
/// declare a scope the account never granted. Marking the account stale is a
/// hint: reads keep working for whatever the grant still covers.
pub fn report_insufficient_scopes(id: &str) -> Result<DriveAccount, AppError> {
    let lock = account_lock(id);
    let _held = lock.lock().expect("Drive account lock");
    let _all = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    record.account.scope_stale = true;
    save(&record)?;
    Ok(present_account(&record))
}

/// Verify that a paired device is allowed to use the account.
pub fn require_mobile_access(id: &str) -> Result<(), AppError> {
    if load(id).is_ok_and(|record| record.account.mobile_access) {
        Ok(())
    } else {
        Err(drive_error(
            "gdrive_mobile_access",
            "enable mobile access for this account on the paired desktop",
        ))
    }
}

/// Revoke the grant at Google and remove the local record.
///
/// Revocation is best effort: a network failure must not leave the user unable
/// to disconnect. The keychain entry and the record are removed either way.
pub async fn disconnect(id: &str) -> Result<(), AppError> {
    let record = load(id)?;
    let store = token_store();
    if let Some(refresh_token) = store.get(id)? {
        if let Ok(provider) = provider_for(
            Some(record.client_id.as_str()).filter(|v| !v.is_empty()),
            Some(record.client_secret.as_str()).filter(|v| !v.is_empty()),
        ) {
            let _ = oauth::revoke_token(
                REVOKE_URL,
                &provider.client_id,
                provider.client_secret.as_deref(),
                &refresh_token,
            )
            .await;
        }
    } else if !record.refresh_token.is_empty() {
        let _ = oauth::revoke_token(
            REVOKE_URL,
            record.client_id.as_str(),
            Some(record.client_secret.as_str()),
            &record.refresh_token,
        )
        .await;
    }
    let _lock = ACCOUNTS.lock().expect("Drive account lock");
    store.delete(id)?;
    fs::remove_file(account_path(id)?)?;
    forget_token(record.session);
    Ok(())
}

fn forget_token(session: Uuid) {
    TOKENS.lock().expect("Drive token lock").remove(&session);
    EXPIRED.lock().expect("Drive status lock").remove(&session);
}

/// The built-in Google client, injected at build time.
///
/// Credentials are never in the repository: `AGENTERO_GDRIVE_CLIENT_ID` /
/// `AGENTERO_GDRIVE_CLIENT_SECRET` are baked in when present, and the same names
/// may be set at run time for local debugging (the env var wins).
pub fn builtin_client() -> Option<(String, String)> {
    let read = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    let id = read("AGENTERO_GDRIVE_CLIENT_ID")
        .or_else(|| option_env!("AGENTERO_GDRIVE_CLIENT_ID").map(str::to_owned))?;
    let secret = read("AGENTERO_GDRIVE_CLIENT_SECRET")
        .or_else(|| option_env!("AGENTERO_GDRIVE_CLIENT_SECRET").map(str::to_owned))?;
    Some((id.trim().to_owned(), secret.trim().to_owned()))
}

/// True when this build ships a built-in Google client.
pub fn has_builtin_client() -> bool {
    builtin_client().is_some()
}

/// Provider for the built-in client or a user-supplied one.
///
/// A user-supplied client must look like a Google desktop client id; that check
/// is the same one the old credentials form performed.
/// Public form of {@link provider_for} for the host, which must validate the
/// client before it opens a browser (a bad client should fail in the app).
pub fn provider_for_connect(
    client_id: Option<&str>,
    client_secret: Option<&str>,
) -> Result<OAuthProvider, AppError> {
    provider_for(client_id, client_secret)
}

fn provider_for(
    client_id: Option<&str>,
    client_secret: Option<&str>,
) -> Result<OAuthProvider, AppError> {
    let (id, secret) = match (client_id, client_secret) {
        (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.trim().is_empty() => {
            (id.trim().to_owned(), secret.trim().to_owned())
        }
        (Some(id), _) if !id.trim().is_empty() => {
            return Err(drive_error(
                "gdrive_invalid_client",
                "provide both a Google OAuth client id and secret",
            ))
        }
        _ => builtin_client().ok_or_else(|| {
            drive_error(
                "gdrive_no_builtin_client",
                "this build has no built-in Google client; use your own OAuth client",
            )
        })?,
    };
    if !id.ends_with(".apps.googleusercontent.com")
        || id.len() > 256
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(drive_error(
            "gdrive_invalid_client",
            "provide a Google desktop OAuth client id",
        ));
    }
    if secret.is_empty() || secret.len() > 256 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(drive_error(
            "gdrive_invalid_client",
            "provide a Google desktop OAuth client secret",
        ));
    }
    Ok(OAuthProvider {
        authorize_url: AUTH_URL.to_owned(),
        token_url: TOKEN_URL.to_owned(),
        client_id: id,
        client_secret: Some(secret),
        scopes: SCOPES.iter().map(|s| (*s).to_owned()).collect(),
        extra_authorize_params: vec![
            ("access_type".into(), "offline".into()),
            ("prompt".into(), "consent".into()),
        ],
        identity_url: Some(IDENTITY_URL.to_owned()),
        identity_label_path: Some("email".into()),
        identity_id_path: Some("sub".into()),
    })
}

fn token_store() -> KeychainTokenStore {
    KeychainTokenStore::new(KEYCHAIN_SERVICE)
}

fn client() -> Result<Client, AppError> {
    crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|_| network_error())
}

/// Remember an access token with an absolute expiry (already skewed).
fn remember_token_at(session: Uuid, token: String, expires_at: i64) {
    let now = chrono::Utc::now().timestamp();
    let remaining = (expires_at - now).max(0) as u64;
    TOKENS.lock().expect("Drive token lock").insert(
        session,
        CachedToken {
            token,
            expires: Instant::now() + Duration::from_secs(remaining),
        },
    );
}

async fn check(response: Response) -> Result<Response, AppError> {
    let status = response.status();
    match status {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(auth_error()),
        StatusCode::FORBIDDEN => Err(drive_error(
            "gdrive_forbidden",
            "Google Drive denied access",
        )),
        StatusCode::NOT_FOUND => Err(drive_error(
            "gdrive_not_found",
            "Google Drive file was not found",
        )),
        StatusCode::TOO_MANY_REQUESTS => Err(drive_error(
            "gdrive_rate_limit",
            "Google Drive rate limit reached",
        )),
        _ => Err(drive_error(
            "gdrive_response",
            "Google Drive could not complete the request",
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
}

#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DrivePage {
    pub files: Vec<DriveFile>,
    pub next_page_token: Option<String>,
}

/// Where the browser starts while no folder is open. Folders and searches
/// reach every drive the account can see, whichever entry they started from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DriveScope {
    /// The account's own My Drive, from its root folder.
    #[default]
    MyDrive,
    /// Files and folders other people shared with the account.
    SharedWithMe,
    /// The shared drives the account belongs to, listed as folders.
    SharedDrives,
}

/// One `drives.list` page.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedDrivePage {
    #[serde(default)]
    drives: Vec<SharedDrive>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct SharedDrive {
    id: String,
    name: String,
}

impl From<SharedDrivePage> for DrivePage {
    /// A shared drive's ID is also the ID of its root folder, so the browser
    /// opens it like any other folder.
    fn from(page: SharedDrivePage) -> Self {
        Self {
            files: page
                .drives
                .into_iter()
                .map(|drive| DriveFile {
                    id: drive.id,
                    name: drive.name,
                    mime_type: FOLDER_MIME.to_owned(),
                })
                .collect(),
            next_page_token: page.next_page_token,
        }
    }
}

/// What one browse or search request asks Drive for.
#[derive(Debug, PartialEq, Eq)]
enum ListPlan {
    /// `files.list`. `operation` and `kind` are the log categories.
    Files {
        query: String,
        corpora: &'static str,
        operation: &'static str,
        kind: &'static str,
    },
    /// `drives.list`: the shared drives themselves.
    Drives,
}

/// Explicitly selected Google Drive account and authenticated REST client.
pub struct DriveClient {
    id: String,
    http: Client,
}

impl DriveClient {
    /// Construct a client for one saved account. Does not do network I/O.
    pub fn for_account(id: &str) -> Result<Self, AppError> {
        load(id)?;
        Ok(Self {
            id: id.into(),
            http: client()?,
        })
    }

    /// Return a valid access token for a fixed Google Drive API endpoint.
    ///
    /// Refreshing is the host's job: the refresh token is read from the OS
    /// keychain and never leaves this module.
    pub async fn token(&self) -> Result<String, AppError> {
        let store = token_store();
        access_token(&self.id, &store, &|record| {
            provider_for(
                Some(record.client_id.as_str()).filter(|v| !v.is_empty()),
                Some(record.client_secret.as_str()).filter(|v| !v.is_empty()),
            )
        })
        .await
    }
}

type ProviderFor<'a> = dyn Fn(&AccountRecord) -> Result<OAuthProvider, AppError> + Sync + 'a;

/// Cached access token, or exactly one refresh per account at a time.
///
/// The per-account async lock is held from the cache check until the refresh
/// result is persisted, so a second caller waits and then reads the first
/// caller's token instead of spending the (possibly already rotated) refresh
/// token again.
async fn access_token(
    id: &str,
    store: &dyn TokenStore,
    provider_for: &ProviderFor<'_>,
) -> Result<String, AppError> {
    let early = load(id)?;
    if early.expired_reason.is_some() {
        return Err(auth_error());
    }
    if let Some(token) = cached_token(early.session) {
        return Ok(token);
    }
    let lock = refresh_lock(id);
    let _refreshing = lock.lock().await;
    // Re-read after waiting: the previous holder may have refreshed, marked the
    // grant rejected, or the account may have been disconnected or reconnected.
    let record = load(id)?;
    if record.expired_reason.is_some() {
        return Err(auth_error());
    }
    if let Some(token) = cached_token(record.session) {
        return Ok(token);
    }
    let provider = provider_for(&record)?;
    let refresh_token = match store.get(id)? {
        Some(value) => value,
        // A record written before the keychain existed still carries the
        // token inline; adopt it once so the user does not have to reconnect.
        None if !record.refresh_token.is_empty() => {
            migrate_inline_token(id, store, record.session)?
        }
        None => return Err(auth_error()),
    };
    let answer = oauth::refresh_access_token(&provider, &refresh_token).await;
    {
        let _all = ACCOUNTS.lock().expect("Drive account lock");
        let mut latest = load(id)?;
        if latest.session != record.session {
            return Err(auth_error());
        }
        match answer {
            Ok(refreshed) => {
                // A rotated refresh token replaces the stored one.
                if let Some(rotated) = refreshed.refresh_token.as_deref() {
                    store.put(id, rotated)?;
                }
                if let Some(scope) = refreshed.granted_scope.as_ref() {
                    if !scope.is_empty() {
                        latest.scopes = scope.clone();
                    }
                }
                latest.expires_at = refreshed.expires_at;
                // A successful refresh clears a transient expiry marker.
                latest.expired_reason = None;
                save(&latest)?;
                EXPIRED
                    .lock()
                    .expect("Drive status lock")
                    .remove(&record.session);
                remember_token_at(
                    record.session,
                    refreshed.access_token.clone(),
                    refreshed.expires_at,
                );
                Ok(refreshed.access_token)
            }
            Err(failure) => {
                match failure.failure {
                    // The grant itself is gone: persist it, so no later call
                    // spends the dead token again.
                    oauth::RefreshFailure::GrantRejected => {
                        latest.expired_reason = Some(DriveExpiredReason::GrantRejected);
                        save(&latest)?;
                        EXPIRED
                            .lock()
                            .expect("Drive status lock")
                            .insert(record.session, DriveExpiredReason::GrantRejected);
                    }
                    // The client was refused (a misconfigured or disabled
                    // built-in client fails every account at once). A fixed
                    // client or build recovers them, so the account shows
                    // expired for this run only and is not marked dead on disk.
                    oauth::RefreshFailure::ClientRejected => {
                        EXPIRED
                            .lock()
                            .expect("Drive status lock")
                            .insert(record.session, DriveExpiredReason::ClientRejected);
                    }
                    // Network, 5xx, rate limit: keep the token and retry.
                    oauth::RefreshFailure::Transient => {}
                }
                Err(failure.error)
            }
        }
    }
}

/// Move a refresh token written inline by an older build into the token store.
///
/// Runs under `ACCOUNTS`, the lock `disconnect` holds while it deletes the
/// keychain entry and the record, so a concurrent disconnect cannot be undone by
/// writing the account back. `session` pins the connection the caller loaded:
/// a reconnect in between leaves the newer account alone.
fn migrate_inline_token(
    id: &str,
    store: &dyn TokenStore,
    session: Uuid,
) -> Result<String, AppError> {
    let _all = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    if record.session != session {
        return Err(auth_error());
    }
    if let Some(existing) = store.get(id)? {
        return Ok(existing);
    }
    if record.refresh_token.is_empty() {
        return Err(auth_error());
    }
    let refresh_token = std::mem::take(&mut record.refresh_token);
    store.put(id, &refresh_token)?;
    save(&record)?;
    Ok(refresh_token)
}

impl DriveClient {
    /// Browse a folder, one of the start entries (`scope`, used only while no
    /// folder is open), or search filenames. A search covers every file the
    /// account can see: My Drive, files shared with it and shared drives.
    pub async fn list(
        &self,
        folder: Option<&str>,
        search: Option<&str>,
        page: Option<&str>,
        scope: DriveScope,
    ) -> Result<DrivePage, AppError> {
        let plan = list_plan(folder, search, scope)?;
        if page.is_some_and(|value| value.len() > 4096) {
            return Err(drive_error(
                "gdrive_invalid_input",
                "invalid Google Drive page token",
            ));
        }
        let (url, params) = list_request(&plan, page);
        let response = self
            .http
            .get(url)
            .query(&params)
            .bearer_auth(self.token().await?)
            .send()
            .await
            .map_err(|_| network_error())?;
        let response = check(response).await?;
        let page: DrivePage = match plan {
            ListPlan::Drives => response
                .json::<SharedDrivePage>()
                .await
                .map_err(|_| response_error())?
                .into(),
            ListPlan::Files { .. } => response.json().await.map_err(|_| response_error())?,
        };
        // Success needs a trace too, or an empty result cannot be told apart
        // from a page the UI failed to show. Counts and categories only: never
        // the search text, names, ids, the account or the page token.
        log::info!(
            target: "agentero::google_drive",
            "{}",
            list_summary(&plan, &page)
        );
        Ok(page)
    }

    /// Read minimal file metadata by ID.
    pub async fn file(&self, id: &str) -> Result<DriveFile, AppError> {
        let response = self
            .http
            .get(file_url(id)?)
            .query(&[
                ("fields", "id,name,mimeType"),
                ("supportsAllDrives", "true"),
            ])
            .bearer_auth(self.token().await?)
            .send()
            .await
            .map_err(|_| network_error())?;
        check(response)
            .await?
            .json()
            .await
            .map_err(|_| response_error())
    }

    /// Stream ordinary file content to a caller-owned temporary file with a size cap.
    pub async fn download(
        &self,
        file: &DriveFile,
        output: &mut (impl AsyncWrite + Unpin),
    ) -> Result<(), AppError> {
        if file.mime_type.starts_with("application/vnd.google-apps.") {
            return Err(drive_error(
                "gdrive_unsupported",
                "this kind of Google Drive item cannot be downloaded",
            ));
        }
        let response = self
            .http
            .get(file_url(&file.id)?)
            .query(&[("alt", "media"), ("supportsAllDrives", "true")])
            .bearer_auth(self.token().await?)
            .send()
            .await
            .map_err(|_| network_error())?;
        let mut response = check(response).await?;
        let too_large = || {
            drive_error(
                "gdrive_too_large",
                "Google Drive download exceeds the 512 MiB limit",
            )
        };
        if response
            .content_length()
            .is_some_and(|bytes| bytes > MAX_DOWNLOAD_BYTES)
        {
            return Err(too_large());
        }
        let mut written = 0;
        while let Some(chunk) = response.chunk().await.map_err(|_| network_error())? {
            written += chunk.len() as u64;
            if written > MAX_DOWNLOAD_BYTES {
                return Err(too_large());
            }
            output.write_all(&chunk).await?;
        }
        output.flush().await?;
        Ok(())
    }
}

/// One log line for a listed page: the operation (`list` or `search`), the
/// query category (`root`, `shared_with_me`, `shared_drives`, `folder` or
/// `search`), how many entries came back and whether more pages follow.
/// Nothing the user typed or Drive returned.
fn list_summary(plan: &ListPlan, page: &DrivePage) -> String {
    let (operation, kind) = match plan {
        ListPlan::Files {
            operation, kind, ..
        } => (*operation, *kind),
        ListPlan::Drives => ("list", "shared_drives"),
    };
    format!(
        "Drive {operation} ok: query={kind} files={} has_next_page={}",
        page.files.len(),
        page.next_page_token.is_some()
    )
}

/// Decide what to ask Drive for. An open folder wins over `scope`; a search
/// inside a folder stays in it, any other search covers all visible files.
fn list_plan(
    folder: Option<&str>,
    search: Option<&str>,
    scope: DriveScope,
) -> Result<ListPlan, AppError> {
    let invalid = || {
        drive_error(
            "gdrive_invalid_input",
            "invalid Google Drive search or file ID",
        )
    };
    let search = search.map(str::trim).filter(|text| !text.is_empty());
    if folder.is_some_and(|folder| !id_is_valid(folder)) {
        return Err(invalid());
    }
    let mut query = "trashed = false".to_owned();
    if let Some(folder) = folder {
        query.push_str(&format!(" and '{folder}' in parents"));
    }
    if let Some(search) = search {
        if search.len() > 512 || search.chars().any(char::is_control) {
            return Err(invalid());
        }
        let escaped = search.replace('\\', "\\\\").replace('\'', "\\'");
        query.push_str(&format!(" and name contains '{escaped}'"));
        return Ok(ListPlan::Files {
            query,
            corpora: "allDrives",
            operation: "search",
            kind: if folder.is_some() { "folder" } else { "search" },
        });
    }
    if folder.is_some() {
        // A folder may live in a shared drive; `allDrives` reaches it.
        return Ok(ListPlan::Files {
            query,
            corpora: "allDrives",
            operation: "list",
            kind: "folder",
        });
    }
    Ok(match scope {
        DriveScope::MyDrive => ListPlan::Files {
            query: format!("{query} and 'root' in parents"),
            corpora: "user",
            operation: "list",
            kind: "root",
        },
        DriveScope::SharedWithMe => ListPlan::Files {
            query: format!("{query} and sharedWithMe = true"),
            corpora: "user",
            operation: "list",
            kind: "shared_with_me",
        },
        DriveScope::SharedDrives => ListPlan::Drives,
    })
}

/// URL and query parameters for `plan`. Every `files.list` request opts in
/// to shared drives; without both flags Drive leaves their items out.
fn list_request(plan: &ListPlan, page: Option<&str>) -> (String, Vec<(&'static str, String)>) {
    let (url, mut params) = match plan {
        ListPlan::Files { query, corpora, .. } => (
            format!("{DRIVE_API}/files"),
            vec![
                ("q", query.clone()),
                ("fields", "files(id,name,mimeType),nextPageToken".to_owned()),
                ("pageSize", "50".to_owned()),
                ("orderBy", "folder,name_natural".to_owned()),
                ("corpora", (*corpora).to_owned()),
                ("supportsAllDrives", "true".to_owned()),
                ("includeItemsFromAllDrives", "true".to_owned()),
            ],
        ),
        ListPlan::Drives => (
            format!("{DRIVE_API}/drives"),
            vec![
                ("fields", "drives(id,name),nextPageToken".to_owned()),
                ("pageSize", "100".to_owned()),
            ],
        ),
    };
    if let Some(page) = page {
        params.push(("pageToken", page.to_owned()));
    }
    (url, params)
}

fn file_url(id: &str) -> Result<String, AppError> {
    if !id_is_valid(id) {
        return Err(drive_error(
            "gdrive_invalid_input",
            "invalid Google Drive file ID",
        ));
    }
    Ok(format!("{DRIVE_API}/files/{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Point config at a temp dir so account files never touch the real profile.
    struct IsolatedConfig {
        _root: tempfile::TempDir,
        previous: Option<String>,
    }

    impl IsolatedConfig {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let previous = std::env::var("XDG_CONFIG_HOME").ok();
            // SAFETY: tests that touch the env are serialized by `serial()`.
            unsafe { std::env::set_var("XDG_CONFIG_HOME", root.path()) };
            Self {
                _root: root,
                previous,
            }
        }
    }

    impl Drop for IsolatedConfig {
        fn drop(&mut self) {
            unsafe {
                match self.previous.take() {
                    Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
                    None => std::env::remove_var("XDG_CONFIG_HOME"),
                }
            }
        }
    }

    /// One at a time: the config directory is process-global.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn record(id: &str, scopes: &[&str]) -> AccountRecord {
        AccountRecord {
            account: DriveAccount {
                id: id.into(),
                connection_generation: String::new(),
                label: format!("{id}@example.com"),
                status: "connected".into(),
                expired_reason: None,
                nickname: String::new(),
                scope_stale: false,
                mobile_access: false,
            },
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            session: Uuid::new_v4(),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
            expires_at: 0,
            expired_reason: None,
        }
    }

    #[test]
    fn an_account_round_trips_through_disk() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let saved = record("acct-1", SCOPES);
        save(&saved).unwrap();

        let loaded = load("acct-1").unwrap();
        assert_eq!(loaded.account.id, "acct-1");
        assert_eq!(loaded.account.label, "acct-1@example.com");
        assert_eq!(loaded.scopes, saved.scopes);
        // The account file must not be world-readable.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(account_path("acct-1").unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "account file mode {mode:o}");
        }
    }

    #[test]
    fn accounts_lists_every_saved_record_sorted_by_label() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        for id in ["b-account", "a-account"] {
            save(&record(id, SCOPES)).unwrap();
        }
        let listed = accounts().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "a-account");
        assert_eq!(listed[1].id, "b-account");
        // Metadata only: no token field exists on the public struct.
        let json = serde_json::to_value(&listed[0]).unwrap();
        for forbidden in [
            "refreshToken",
            "refresh_token",
            "accessToken",
            "clientSecret",
        ] {
            assert!(json.get(forbidden).is_none(), "leaked {forbidden}");
        }
    }

    #[test]
    fn an_empty_directory_lists_no_accounts() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        assert!(accounts().unwrap().is_empty());
    }

    #[test]
    fn rename_persists_the_nickname_and_keeps_the_label() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&record("acct-2", SCOPES)).unwrap();

        let renamed = rename("acct-2", "  Work drive  ").unwrap();
        assert_eq!(renamed.nickname, "Work drive");
        // The label stays the provider's identity, so the pane can show both.
        assert_eq!(renamed.label, "acct-2@example.com");
        assert_eq!(load("acct-2").unwrap().account.nickname, "Work drive");
    }

    #[test]
    fn mobile_access_defaults_off_and_toggles_per_account() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&record("acct-3", SCOPES)).unwrap();
        save(&record("acct-4", SCOPES)).unwrap();

        // The paired-device gate refuses before the user opts in.
        assert_eq!(
            require_mobile_access("acct-3").unwrap_err().code(),
            "gdrive_mobile_access"
        );

        let enabled = set_mobile_access("acct-3", true).unwrap();
        assert!(enabled.mobile_access);
        assert!(require_mobile_access("acct-3").is_ok());
        // Enabling one account must not enable the other.
        assert!(require_mobile_access("acct-4").is_err());

        let disabled = set_mobile_access("acct-3", false).unwrap();
        assert!(!disabled.mobile_access);
        assert!(require_mobile_access("acct-3").is_err());
    }

    #[test]
    fn reporting_insufficient_scopes_marks_the_account_stale() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&record("acct-5", SCOPES)).unwrap();
        assert!(!present_account(&load("acct-5").unwrap()).scope_stale);

        // A narrow grant is what surfaces the reconnect hint. `report_insufficient`
        // only records the fact; `present_account` derives the flag from the
        // stored grant, so the two must agree.
        save(&record("acct-5b", &["openid"])).unwrap();
        let narrow = report_insufficient_scopes("acct-5b").unwrap();
        assert!(narrow.scope_stale);
    }

    #[test]
    fn a_grant_missing_a_required_scope_is_stale_but_a_new_account_is_not() {
        let full = record("acct-6", SCOPES);
        assert!(!grant_is_stale(&full));
        let read_only = record(
            "acct-7",
            &[
                "openid",
                "https://www.googleapis.com/auth/userinfo.email",
                "https://www.googleapis.com/auth/drive.readonly",
            ],
        );
        assert!(grant_is_stale(&read_only));
        // No recorded scopes at all: never nag a brand-new connection.
        let unknown = record("acct-8", &[]);
        assert!(!grant_is_stale(&unknown));
    }

    #[test]
    fn an_unknown_or_malformed_account_id_is_refused() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        assert!(load("does-not-exist").is_err());
        for bad in ["", "../escape", "a/b", "a\\b", "with space"] {
            assert!(!id_is_valid(bad), "{bad} must be rejected");
            assert!(account_path(bad).is_err(), "{bad} must not resolve a path");
        }
        // A dot is not allowed in an account id (it names a file).
        assert!(!id_is_valid("a-valid_id.1"));
        assert!(id_is_valid("valid-id_1"));
    }

    /// Token endpoint that counts refresh requests and answers slowly, so two
    /// concurrent callers would both reach it without the per-account lock.
    fn counting_token_server() -> (
        String,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (counter, flag) = (hits.clone(), stop.clone());
        std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        counter.fetch_add(1, Ordering::SeqCst);
                        socket.set_nonblocking(false).unwrap();
                        let mut buffer = [0u8; 4096];
                        let _ = socket.read(&mut buffer);
                        std::thread::sleep(Duration::from_millis(200));
                        let body = r#"{"access_token":"fresh-access","expires_in":3600,"refresh_token":"refresh-rotated"}"#;
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = socket.write_all(reply.as_bytes());
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        (format!("http://127.0.0.1:{port}/token"), hits, stop)
    }

    fn mock_provider(token_url: String) -> OAuthProvider {
        OAuthProvider {
            authorize_url: "https://accounts.example.com/auth".into(),
            token_url,
            client_id: "test.apps.exampleusercontent.com".into(),
            client_secret: Some("test-secret".into()),
            scopes: vec!["openid".into()],
            extra_authorize_params: Vec::new(),
            identity_url: None,
            identity_label_path: None,
            identity_id_path: None,
        }
    }

    #[test]
    fn concurrent_callers_share_one_refresh() {
        use std::sync::atomic::Ordering;
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&record("acct-refresh", SCOPES)).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-refresh", "refresh-original").unwrap();
        let (url, hits, stop) = counting_token_server();
        let provider_for: &ProviderFor<'_> = &|_record| Ok(mock_provider(url.clone()));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (first, second) = runtime.block_on(async {
            tokio::join!(
                access_token("acct-refresh", &store, provider_for),
                access_token("acct-refresh", &store, provider_for),
            )
        });
        stop.store(true, Ordering::Relaxed);

        assert_eq!(first.unwrap(), "fresh-access");
        assert_eq!(second.unwrap(), "fresh-access");
        // The second caller waited for the first and reused its token instead
        // of spending the (now rotated) refresh token a second time.
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "exactly one refresh request"
        );
        assert_eq!(
            store.get("acct-refresh").unwrap().as_deref(),
            Some("refresh-rotated")
        );
        assert!(load("acct-refresh").unwrap().expired_reason.is_none());
    }

    #[test]
    fn inline_token_migration_does_not_resurrect_a_disconnected_account() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let mut legacy = record("acct-legacy", SCOPES);
        legacy.refresh_token = "legacy-refresh".into();
        save(&legacy).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();

        // A reconnect replaced the session the caller loaded: leave it alone.
        assert!(migrate_inline_token("acct-legacy", &store, Uuid::new_v4()).is_err());
        assert!(store.get("acct-legacy").unwrap().is_none());
        assert_eq!(load("acct-legacy").unwrap().refresh_token, "legacy-refresh");

        // The matching session migrates once and clears the inline copy.
        assert_eq!(
            migrate_inline_token("acct-legacy", &store, legacy.session).unwrap(),
            "legacy-refresh"
        );
        assert!(load("acct-legacy").unwrap().refresh_token.is_empty());

        // After a disconnect removed the account, nothing is written back.
        store.delete("acct-legacy").unwrap();
        fs::remove_file(account_path("acct-legacy").unwrap()).unwrap();
        assert!(migrate_inline_token("acct-legacy", &store, legacy.session).is_err());
        assert!(!account_path("acct-legacy").unwrap().exists());
        assert!(store.get("acct-legacy").unwrap().is_none());
    }

    const OWN_CLIENT_ID: &str = "own.apps.googleusercontent.com";
    const OWN_CLIENT_SECRET: &str = "own-client-secret-value";
    const INVALID_GRANT: &str = r#"{"error":"invalid_grant","error_description":"Bad Request"}"#;

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn own_client_record(id: &str) -> AccountRecord {
        let mut saved = record(id, SCOPES);
        saved.client_id = OWN_CLIENT_ID.into();
        saved.client_secret = OWN_CLIENT_SECRET.into();
        saved
    }

    /// A user-supplied client whose endpoints all point at `base`.
    fn own_client_provider(base: &str) -> OAuthProvider {
        OAuthProvider {
            authorize_url: format!("{base}/auth"),
            token_url: format!("{base}/token"),
            client_id: OWN_CLIENT_ID.into(),
            client_secret: Some(OWN_CLIENT_SECRET.into()),
            scopes: SCOPES.iter().map(|s| (*s).to_owned()).collect(),
            extra_authorize_params: Vec::new(),
            identity_url: Some(format!("{base}/userinfo")),
            identity_label_path: Some("email".into()),
            identity_id_path: Some("sub".into()),
        }
    }

    type RequestLog = std::sync::Arc<Mutex<Vec<String>>>;

    /// Minimal OAuth provider: `/token` answers with `token_status` and
    /// `token_body`, `/userinfo` with a fixed identity, anything else (the
    /// revocation endpoint) with 200. Every request is logged as "PATH BODY".
    fn oauth_server(
        token_status: u16,
        token_body: &'static str,
    ) -> (
        String,
        RequestLog,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let log: RequestLog = std::sync::Arc::new(Mutex::new(Vec::new()));
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (seen, flag) = (log.clone(), stop.clone());
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let Ok((mut socket, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                socket.set_nonblocking(false).unwrap();
                let mut raw = Vec::new();
                let mut buffer = [0u8; 4096];
                let (head_len, body_len) = loop {
                    let n = socket.read(&mut buffer).unwrap_or(0);
                    if n == 0 {
                        break (raw.len(), 0);
                    }
                    raw.extend_from_slice(&buffer[..n]);
                    if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                        let length = head
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|value| value.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (end + 4, length);
                    }
                };
                while raw.len() < head_len + body_len {
                    let n = socket.read(&mut buffer).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buffer[..n]);
                }
                let text = String::from_utf8_lossy(&raw).into_owned();
                let path = text.split_whitespace().nth(1).unwrap_or("").to_owned();
                let body = text.get(head_len..).unwrap_or("").to_owned();
                seen.lock().unwrap().push(format!("{path} {body}"));
                let (status, reply) = match path.as_str() {
                    "/token" => (token_status, token_body),
                    "/userinfo" => (
                        200,
                        r#"{"email":"someone@example.com","sub":"acct-reconnect"}"#,
                    ),
                    _ => (200, "{}"),
                };
                let reason = if status == 200 { "OK" } else { "Bad Request" };
                let _ = socket.write_all(
                    format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                );
            }
        });
        (format!("http://127.0.0.1:{port}"), log, stop)
    }

    fn requests_to(log: &RequestLog, path: &str) -> Vec<String> {
        let prefix = format!("{path} ");
        log.lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .cloned()
            .collect()
    }

    const OTHER_CLIENT_ID: &str = "other.apps.googleusercontent.com";
    const NEW_TOKENS: &str =
        r#"{"access_token":"access-new","expires_in":3600,"refresh_token":"refresh-new"}"#;

    /// Reconnect `acct-reconnect` on the own client against the mock at `base`.
    fn reconnect(
        base: &str,
        store: &dyn TokenStore,
        persist: &PersistRecord<'_>,
    ) -> Result<DriveAccount, AppError> {
        let pending =
            PendingAuthorization::new(own_client_provider(base), 48123, "/oauth/callback").unwrap();
        block_on(connect_with(
            pending,
            "code",
            Some(OWN_CLIENT_ID),
            Some(OWN_CLIENT_SECRET),
            store,
            &format!("{base}/revoke"),
            persist,
        ))
    }

    #[test]
    fn reconnecting_on_another_client_revokes_the_replaced_grant() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let mut previous = own_client_record("acct-reconnect");
        previous.client_id = OTHER_CLIENT_ID.into();
        previous.account.nickname = "Work".into();
        save(&previous).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);
        let account = reconnect(&base, &store, &save).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(account.id, "acct-reconnect");
        assert_eq!(account.nickname, "Work");
        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-new")
        );
        let saved = load("acct-reconnect").unwrap();
        assert_ne!(saved.session, previous.session);
        assert_eq!(saved.client_id, OWN_CLIENT_ID);
        let revoked = requests_to(&log, "/revoke");
        assert_eq!(revoked.len(), 1, "exactly one revocation: {revoked:?}");
        assert!(revoked[0].contains("token=refresh-old"), "{revoked:?}");
        // Revoked with the client that issued it.
        assert!(revoked[0].contains(OTHER_CLIENT_ID), "{revoked:?}");
        assert!(!revoked[0].contains("refresh-new"), "{revoked:?}");
    }

    /// Google revokes the whole grant of an account on a client, so revoking
    /// the old token here would take the new one with it.
    #[test]
    fn reconnecting_on_the_same_client_revokes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let previous = own_client_record("acct-reconnect");
        save(&previous).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);
        reconnect(&base, &store, &save).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-new")
        );
        assert_ne!(load("acct-reconnect").unwrap().session, previous.session);
        assert!(requests_to(&log, "/revoke").is_empty());
    }

    #[test]
    fn a_failed_record_save_restores_the_keychain_and_revokes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let failing: &PersistRecord<'_> = &|_record| Err(AppError::message("disk full"));
        // A client change, so a successful connect would have revoked.
        let mut previous = own_client_record("acct-reconnect");
        previous.client_id = OTHER_CLIENT_ID.into();
        save(&previous).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);
        assert!(reconnect(&base, &store, failing).is_err());
        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-old")
        );
        assert_eq!(load("acct-reconnect").unwrap().session, previous.session);

        // Nothing stored before: the new token does not stay behind either.
        store.delete("acct-reconnect").unwrap();
        assert!(reconnect(&base, &store, failing).is_err());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(store.get("acct-reconnect").unwrap().is_none());
        assert!(requests_to(&log, "/revoke").is_empty());
    }

    #[test]
    fn reconnecting_over_an_unreadable_account_file_repairs_it() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        fs::create_dir_all(directory()).unwrap();
        fs::write(
            account_path("acct-reconnect").unwrap(),
            br#"{"account":"oops"}"#,
        )
        .unwrap();
        assert!(accounts().unwrap().is_empty());
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);
        let account = reconnect(&base, &store, &save).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(account.label, "someone@example.com");
        assert_eq!(
            load("acct-reconnect").unwrap().account.label,
            "someone@example.com"
        );
        assert_eq!(accounts().unwrap().len(), 1);
        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-new")
        );
        // Nothing to compare the old token's client against: never revoked.
        assert!(requests_to(&log, "/revoke").is_empty());
    }

    #[test]
    fn an_unreadable_account_file_reports_a_fixed_message() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        fs::create_dir_all(directory()).unwrap();
        let raw = format!(
            r#"{{"account":{{"id":"acct-leak","label":"l","status":"connected","nickname":""}},"session":"{}","scopes":"leaky-value"}}"#,
            Uuid::new_v4()
        );
        fs::write(account_path("acct-leak").unwrap(), raw).unwrap();
        let error = load("acct-leak").err().expect("unreadable");
        assert_eq!(error.code(), "gdrive_account_corrupt");
        assert!(!error.to_string().contains("leaky"), "{error}");
    }

    #[test]
    fn a_refused_client_expires_the_account_for_this_run_only() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        // Pin the built-in client to the record's, so a build that bakes in
        // another one does not report a client change instead.
        let _builtin = BuiltinClient::set(OWN_CLIENT_ID);
        save(&own_client_record("acct-client")).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-client", "refresh-live").unwrap();
        let (base, log, stop) = oauth_server(
            400,
            r#"{"error":"invalid_client","error_description":"Bad Request"}"#,
        );
        let provider_for: &ProviderFor<'_> = &|_record| Ok(own_client_provider(&base));

        assert!(block_on(access_token("acct-client", &store, provider_for)).is_err());
        assert!(block_on(access_token("acct-client", &store, provider_for)).is_err());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        let saved = load("acct-client").unwrap();
        // Not marked dead on disk: a fixed client recovers it.
        assert!(saved.expired_reason.is_none());
        assert_eq!(requests_to(&log, "/token").len(), 2);
        assert_eq!(present_account(&saved).status, "expired");
        // Not a reconnect request: the pane points at the client instead.
        assert_eq!(
            present_account(&saved).expired_reason,
            Some(DriveExpiredReason::ClientRejected)
        );
        assert_eq!(
            store.get("acct-client").unwrap().as_deref(),
            Some("refresh-live")
        );
        forget_token(saved.session);
    }

    #[test]
    fn account_files_of_every_shape_parse_as_expected() {
        let session = Uuid::new_v4();
        let file = |account: serde_json::Value, extra: serde_json::Value| {
            let mut value = serde_json::json!({
                "account": account,
                "client_id": "",
                "client_secret": "",
                "refresh_token": "inline",
                "session": session,
            });
            let object = value.as_object_mut().unwrap();
            for (key, field) in extra.as_object().unwrap() {
                object.insert(key.clone(), field.clone());
            }
            serde_json::to_vec(&value).unwrap()
        };
        use serde_json::json;

        // label and email both present: label wins and email is not written back.
        let both = parse_record(&file(
            json!({"id": "a", "label": "new@example.com", "email": "old@example.com",
                   "status": "connected", "nickname": ""}),
            json!({}),
        ))
        .unwrap();
        assert_eq!(both.account.label, "new@example.com");
        let written = serde_json::to_value(&both).unwrap();
        assert_eq!(written["account"]["label"], "new@example.com");
        assert!(written["account"].get("email").is_none());

        // Only status missing.
        let no_status = parse_record(&file(
            json!({"id": "a", "label": "x@example.com", "nickname": ""}),
            json!({}),
        ))
        .unwrap();
        assert_eq!(no_status.account.status, "connected");
        assert!(no_status.expired_reason.is_none());

        // needsReconnect missing.
        let no_flag = parse_record(&file(
            json!({"id": "a", "email": "x@example.com", "nickname": ""}),
            json!({}),
        ))
        .unwrap();
        assert_eq!(no_flag.account.label, "x@example.com");
        assert!(no_flag.expired_reason.is_none());

        // needsReconnect true never replaces a reason already recorded.
        let kept = parse_record(&file(
            json!({"id": "a", "email": "x@example.com", "nickname": "", "needsReconnect": true}),
            json!({"expired_reason": "clientChanged"}),
        ))
        .unwrap();
        assert_eq!(kept.expired_reason, Some(DriveExpiredReason::ClientChanged));

        // A file without a session is unreadable, not keyed by the nil UUID.
        let mut no_session: serde_json::Value = serde_json::from_slice(&file(
            json!({"id": "a", "label": "x@example.com", "nickname": ""}),
            json!({}),
        ))
        .unwrap();
        no_session.as_object_mut().unwrap().remove("session");
        assert!(parse_record(&serde_json::to_vec(&no_session).unwrap()).is_err());

        // The current shape comes back unchanged.
        let mut current = own_client_record("acct-current");
        current.account.nickname = "Work".into();
        current.account.mobile_access = true;
        current.expired_reason = Some(DriveExpiredReason::GrantRejected);
        current.expires_at = 42;
        let original = serde_json::to_value(&current).unwrap();
        let reparsed = parse_record(&serde_json::to_vec(&original).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&reparsed).unwrap(), original);
    }

    #[test]
    fn a_reason_derived_from_a_legacy_flag_survives_a_rename() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        fs::create_dir_all(directory()).unwrap();
        let legacy = format!(
            r#"{{"account":{{"id":"acct-stale","email":"stale@example.com","nickname":"","needsReconnect":true}},"client_id":"","client_secret":"","refresh_token":"refresh-refused","session":"{}"}}"#,
            Uuid::new_v4()
        );
        fs::write(account_path("acct-stale").unwrap(), legacy).unwrap();
        rename("acct-stale", "Work").unwrap();

        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(account_path("acct-stale").unwrap()).unwrap())
                .unwrap();
        assert_eq!(raw["expired_reason"], "grantRejected");
        assert!(raw["account"].get("needsReconnect").is_none());
        let reloaded = load("acct-stale").unwrap();
        assert_eq!(
            reloaded.expired_reason,
            Some(DriveExpiredReason::GrantRejected)
        );
        assert_eq!(reloaded.account.nickname, "Work");
    }

    #[test]
    fn a_failed_code_exchange_keeps_the_old_token_unrevoked() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let previous = own_client_record("acct-reconnect");
        save(&previous).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(400, INVALID_GRANT);
        let pending =
            PendingAuthorization::new(own_client_provider(&base), 48123, "/oauth/callback")
                .unwrap();
        let outcome = block_on(connect_with(
            pending,
            "code",
            Some(OWN_CLIENT_ID),
            Some(OWN_CLIENT_SECRET),
            &store,
            &format!("{base}/revoke"),
            &save,
        ));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert!(outcome.is_err());
        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-old")
        );
        assert_eq!(load("acct-reconnect").unwrap().session, previous.session);
        assert!(requests_to(&log, "/revoke").is_empty());
    }

    const BUILTIN_ID: &str = "builtin.apps.googleusercontent.com";

    /// Sets the run-time built-in client for one test (callers hold `SERIAL`).
    struct BuiltinClient {
        previous: [(&'static str, Option<String>); 2],
    }

    impl BuiltinClient {
        fn set(id: &str) -> Self {
            let names = ["AGENTERO_GDRIVE_CLIENT_ID", "AGENTERO_GDRIVE_CLIENT_SECRET"];
            let previous = names.map(|name| (name, std::env::var(name).ok()));
            // SAFETY: tests that touch the env are serialized by `SERIAL`.
            unsafe {
                std::env::set_var(names[0], id);
                std::env::set_var(names[1], "builtin-test-value");
            }
            Self { previous }
        }
    }

    impl Drop for BuiltinClient {
        fn drop(&mut self) {
            for (name, value) in self.previous.iter_mut() {
                unsafe {
                    match value.take() {
                        Some(value) => std::env::set_var(name, value),
                        None => std::env::remove_var(name),
                    }
                }
            }
        }
    }

    /// Reconnect `acct-reconnect` over `previous_client` ("" = built-in) with
    /// `client_id` (None = built-in); returns the revocation requests.
    fn reconnect_across(previous_client: &str, client_id: Option<&str>) -> Vec<String> {
        let mut previous = own_client_record("acct-reconnect");
        previous.client_id = previous_client.into();
        save(&previous).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-reconnect", "refresh-old").unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);
        let pending =
            PendingAuthorization::new(own_client_provider(&base), 48123, "/oauth/callback")
                .unwrap();
        block_on(connect_with(
            pending,
            "code",
            client_id,
            client_id.map(|_| OWN_CLIENT_SECRET),
            &store,
            &format!("{base}/revoke"),
            &save,
        ))
        .unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            store.get("acct-reconnect").unwrap().as_deref(),
            Some("refresh-new")
        );
        requests_to(&log, "/revoke")
    }

    #[test]
    fn reconnecting_from_the_builtin_to_an_own_client_revokes_the_builtin_grant() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let _builtin = BuiltinClient::set(BUILTIN_ID);
        let revoked = reconnect_across("", Some(OWN_CLIENT_ID));
        assert_eq!(revoked.len(), 1, "{revoked:?}");
        assert!(revoked[0].contains("token=refresh-old"), "{revoked:?}");
        assert!(revoked[0].contains(BUILTIN_ID), "{revoked:?}");
    }

    #[test]
    fn reconnecting_from_an_own_client_to_the_builtin_revokes_the_own_grant() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let _builtin = BuiltinClient::set(BUILTIN_ID);
        let revoked = reconnect_across(OWN_CLIENT_ID, None);
        assert_eq!(revoked.len(), 1, "{revoked:?}");
        assert!(revoked[0].contains("token=refresh-old"), "{revoked:?}");
        assert!(revoked[0].contains(OWN_CLIENT_ID), "{revoked:?}");
    }

    /// An own client that carries the built-in id is the same client: revoking
    /// would take the grant just issued with it.
    #[test]
    fn an_own_client_with_the_builtin_id_revokes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let _builtin = BuiltinClient::set(OWN_CLIENT_ID);
        assert!(reconnect_across("", Some(OWN_CLIENT_ID)).is_empty());
        assert!(reconnect_across(OWN_CLIENT_ID, None).is_empty());
    }

    /// A legacy record without a client id used the built-in client.
    #[test]
    fn a_legacy_record_reconnected_on_the_builtin_revokes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let _builtin = BuiltinClient::set(BUILTIN_ID);
        assert!(reconnect_across("", None).is_empty());
    }

    /// Keychain whose writes fail after the first: the restore after a failed
    /// record save cannot put the old token back.
    #[derive(Default)]
    struct FailingRestoreStore {
        inner: crate::features::oauth::MemoryTokenStore,
        puts: std::sync::atomic::AtomicUsize,
    }

    impl TokenStore for FailingRestoreStore {
        fn put(&self, account: &str, refresh_token: &str) -> Result<(), AppError> {
            if self.puts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 {
                return Err(AppError::message("keychain locked"));
            }
            self.inner.put(account, refresh_token)
        }
        fn get(&self, account: &str) -> Result<Option<String>, AppError> {
            self.inner.get(account)
        }
        fn delete(&self, _account: &str) -> Result<(), AppError> {
            Err(AppError::message("keychain locked"))
        }
    }

    #[test]
    fn a_failed_keychain_restore_still_returns_the_save_error_and_revokes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let failing: &PersistRecord<'_> = &|_record| Err(AppError::message("disk full"));
        // A client change, so a successful connect would have revoked.
        let mut previous = own_client_record("acct-reconnect");
        previous.client_id = OTHER_CLIENT_ID.into();
        save(&previous).unwrap();
        let (base, log, stop) = oauth_server(200, NEW_TOKENS);

        // An old token to put back: the second put fails.
        let store = FailingRestoreStore::default();
        store.inner.put("acct-reconnect", "refresh-old").unwrap();
        let error = reconnect(&base, &store, failing).expect_err("save fails");
        assert_eq!(error.to_string(), "disk full");

        // Nothing to put back: the delete fails.
        let store = FailingRestoreStore::default();
        let error = reconnect(&base, &store, failing).expect_err("save fails");
        assert_eq!(error.to_string(), "disk full");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(load("acct-reconnect").unwrap().session, previous.session);
        assert!(requests_to(&log, "/revoke").is_empty());
    }

    #[test]
    fn a_refused_client_during_the_code_exchange_is_not_a_reconnect_request() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        let store = crate::features::oauth::MemoryTokenStore::default();
        for body in [
            r#"{"error":"invalid_client","error_description":"Bad Request"}"#,
            r#"{"error":"unauthorized_client","error_description":"Bad Request"}"#,
        ] {
            let (base, log, stop) = oauth_server(400, body);
            let error = reconnect(&base, &store, &save).expect_err("refused");
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(error.code(), "oauth_client_rejected");
            assert!(requests_to(&log, "/revoke").is_empty());
        }
        let (base, _log, stop) = oauth_server(400, INVALID_GRANT);
        let error = reconnect(&base, &store, &save).expect_err("refused");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(error.code(), "oauth_reconnect");
        assert!(store.get("acct-reconnect").unwrap().is_none());
    }

    #[test]
    fn a_rejected_refresh_marks_the_account_for_reconnect_without_retrying() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&own_client_record("acct-grant")).unwrap();
        let store = crate::features::oauth::MemoryTokenStore::default();
        store.put("acct-grant", "refresh-dead").unwrap();
        let (base, log, stop) = oauth_server(400, INVALID_GRANT);
        let provider_for: &ProviderFor<'_> = &|_record| Ok(own_client_provider(&base));

        let first = block_on(access_token("acct-grant", &store, provider_for));
        let second = block_on(access_token("acct-grant", &store, provider_for));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);

        assert!(first.is_err());
        assert_eq!(second.unwrap_err().code(), "gdrive_reconnect");
        let saved = load("acct-grant").unwrap();
        assert_eq!(
            saved.expired_reason,
            Some(DriveExpiredReason::GrantRejected)
        );
        assert_eq!(present_account(&saved).status, "expired");
        // The rejection is remembered: the second call never reaches Google.
        assert_eq!(requests_to(&log, "/token").len(), 1);
        // The token is kept so a reconnect can still revoke it.
        assert_eq!(
            store.get("acct-grant").unwrap().as_deref(),
            Some("refresh-dead")
        );
    }

    #[test]
    fn an_account_file_from_the_previous_build_loads_and_migrates() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        fs::create_dir_all(directory()).unwrap();
        let session = Uuid::new_v4();
        // Exactly the shape the previous release wrote.
        let legacy = format!(
            r#"{{"account":{{"id":"acct-old","email":"old@example.com","nickname":"Work","needsReconnect":false,"mobileAccess":true}},"client_id":"","client_secret":"","refresh_token":"legacy-inline-refresh","session":"{session}"}}"#
        );
        fs::write(account_path("acct-old").unwrap(), legacy).unwrap();

        let loaded = load("acct-old").unwrap();
        assert_eq!(loaded.account.label, "old@example.com");
        assert_eq!(loaded.account.nickname, "Work");
        assert!(loaded.account.mobile_access);
        assert_eq!(loaded.session, session);
        assert_eq!(loaded.refresh_token, "legacy-inline-refresh");
        assert!(loaded.expired_reason.is_none());
        assert!(loaded.scopes.is_empty());
        let shown = present_account(&loaded);
        assert_eq!(shown.label, "old@example.com");
        assert!(!shown.scope_stale);
        assert_eq!(accounts().unwrap().len(), 1);

        let store = crate::features::oauth::MemoryTokenStore::default();
        assert_eq!(
            migrate_inline_token("acct-old", &store, session).unwrap(),
            "legacy-inline-refresh"
        );
        assert_eq!(
            store.get("acct-old").unwrap().as_deref(),
            Some("legacy-inline-refresh")
        );
        // Saved back in the current shape, without the inline token.
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(account_path("acct-old").unwrap()).unwrap()).unwrap();
        assert_eq!(raw["refresh_token"], "");
        let account = &raw["account"];
        assert_eq!(account["label"], "old@example.com");
        assert_eq!(account["status"], "connected");
        assert_eq!(account["nickname"], "Work");
        assert_eq!(account["mobileAccess"], true);
        assert!(account.get("email").is_none());
        assert!(account.get("needsReconnect").is_none());
    }

    #[test]
    fn a_legacy_needs_reconnect_flag_becomes_an_expiry_reason() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        fs::create_dir_all(directory()).unwrap();
        for (inline, expected) in [
            ("refresh-refused", DriveExpiredReason::GrantRejected),
            ("", DriveExpiredReason::MissingToken),
        ] {
            let legacy = format!(
                r#"{{"account":{{"id":"acct-stale","email":"stale@example.com","nickname":"","needsReconnect":true}},"client_id":"","client_secret":"","refresh_token":"{inline}","session":"{}"}}"#,
                Uuid::new_v4()
            );
            fs::write(account_path("acct-stale").unwrap(), legacy).unwrap();
            let loaded = load("acct-stale").unwrap();
            assert_eq!(loaded.expired_reason, Some(expected));
            assert_eq!(present_account(&loaded).status, "expired");
        }
    }

    #[test]
    fn one_unreadable_account_file_does_not_hide_the_others() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _config = IsolatedConfig::new();
        save(&record("good-account", SCOPES)).unwrap();
        fs::write(directory().join("broken.json"), b"{not json").unwrap();
        fs::write(
            directory().join("half.json"),
            br#"{"account":{"id":"half"}}"#,
        )
        .unwrap();
        let listed = accounts().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "good-account");
    }

    fn plan(folder: Option<&str>, search: Option<&str>, scope: DriveScope) -> ListPlan {
        list_plan(folder, search, scope).unwrap()
    }

    fn param<'a>(params: &'a [(&'static str, String)], name: &str) -> Option<&'a str> {
        params
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn a_listed_page_logs_counts_and_categories_only() {
        let page = DrivePage {
            files: vec![DriveFile {
                id: "file-id-secret".into(),
                name: "Private notes.pdf".into(),
                mime_type: PDF_MIME.into(),
            }],
            next_page_token: Some("page-token-secret".into()),
        };
        let empty = DrivePage {
            files: Vec::new(),
            next_page_token: None,
        };
        for (plan, page, expected) in [
            (
                plan(None, None, DriveScope::MyDrive),
                &page,
                "Drive list ok: query=root files=1 has_next_page=true",
            ),
            (
                plan(Some("folder-id-secret"), Some("  "), DriveScope::MyDrive),
                &page,
                "Drive list ok: query=folder files=1 has_next_page=true",
            ),
            (
                plan(None, None, DriveScope::SharedWithMe),
                &empty,
                "Drive list ok: query=shared_with_me files=0 has_next_page=false",
            ),
            (
                plan(None, None, DriveScope::SharedDrives),
                &page,
                "Drive list ok: query=shared_drives files=1 has_next_page=true",
            ),
            (
                plan(None, Some("keyword-secret"), DriveScope::SharedDrives),
                &empty,
                "Drive search ok: query=search files=0 has_next_page=false",
            ),
            (
                plan(
                    Some("folder-id-secret"),
                    Some("keyword-secret"),
                    DriveScope::MyDrive,
                ),
                &page,
                "Drive search ok: query=folder files=1 has_next_page=true",
            ),
        ] {
            let line = list_summary(&plan, page);
            assert_eq!(line, expected);
            for leaked in ["secret", "Private", "@", "http"] {
                assert!(!line.contains(leaked), "{line}");
            }
        }
    }

    #[test]
    fn each_start_entry_asks_drive_for_its_own_files() {
        let ListPlan::Files { query, corpora, .. } = plan(None, None, DriveScope::MyDrive) else {
            panic!("My Drive lists files");
        };
        assert_eq!(query, "trashed = false and 'root' in parents");
        assert_eq!(corpora, "user");

        let ListPlan::Files { query, corpora, .. } = plan(None, None, DriveScope::SharedWithMe)
        else {
            panic!("shared with me lists files");
        };
        assert_eq!(query, "trashed = false and sharedWithMe = true");
        assert_eq!(corpora, "user");

        assert_eq!(plan(None, None, DriveScope::SharedDrives), ListPlan::Drives);
    }

    #[test]
    fn an_open_folder_wins_over_the_start_entry() {
        for scope in [
            DriveScope::MyDrive,
            DriveScope::SharedWithMe,
            DriveScope::SharedDrives,
        ] {
            let ListPlan::Files { query, corpora, .. } = plan(Some("folder_1"), None, scope) else {
                panic!("a folder lists files");
            };
            assert_eq!(query, "trashed = false and 'folder_1' in parents");
            // The folder may be in a shared drive.
            assert_eq!(corpora, "allDrives");
        }
    }

    #[test]
    fn a_search_covers_every_visible_file_unless_a_folder_is_open() {
        for scope in [
            DriveScope::MyDrive,
            DriveScope::SharedWithMe,
            DriveScope::SharedDrives,
        ] {
            let ListPlan::Files { query, corpora, .. } = plan(None, Some(" it's \\ "), scope)
            else {
                panic!("a search lists files");
            };
            assert_eq!(query, r"trashed = false and name contains 'it\'s \\'");
            assert_eq!(corpora, "allDrives");
        }
        let ListPlan::Files { query, .. } = plan(Some("folder_1"), Some("x"), DriveScope::MyDrive)
        else {
            panic!("a folder search lists files");
        };
        assert_eq!(
            query,
            "trashed = false and 'folder_1' in parents and name contains 'x'"
        );
    }

    #[test]
    fn a_bad_folder_id_or_search_is_refused_before_any_request() {
        for (folder, search) in [
            (Some("x' or 1=1"), None),
            (Some(""), None),
            (None, Some("line\nbreak")),
        ] {
            let error = list_plan(folder, search, DriveScope::MyDrive).unwrap_err();
            assert_eq!(error.code(), "gdrive_invalid_input");
        }
        let long = "a".repeat(513);
        assert!(list_plan(None, Some(&long), DriveScope::MyDrive).is_err());
    }

    #[test]
    fn every_file_listing_opts_in_to_shared_drives() {
        for plan in [
            plan(None, None, DriveScope::MyDrive),
            plan(None, None, DriveScope::SharedWithMe),
            plan(Some("folder_1"), None, DriveScope::MyDrive),
            plan(None, Some("x"), DriveScope::MyDrive),
        ] {
            let (url, params) = list_request(&plan, Some("next"));
            assert_eq!(url, format!("{DRIVE_API}/files"));
            assert_eq!(param(&params, "supportsAllDrives"), Some("true"));
            assert_eq!(param(&params, "includeItemsFromAllDrives"), Some("true"));
            assert!(param(&params, "corpora").is_some());
            assert!(param(&params, "q").is_some());
            assert_eq!(param(&params, "pageToken"), Some("next"));
        }
        let (url, params) = list_request(&ListPlan::Drives, None);
        assert_eq!(url, format!("{DRIVE_API}/drives"));
        assert_eq!(
            param(&params, "fields"),
            Some("drives(id,name),nextPageToken")
        );
        assert_eq!(param(&params, "pageToken"), None);
        assert_eq!(param(&params, "q"), None);
    }

    #[test]
    fn shared_drives_are_listed_as_folders_that_open_by_drive_id() {
        let page: SharedDrivePage = serde_json::from_str(
            r#"{"drives":[{"id":"0AbcDrive","name":"Lab","kind":"drive#drive"}],"nextPageToken":"more"}"#,
        )
        .unwrap();
        let page = DrivePage::from(page);
        assert_eq!(page.files.len(), 1);
        assert_eq!(page.files[0].id, "0AbcDrive");
        assert_eq!(page.files[0].name, "Lab");
        assert_eq!(page.files[0].mime_type, FOLDER_MIME);
        assert_eq!(page.next_page_token.as_deref(), Some("more"));
        // No shared drives: Drive may omit the array.
        let empty = DrivePage::from(serde_json::from_str::<SharedDrivePage>("{}").unwrap());
        assert!(empty.files.is_empty());
        assert!(empty.next_page_token.is_none());
    }

    #[test]
    fn the_start_entry_crosses_ipc_in_camel_case() {
        assert_eq!(
            serde_json::to_string(&DriveScope::SharedWithMe).unwrap(),
            r#""sharedWithMe""#
        );
        assert_eq!(
            serde_json::from_str::<DriveScope>(r#""sharedDrives""#).unwrap(),
            DriveScope::SharedDrives
        );
        assert_eq!(DriveScope::default(), DriveScope::MyDrive);
    }

    #[test]
    fn a_folder_and_a_pdf_get_different_default_actions() {
        // The pane uses these to decide whether an entry is browsable.
        assert_eq!(FOLDER_MIME, "application/vnd.google-apps.folder");
        assert_eq!(PDF_MIME, "application/pdf");
        assert_ne!(FOLDER_MIME, PDF_MIME);
    }
}
