//! Google Drive OAuth accounts and file operations shared by the desktop and CLI.

use crate::error::AppError;
use crate::fs::{json_store_with, AtomicOpts};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
const SCOPES: &str =
    "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive.file";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
pub const PDF_MIME: &str = "application/pdf";

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveAccount {
    pub id: String,
    pub email: String,
    pub nickname: String,
    pub needs_reconnect: bool,
    #[serde(default)]
    pub mobile_access: bool,
}

#[derive(Deserialize, Serialize)]
struct AccountRecord {
    account: DriveAccount,
    client_id: String,
    client_secret: String,
    refresh_token: String,
    session: Uuid,
}

struct CachedToken {
    token: String,
    expires: Instant,
}

static ACCOUNTS: Mutex<()> = Mutex::new(());
static TOKENS: LazyLock<Mutex<HashMap<Uuid, CachedToken>>> = LazyLock::new(Mutex::default);
static EXPIRED: LazyLock<Mutex<std::collections::HashSet<Uuid>>> = LazyLock::new(Mutex::default);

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
    Ok(serde_json::from_slice(&raw)?)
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
        let record = load(id)?;
        let mut account = record.account;
        account.needs_reconnect = EXPIRED
            .lock()
            .expect("Drive status lock")
            .contains(&record.session);
        accounts.push(account);
    }
    accounts.sort_by(|a, b| (&a.email, &a.id).cmp(&(&b.email, &b.id)));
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
    let _lock = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    record.account.nickname = nickname.to_owned();
    save(&record)?;
    record.account.needs_reconnect = EXPIRED
        .lock()
        .expect("Drive status lock")
        .contains(&record.session);
    Ok(record.account)
}

/// Allow or revoke access to this connection from the paired mobile client.
pub fn set_mobile_access(id: &str, enabled: bool) -> Result<DriveAccount, AppError> {
    let _lock = ACCOUNTS.lock().expect("Drive account lock");
    let mut record = load(id)?;
    record.account.mobile_access = enabled;
    save(&record)?;
    record.account.needs_reconnect = EXPIRED
        .lock()
        .expect("Drive status lock")
        .contains(&record.session);
    Ok(record.account)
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

/// Remove local authorization. Does not touch files in Google Drive.
pub fn disconnect(id: &str) -> Result<(), AppError> {
    let _lock = ACCOUNTS.lock().expect("Drive account lock");
    let record = load(id)?;
    fs::remove_file(account_path(id)?)?;
    forget_token(record.session);
    Ok(())
}

fn forget_token(session: Uuid) {
    TOKENS.lock().expect("Drive token lock").remove(&session);
    EXPIRED.lock().expect("Drive status lock").remove(&session);
}

/// One desktop browser authorization, bound to its loopback redirect and verifier.
pub struct DriveAuthorization {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    verifier: String,
    state: String,
}

impl DriveAuthorization {
    /// Prepare a request for a listener already bound to IPv4 loopback.
    pub fn new(client_id: &str, client_secret: &str, port: u16) -> Result<Self, AppError> {
        let client_id = client_id.trim();
        let client_secret = client_secret.trim();
        if !client_id.ends_with(".apps.googleusercontent.com")
            || client_id.len() > 256
            || !client_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || client_secret.is_empty()
            || client_secret.len() > 256
            || !client_secret.bytes().all(|b| b.is_ascii_graphic())
            || port == 0
        {
            return Err(drive_error(
                "gdrive_invalid_client",
                "provide a Google desktop OAuth client ID and secret",
            ));
        }
        Ok(Self {
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            redirect_uri: format!("http://127.0.0.1:{port}/oauth/callback"),
            verifier: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
            state: Uuid::new_v4().simple().to_string(),
        })
    }

    /// URL to open in the system browser. Contains public parameters and one-use state.
    pub fn authorize_url(&self) -> Url {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let mut url = Url::parse(AUTH_URL).expect("constant OAuth authorization URL");
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("state", self.state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ]);
        url
    }

    /// Check callback target and state before accepting an authorization code.
    pub fn callback(&self, target: &str) -> Option<Result<String, AppError>> {
        if target.len() > 4096 || !target.starts_with("/oauth/callback?") {
            return None;
        }
        let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
        let mut state = None;
        let mut code = None;
        let mut denied = false;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "state" if state.is_none() => state = Some(value),
                "code" if code.is_none() => code = Some(value),
                "error" => denied = true,
                "state" | "code" => return None,
                _ => (),
            }
        }
        if state.as_deref() != Some(self.state.as_str()) {
            return None;
        }
        if denied {
            return Some(Err(drive_error(
                "gdrive_denied",
                "Google Drive authorization was declined",
            )));
        }
        Some(
            code.filter(|value| !value.is_empty())
                .map(|value| value.into_owned())
                .ok_or_else(response_error),
        )
    }

    /// Exchange a verified authorization code and save the identified connection.
    pub async fn finish(self, code: &str) -> Result<DriveAccount, AppError> {
        let client = client()?;
        let tokens = token_request(
            &client,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("redirect_uri", &self.redirect_uri),
                ("code_verifier", &self.verifier),
                ("code", code),
            ],
        )
        .await?;
        if let Some(scope) = &tokens.scope {
            if !SCOPES
                .split_whitespace()
                .all(|required| scope.split_whitespace().any(|value| value == required))
            {
                return Err(drive_error(
                    "gdrive_scope",
                    "allow both Google Drive permissions to connect",
                ));
            }
        }
        let refresh_token = tokens
            .refresh_token
            .filter(|value| !value.is_empty())
            .ok_or_else(auth_error)?;
        let response = client
            .get(format!("{DRIVE_API}/about"))
            .query(&[("fields", "user(permissionId,emailAddress)")])
            .bearer_auth(&tokens.access_token)
            .send()
            .await
            .map_err(|_| network_error())?;
        let About { user } = check(response)
            .await?
            .json::<About>()
            .await
            .map_err(|_| response_error())?;
        if !id_is_valid(&user.permission_id) || user.email_address.is_empty() {
            return Err(response_error());
        }
        let _lock = ACCOUNTS.lock().expect("Drive account lock");
        let account = DriveAccount {
            id: user.permission_id,
            email: user.email_address,
            nickname: String::new(),
            needs_reconnect: false,
            mobile_access: false,
        };
        let mut record = AccountRecord {
            account,
            client_id: self.client_id,
            client_secret: self.client_secret,
            refresh_token,
            session: Uuid::new_v4(),
        };
        let previous = if account_path(&record.account.id)?.try_exists()? {
            Some(load(&record.account.id)?)
        } else {
            None
        };
        if let Some(previous) = &previous {
            record
                .account
                .nickname
                .clone_from(&previous.account.nickname);
            record.account.mobile_access = previous.account.mobile_access;
        }
        save(&record)?;
        if let Some(previous) = previous {
            forget_token(previous.session);
        }
        remember_token(record.session, tokens.access_token, tokens.expires_in);
        Ok(record.account)
    }
}

#[derive(Deserialize)]
struct About {
    user: DriveUser,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveUser {
    permission_id: String,
    email_address: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct OAuthFailure {
    error: String,
}

fn client() -> Result<Client, AppError> {
    crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|_| network_error())
}

async fn token_request(client: &Client, form: &[(&str, &str)]) -> Result<TokenResponse, AppError> {
    let response = client
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .map_err(|_| network_error())?;
    if !response.status().is_success() {
        if response.status().is_client_error()
            && response.json::<OAuthFailure>().await.is_ok_and(|failure| {
                matches!(
                    failure.error.as_str(),
                    "invalid_grant" | "invalid_client" | "unauthorized_client"
                )
            })
        {
            return Err(auth_error());
        }
        return Err(drive_error(
            "gdrive_oauth",
            "Google rejected the authorization request",
        ));
    }
    let token = response
        .json::<TokenResponse>()
        .await
        .map_err(|_| response_error())?;
    if token.access_token.is_empty() {
        return Err(response_error());
    }
    Ok(token)
}

fn remember_token(session: Uuid, token: String, expires_in: u64) {
    let expires = Instant::now() + Duration::from_secs(expires_in.clamp(30, 3600) - 30);
    TOKENS
        .lock()
        .expect("Drive token lock")
        .insert(session, CachedToken { token, expires });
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

/// Explicitly selected Google Drive account and authenticated REST client.
pub struct DriveClient {
    id: String,
    http: Client,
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
    pub async fn token(&self) -> Result<String, AppError> {
        let record = load(&self.id)?;
        if let Some(entry) = TOKENS
            .lock()
            .expect("Drive token lock")
            .get(&record.session)
            .filter(|entry| entry.expires > Instant::now())
        {
            return Ok(entry.token.clone());
        }
        let answer = token_request(
            &self.http,
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &record.client_id),
                ("client_secret", &record.client_secret),
                ("refresh_token", &record.refresh_token),
            ],
        )
        .await;
        let _lock = ACCOUNTS.lock().expect("Drive account lock");
        let mut latest = load(&self.id)?;
        if latest.session != record.session {
            return Err(auth_error());
        }
        match answer {
            Ok(tokens) => {
                if let Some(refresh_token) = tokens
                    .refresh_token
                    .filter(|value| !value.is_empty() && value != &record.refresh_token)
                {
                    latest.refresh_token = refresh_token;
                    save(&latest)?;
                }
                EXPIRED
                    .lock()
                    .expect("Drive status lock")
                    .remove(&record.session);
                remember_token(
                    record.session,
                    tokens.access_token.clone(),
                    tokens.expires_in,
                );
                Ok(tokens.access_token)
            }
            Err(e) => {
                if e.code() == "gdrive_reconnect" {
                    EXPIRED
                        .lock()
                        .expect("Drive status lock")
                        .insert(record.session);
                }
                Err(e)
            }
        }
    }

    /// Browse a folder or search filenames. Search without a folder covers My Drive and shared files.
    pub async fn list(
        &self,
        folder: Option<&str>,
        search: Option<&str>,
        page: Option<&str>,
    ) -> Result<DrivePage, AppError> {
        let query = file_query(folder, search)?;
        if page.is_some_and(|value| value.len() > 4096) {
            return Err(drive_error(
                "gdrive_invalid_input",
                "invalid Google Drive page token",
            ));
        }
        let request = self.http.get(format!("{DRIVE_API}/files")).query(&[
            ("q", query.as_str()),
            ("fields", "files(id,name,mimeType),nextPageToken"),
            ("pageSize", "50"),
            ("orderBy", "folder,name_natural"),
        ]);
        let request = if let Some(page) = page {
            request.query(&[("pageToken", page)])
        } else {
            request
        };
        let response = request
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

fn file_query(folder: Option<&str>, search: Option<&str>) -> Result<String, AppError> {
    let invalid = || {
        drive_error(
            "gdrive_invalid_input",
            "invalid Google Drive search or file ID",
        )
    };
    let search = search.map(str::trim).filter(|text| !text.is_empty());
    let folder = folder.or_else(|| search.is_none().then_some("root"));
    let mut query = "trashed = false".to_owned();
    if let Some(folder) = folder {
        if !id_is_valid(folder) {
            return Err(invalid());
        }
        query.push_str(&format!(" and '{folder}' in parents"));
    }
    if let Some(search) = search {
        if search.len() > 512 || search.chars().any(char::is_control) {
            return Err(invalid());
        }
        let escaped = search.replace('\\', "\\\\").replace('\'', "\\'");
        query.push_str(&format!(" and name contains '{escaped}'"));
    }
    Ok(query)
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
