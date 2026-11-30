//! Host-owned OAuth 2.0 for desktop browser sign-in.
//!
//! One flow, reused by the built-in Google Drive connection today and by the
//! plugin platform later (see `docs/development/plugin-platform.md`):
//!
//! 1. Bind a loopback listener on `127.0.0.1` (random port, retried when taken).
//! 2. Open the provider's consent page in the **system** browser — never an
//!    embedded webview, which providers block for this kind of client.
//! 3. Receive `?code=…&state=…` on `/oauth/callback`, verifying `state` and the
//!    PKCE verifier before accepting the code.
//! 4. Exchange the code, read the identity endpoint for the account label, and
//!    hand the refresh token to the host keystore.
//!
//! The refresh token never leaves this module's storage abstraction: callers get
//! short-lived access tokens, and the browser flow returns only an account id.
//!
//! Nothing here depends on Tauri: the desktop host supplies `open_url` (its
//! opener plugin) and the headless CLI supplies the OS `open`, so both share one
//! implementation and one test suite.

use crate::error::AppError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// Default wait for the user to finish in the browser.
pub const DEFAULT_AUTH_TIMEOUT: Duration = Duration::from_secs(300);
/// Read timeout for one loopback request; a stalled socket must not hold the flow.
const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(5);

fn oauth_error(code: &'static str, message: &'static str) -> AppError {
    AppError::domain(code, message)
}

fn auth_error() -> AppError {
    oauth_error("oauth_reconnect", "reconnect this account")
}

/// The provider refused the OAuth client itself. Reconnecting through the same
/// client cannot help, so this is kept apart from `oauth_reconnect`.
fn client_rejected_error() -> AppError {
    oauth_error(
        "oauth_client_rejected",
        "the sign-in service rejected this OAuth client",
    )
}

fn network_error() -> AppError {
    oauth_error("oauth_network", "could not reach the sign-in service")
}

fn response_error() -> AppError {
    oauth_error(
        "oauth_response",
        "the sign-in service returned an invalid response",
    )
}

/// One provider's OAuth endpoints and client identity.
///
/// `client_secret` is `None` for public clients (PKCE only). Google's desktop
/// client ships a secret, but it is not treated as confidential: Google's own
/// documentation says installed-app secrets are not secret. It is still kept out
/// of the repository and injected at build or run time.
#[derive(Clone)]
pub struct OAuthProvider {
    pub authorize_url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scopes: Vec<String>,
    /// Extra authorization query parameters, e.g. `access_type=offline`.
    pub extra_authorize_params: Vec<(String, String)>,
    /// Endpoint returning the signed-in account's identity (JSON).
    pub identity_url: Option<String>,
    /// Dotted path inside that JSON holding the label, e.g. `email`.
    pub identity_label_path: Option<String>,
    /// Dotted path inside that JSON holding a stable id; defaults to the label.
    pub identity_id_path: Option<String>,
}

impl OAuthProvider {
    /// Reject obviously unusable configuration before a listener is bound.
    pub fn validate(&self) -> Result<(), AppError> {
        for (what, url) in [
            ("authorize url", &self.authorize_url),
            ("token url", &self.token_url),
        ] {
            let parsed = reqwest::Url::parse(url)
                .map_err(|_| oauth_error("oauth_invalid_config", "invalid OAuth endpoint"))?;
            if parsed.scheme() != "https" && !loopback_test_endpoint(&parsed) {
                let _ = what;
                return Err(oauth_error(
                    "oauth_invalid_config",
                    "OAuth endpoints must use https",
                ));
            }
        }
        if self.client_id.trim().is_empty() || self.client_id.len() > 512 {
            return Err(oauth_error(
                "oauth_invalid_config",
                "a Google OAuth client id is required",
            ));
        }
        if self.scopes.is_empty() || self.scopes.iter().any(|s| s.trim().is_empty()) {
            return Err(oauth_error(
                "oauth_invalid_config",
                "at least one scope is required",
            ));
        }
        Ok(())
    }

    fn scopes_param(&self) -> String {
        self.scopes.join(" ")
    }
}

impl std::fmt::Debug for OAuthProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthProvider")
            .field("authorize_url", &self.authorize_url)
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| REDACTED),
            )
            .field("scopes", &self.scopes)
            .field("extra_authorize_params", &self.extra_authorize_params)
            .field("identity_url", &self.identity_url)
            .field("identity_label_path", &self.identity_label_path)
            .field("identity_id_path", &self.identity_id_path)
            .finish()
    }
}

/// Plain-http loopback endpoints exist only so tests can stand up a mock
/// provider. Unit tests get it via `cfg(test)`; the `tests/` integration suite
/// enables the `test-loopback-oauth` feature through a self dev-dependency.
/// A shipped build always requires https.
fn loopback_test_endpoint(url: &reqwest::Url) -> bool {
    cfg!(any(test, feature = "test-loopback-oauth"))
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
}

/// Where the browser flow reports back to. Loopback only: the provider's
/// installed-app redirect URI must not be a custom scheme here, because the OS
/// handler cannot prove it reached the same process that started the flow.
#[derive(Debug, Clone)]
pub struct Loopback {
    pub port: u16,
    pub path: String,
}

impl Loopback {
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.path)
    }
}

/// A prepared authorization: PKCE verifier, CSRF state, and the redirect.
pub struct PendingAuthorization {
    provider: OAuthProvider,
    redirect_uri: String,
    /// Path component of `redirect_uri`, kept so `callback` can match exactly.
    redirect_path: String,
    verifier: String,
    state: String,
    http: Client,
}

/// What one callback request means for the flow.
#[derive(Debug)]
pub enum CallbackOutcome {
    /// Not the callback path at all.
    NotOurs,
    /// Our path but an unusable request (wrong/duplicate state, bad query).
    /// Answered with 400 and the flow keeps waiting.
    Rejected,
    /// The flow ends here, success or failure.
    Finished(Result<String, AppError>),
}

/// Access token lifetime is shortened by this much so a token is never used in
/// the last seconds before it expires.
pub const EXPIRY_SKEW_SECS: u64 = 60;

/// Result of a completed browser flow.
#[derive(Clone)]
pub struct AuthorizedTokens {
    pub access_token: String,
    pub refresh_token: String,
    /// Wall-clock expiry already reduced by [`EXPIRY_SKEW_SECS`].
    pub expires_at: i64,
    /// Scopes the provider actually granted, which can be fewer than requested.
    pub granted_scope: Vec<String>,
    /// Account label from the identity endpoint (usually the email).
    pub label: String,
    /// Stable account id: identity id when provided, else the label.
    pub identity: String,
}

impl AuthorizedTokens {
    /// Unix seconds at which the access token stops being usable.
    fn expiry_from(expires_in: u64) -> i64 {
        let now = chrono::Utc::now().timestamp();
        now + expires_in.saturating_sub(EXPIRY_SKEW_SECS) as i64
    }
}

impl std::fmt::Debug for AuthorizedTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorizedTokens")
            .field("access_token", &REDACTED)
            .field("refresh_token", &REDACTED)
            .field("expires_at", &self.expires_at)
            .field("granted_scope", &self.granted_scope)
            .field("label", &self.label)
            .field("identity", &self.identity)
            .finish()
    }
}

impl PendingAuthorization {
    /// Build the authorization URL for a listener already bound to loopback.
    ///
    /// The PKCE verifier is 64 hex characters (two v4 UUIDs), which satisfies
    /// RFC 7636's 43–128 character requirement without needing random bytes
    /// beyond what `uuid` already provides.
    pub fn new(provider: OAuthProvider, port: u16, path: &str) -> Result<Self, AppError> {
        provider.validate()?;
        if port == 0 {
            return Err(oauth_error(
                "oauth_invalid_config",
                "the callback listener has no port",
            ));
        }
        let http = crate::http::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| network_error())?;
        Ok(Self {
            provider,
            redirect_uri: Loopback {
                port,
                path: path.to_owned(),
            }
            .redirect_uri(),
            redirect_path: path.to_owned(),
            verifier: format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            ),
            state: uuid::Uuid::new_v4().simple().to_string(),
            http,
        })
    }

    /// Parameters the protocol owns. An `extra_authorize_params` entry with one
    /// of these names is ignored: a provider block must never be able to rewrite
    /// `response_type`, the client, the redirect, the CSRF state, the scope or
    /// the PKCE challenge.
    const RESERVED_AUTHORIZE_PARAMS: &'static [&'static str] = &[
        "response_type",
        "client_id",
        "redirect_uri",
        "state",
        "scope",
        "code_challenge",
        "code_challenge_method",
    ];

    /// URL to open in the system browser.
    pub fn authorize_url(&self) -> reqwest::Url {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let mut url =
            reqwest::Url::parse(&self.provider.authorize_url).expect("validated OAuth URL");
        {
            let mut pairs = url.query_pairs_mut();
            pairs.extend_pairs([
                ("client_id", self.provider.client_id.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("state", self.state.as_str()),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("response_type", "code"),
                ("scope", self.provider.scopes_param().as_str()),
            ]);
            for (key, value) in &self.provider.extra_authorize_params {
                // Case-insensitive: a provider writing `State` must not slip past.
                let name = key.trim().to_ascii_lowercase();
                if Self::RESERVED_AUTHORIZE_PARAMS.contains(&name.as_str()) {
                    continue;
                }
                if name.is_empty() {
                    continue;
                }
                pairs.append_pair(key.trim(), value);
            }
        }
        url
    }

    /// Outcome of inspecting one callback request.
    ///
    /// Distinguishing "wrong state" from "not a callback" matters: a stale
    /// authorization page carrying an old `state` must get a 400 and then be
    /// ignored, while a request for another path is a plain 404.
    pub fn inspect(&self, target: &str) -> CallbackOutcome {
        if target.len() > 4096 || !target.starts_with(&format!("{}?", self.redirect_path)) {
            return CallbackOutcome::NotOurs;
        }
        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else {
            return CallbackOutcome::NotOurs;
        };
        let mut state = None;
        let mut code = None;
        let mut denied = false;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "state" if state.is_none() => state = Some(value),
                "code" if code.is_none() => code = Some(value),
                "error" => denied = true,
                // Duplicate security parameters are a redirect attack, not a retry.
                "state" | "code" => return CallbackOutcome::Rejected,
                _ => (),
            }
        }
        if state.as_deref() != Some(self.state.as_str()) {
            // Reject this request; the flow keeps waiting for the real callback.
            return CallbackOutcome::Rejected;
        }
        if denied {
            return CallbackOutcome::Finished(Err(oauth_error(
                "oauth_denied",
                "authorization was declined",
            )));
        }
        match code.filter(|value| !value.is_empty()) {
            Some(code) => CallbackOutcome::Finished(Ok(code.into_owned())),
            None => CallbackOutcome::Finished(Err(response_error())),
        }
    }

    /// Compatibility wrapper: `Some` when this request ends the flow.
    pub fn callback(&self, target: &str) -> Option<Result<String, AppError>> {
        match self.inspect(target) {
            CallbackOutcome::Finished(result) => Some(result),
            CallbackOutcome::NotOurs | CallbackOutcome::Rejected => None,
        }
    }

    /// Exchange a verified code and resolve the account identity.
    pub async fn finish(self, code: &str) -> Result<AuthorizedTokens, AppError> {
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("client_id", self.provider.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("code_verifier", self.verifier.as_str()),
            ("code", code),
        ];
        if let Some(secret) = self.provider.client_secret.as_deref() {
            form.push(("client_secret", secret));
        }
        let tokens = self.token_request(&form).await?;
        if let Some(granted) = &tokens.scope {
            let granted: Vec<&str> = granted.split_whitespace().collect();
            if !self
                .provider
                .scopes
                .iter()
                .all(|required| granted.contains(&required.as_str()))
            {
                return Err(oauth_error(
                    "oauth_scope",
                    "allow all requested permissions to connect",
                ));
            }
        }
        let refresh_token = tokens
            .refresh_token
            .filter(|value| !value.is_empty())
            .ok_or_else(auth_error)?;
        let (label, identity) = self.resolve_identity(&tokens.access_token).await?;
        Ok(AuthorizedTokens {
            access_token: tokens.access_token,
            refresh_token,
            expires_at: AuthorizedTokens::expiry_from(tokens.expires_in),
            granted_scope: tokens
                .scope
                .as_deref()
                .map(|value| value.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default(),
            label,
            identity,
        })
    }

    /// Read the provider's identity endpoint; falls back to a stable placeholder
    /// when the provider has none, so the account still has a key.
    async fn resolve_identity(&self, access_token: &str) -> Result<(String, String), AppError> {
        let Some(url) = self.provider.identity_url.as_deref() else {
            return Ok((String::new(), String::new()));
        };
        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|_| network_error())?;
        if !response.status().is_success() {
            return Err(oauth_error(
                "oauth_identity",
                "could not read the account identity",
            ));
        }
        let body: serde_json::Value = response.json().await.map_err(|_| response_error())?;
        let label = self
            .provider
            .identity_label_path
            .as_deref()
            .and_then(|path| json_path(&body, path))
            .unwrap_or_default();
        let identity = self
            .provider
            .identity_id_path
            .as_deref()
            .and_then(|path| json_path(&body, path))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| label.clone());
        Ok((label, identity))
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenResponse, AppError> {
        let response = self
            .http
            .post(&self.provider.token_url)
            .form(form)
            .send()
            .await
            .map_err(|_| network_error())?;
        let status = response.status();
        if !status.is_success() {
            let failure = response.json::<OAuthFailure>().await.ok();
            let (error, description) = failure.as_ref().map_or(
                ("unavailable", "unavailable"),
                OAuthFailure::safe_diagnostic,
            );
            log::warn!(
                target: "agentero::oauth",
                "token exchange rejected: status={} error={error} error_description={description}",
                status.as_u16()
            );
            if status.is_client_error() {
                match error {
                    "invalid_grant" => return Err(auth_error()),
                    "invalid_client" | "unauthorized_client" => return Err(client_rejected_error()),
                    _ => {}
                }
            }
            return Err(oauth_error(
                "oauth_token",
                "the sign-in service rejected the request",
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
}

/// Why a refresh failed, so the caller can decide between "ask the user to
/// reconnect" and "keep the token and retry later".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshFailure {
    /// `invalid_grant`: the grant is gone (revoked, expired, password changed).
    /// The account is unusable until the user signs in again.
    GrantRejected,
    /// `invalid_client` / `unauthorized_client`: the provider refused the
    /// client itself (misconfigured, disabled, or not allowed this grant).
    /// Every account on that client fails alike; fixing the client recovers
    /// them without a new sign-in.
    ClientRejected,
    /// Anything else: network, 5xx, rate limit. The refresh token stays valid,
    /// so the caller keeps it and retries.
    Transient,
}

/// Result of a successful refresh.
#[derive(Clone)]
pub struct RefreshedToken {
    pub access_token: String,
    /// Wall-clock expiry already reduced by [`EXPIRY_SKEW_SECS`].
    pub expires_at: i64,
    /// Present only when the provider rotated the refresh token.
    pub refresh_token: Option<String>,
    /// Scopes the provider reports for the refreshed token, when sent.
    pub granted_scope: Option<Vec<String>>,
}

/// Placeholder printed instead of a credential in `Debug` output.
const REDACTED: &str = "<redacted>";

impl std::fmt::Debug for RefreshedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefreshedToken")
            .field("access_token", &REDACTED)
            .field("expires_at", &self.expires_at)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| REDACTED),
            )
            .field("granted_scope", &self.granted_scope)
            .finish()
    }
}

/// Exchange a refresh token for a short-lived access token.
///
/// Kept separate from `PendingAuthorization` so the host can refresh without
/// holding on to flow state (and so the refresh token stays in one place).
pub async fn refresh_access_token(
    provider: &OAuthProvider,
    refresh_token: &str,
) -> Result<RefreshedToken, RefreshError> {
    provider.validate().map_err(|_| RefreshError {
        failure: RefreshFailure::Transient,
        error: oauth_error("oauth_invalid_config", "invalid OAuth configuration"),
    })?;
    let http = crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| RefreshError {
            failure: RefreshFailure::Transient,
            error: network_error(),
        })?;
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("client_id", provider.client_id.as_str()),
        ("refresh_token", refresh_token),
    ];
    if let Some(secret) = provider.client_secret.as_deref() {
        form.push(("client_secret", secret));
    }
    let response = http
        .post(&provider.token_url)
        .form(&form)
        .send()
        .await
        .map_err(|_| RefreshError {
            failure: RefreshFailure::Transient,
            error: network_error(),
        })?;
    if !response.status().is_success() {
        // A rejected grant is terminal; everything else keeps the token.
        if response.status().is_client_error() {
            if let Ok(failure) = response.json::<OAuthFailure>().await {
                let rejected = match failure.error.as_str() {
                    "invalid_grant" => Some(RefreshFailure::GrantRejected),
                    "invalid_client" | "unauthorized_client" => {
                        Some(RefreshFailure::ClientRejected)
                    }
                    _ => None,
                };
                if let Some(failure) = rejected {
                    let error = match failure {
                        RefreshFailure::ClientRejected => client_rejected_error(),
                        _ => auth_error(),
                    };
                    return Err(RefreshError { failure, error });
                }
            }
            return Err(RefreshError {
                failure: RefreshFailure::Transient,
                error: oauth_error("oauth_token", "the sign-in service rejected the refresh"),
            });
        }
        return Err(RefreshError {
            failure: RefreshFailure::Transient,
            error: oauth_error("oauth_token", "the sign-in service is unavailable"),
        });
    }
    let token = response
        .json::<TokenResponse>()
        .await
        .map_err(|_| RefreshError {
            failure: RefreshFailure::Transient,
            error: response_error(),
        })?;
    if token.access_token.is_empty() {
        return Err(RefreshError {
            failure: RefreshFailure::Transient,
            error: response_error(),
        });
    }
    Ok(RefreshedToken {
        access_token: token.access_token,
        expires_at: AuthorizedTokens::expiry_from(token.expires_in),
        refresh_token: token.refresh_token.filter(|value| !value.is_empty()),
        granted_scope: token
            .scope
            .as_deref()
            .map(|value| value.split_whitespace().map(str::to_owned).collect()),
    })
}

/// A refresh failure with its classification.
#[derive(Debug)]
pub struct RefreshError {
    pub failure: RefreshFailure,
    pub error: AppError,
}

/// Best-effort revocation. A provider that does not support it still lets the
/// caller forget the local record; the failure is reported so the caller can
/// decide whether that is acceptable.
pub async fn revoke_token(
    revoke_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    token: &str,
) -> Result<(), AppError> {
    let http = crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| network_error())?;
    let mut form: Vec<(&str, &str)> = vec![("token", token), ("client_id", client_id)];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }
    let response = http
        .post(revoke_url)
        .form(&form)
        .send()
        .await
        .map_err(|_| network_error())?;
    if response.status().is_success() || response.status().as_u16() == 400 {
        // Google answers 400 for an already-invalid token; that is the state we
        // wanted anyway.
        Ok(())
    } else {
        Err(oauth_error(
            "oauth_revoke",
            "could not revoke the authorization",
        ))
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct OAuthFailure {
    error: String,
    error_description: Option<String>,
}

impl OAuthFailure {
    // Only log known literals. A provider can echo credentials in either field.
    fn safe_diagnostic(&self) -> (&'static str, &'static str) {
        let error = match self.error.as_str() {
            "invalid_grant" => "invalid_grant",
            "invalid_client" => "invalid_client",
            "unauthorized_client" => "unauthorized_client",
            "invalid_request" => "invalid_request",
            "invalid_scope" => "invalid_scope",
            "unsupported_grant_type" => "unsupported_grant_type",
            "server_error" => "server_error",
            "temporarily_unavailable" => "temporarily_unavailable",
            _ => "other",
        };
        let description = match self.error_description.as_deref() {
            Some("Malformed auth code.") | Some("Malformed auth code") => "Malformed auth code",
            Some("Bad Request") => "Bad Request",
            Some("Code was already redeemed.") => "Code was already redeemed",
            Some("Code has expired.") => "Code has expired",
            Some("Missing code verifier.") => "Missing code verifier",
            Some("Invalid code verifier.") => "Invalid code verifier",
            Some("Redirect URI mismatch.") => "Redirect URI mismatch",
            Some(_) => "redacted (unrecognized provider text)",
            None => "unavailable",
        };
        (error, description)
    }
}

/// Dotted lookup into a JSON object (`email`, `user.email`).
fn json_path(value: &serde_json::Value, path: &str) -> Option<String> {
    let mut node = value;
    for part in path.split('.') {
        node = node.get(part)?;
    }
    match node {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

// ---- loopback listener ----------------------------------------------------

/// Normalize a manifest-supplied callback path to a leading-slash path.
///
/// Providers redirect to an absolute path; accepting `oauth/callback` or an
/// empty value would build an invalid redirect URI, so both are repaired here
/// rather than failing at the provider.
fn normalize_callback_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return "/callback".to_owned();
    }
    if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    }
}

/// A loopback listener bound for one flow.
///
/// Binding is retried on a few ports because another process (or a stale
/// listener from a crashed run) may hold the first choice.
pub struct CallbackListener {
    listener: TcpListener,
    loopback: Loopback,
}

impl CallbackListener {
    /// How many times a bind is retried before giving up.
    const BIND_ATTEMPTS: u32 = 5;
    /// Delay between bind attempts.
    const BIND_RETRY_DELAY: Duration = Duration::from_millis(200);

    /// Bind a loopback listener for one flow.
    ///
    /// `preferred` is the provider-mandated port (some providers require one);
    /// when it is absent or taken, an ephemeral port is used instead. A bind is
    /// retried a few times because the OS can report a transient failure right
    /// after a previous listener was dropped.
    pub fn bind(preferred: Option<u16>, path: &str) -> Result<Self, AppError> {
        let mut last = None;
        for attempt in 0..Self::BIND_ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(Self::BIND_RETRY_DELAY);
            }
            // Try the fixed port first when the provider demands it, then an
            // ephemeral one: a fixed port that is busy must not block sign-in.
            let candidates: Vec<u16> = match preferred {
                Some(port) if port != 0 => vec![port, 0],
                _ => vec![0],
            };
            for port in candidates {
                match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                    Ok(listener) => {
                        let port = listener
                            .local_addr()
                            .map_err(|_| {
                                oauth_error(
                                    "oauth_listen_failed",
                                    "could not read the callback port",
                                )
                            })?
                            .port();
                        listener.set_nonblocking(false).ok();
                        return Ok(Self {
                            listener,
                            loopback: Loopback {
                                port,
                                path: normalize_callback_path(path),
                            },
                        });
                    }
                    Err(error) => last = Some(error),
                }
            }
        }
        Err(oauth_error(
            "oauth_listen_failed",
            match last {
                Some(_) => "no free loopback port for the callback",
                None => "could not open a loopback listener",
            },
        ))
    }

    pub fn port(&self) -> u16 {
        self.loopback.port
    }

    pub fn redirect_uri(&self) -> String {
        self.loopback.redirect_uri()
    }

    /// Return the verified code alongside the authorization that issued its challenge.
    pub fn wait_for_code(
        self,
        authorization: PendingAuthorization,
        timeout: Duration,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<(PendingAuthorization, String), AppError> {
        let code = self.wait(&authorization, timeout, is_cancelled)?;
        Ok((authorization, code))
    }

    /// Wait for the callback, writing a human-readable page back to the browser.
    ///
    /// Returns `Err` on timeout, cancellation (`is_cancelled`), or a rejected
    /// callback. Dropping the listener closes the port in every path.
    pub fn wait(
        &self,
        authorization: &PendingAuthorization,
        timeout: Duration,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<String, AppError> {
        let deadline = Instant::now() + timeout;
        self.listener
            .set_nonblocking(true)
            .map_err(|_| oauth_error("oauth_listener", "could not configure the callback"))?;
        loop {
            if is_cancelled() {
                return Err(oauth_error(
                    "oauth_cancelled",
                    "authorization was cancelled",
                ));
            }
            if Instant::now() >= deadline {
                return Err(oauth_error(
                    "oauth_timeout",
                    "authorization timed out; try connecting again",
                ));
            }
            match self.listener.accept() {
                Ok((mut socket, _)) => {
                    if let Some(result) = self.handle(&mut socket, authorization) {
                        return result;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    return Err(oauth_error(
                        "oauth_listener",
                        "the callback listener failed",
                    ))
                }
            }
        }
    }

    fn handle(
        &self,
        socket: &mut TcpStream,
        authorization: &PendingAuthorization,
    ) -> Option<Result<String, AppError>> {
        socket.set_read_timeout(Some(CALLBACK_READ_TIMEOUT)).ok();
        let target = read_request_target(socket)?;
        match authorization.inspect(&target) {
            CallbackOutcome::NotOurs => {
                write_page(socket, "404 Not Found", COMPLETION_PAGE_NOT_FOUND);
                None
            }
            // Wrong state ends only this request: answer 400, keep waiting.
            CallbackOutcome::Rejected => {
                write_page(socket, "400 Bad Request", COMPLETION_PAGE_REJECTED);
                None
            }
            CallbackOutcome::Finished(result) => {
                let (status, body) = match &result {
                    Ok(_) => ("200 OK", COMPLETION_PAGE_OK),
                    Err(_) => ("400 Bad Request", COMPLETION_PAGE_FAILED),
                };
                write_page(socket, status, body);
                Some(result)
            }
        }
    }
}

const COMPLETION_PAGE_OK: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Agentero</title><style>body{font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;background:#0b0b0c;color:#f4f4f5}main{text-align:center;max-width:32rem;padding:2rem}h1{font-size:1.25rem;margin:0 0 .75rem}p{margin:.25rem 0;color:#a1a1aa}</style></head><body><main><h1>Authorization complete</h1><p>You can close this page and return to Agentero.</p><p>已完成，可以关闭此页。</p></main></body></html>";

const COMPLETION_PAGE_FAILED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Agentero</title><style>body{font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;background:#0b0b0c;color:#f4f4f5}main{text-align:center;max-width:32rem;padding:2rem}h1{font-size:1.25rem;margin:0 0 .75rem}p{margin:.25rem 0;color:#a1a1aa}</style></head><body><main><h1>Authorization did not complete</h1><p>Return to Agentero and try connecting again.</p><p>授权未完成，请返回 Agentero 重试。</p></main></body></html>";

const COMPLETION_PAGE_REJECTED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Agentero</title><style>body{font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;background:#0b0b0c;color:#f4f4f5}main{text-align:center;max-width:32rem;padding:2rem}h1{font-size:1.25rem;margin:0 0 .75rem}p{margin:.25rem 0;color:#a1a1aa}</style></head><body><main><h1>This sign-in link is no longer valid</h1><p>Return to Agentero and start connecting again.</p><p>此授权链接已失效，请返回 Agentero 重新发起连接。</p></main></body></html>";

const COMPLETION_PAGE_NOT_FOUND: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Agentero</title></head><body><p>Not found.</p></body></html>";

fn write_page(socket: &mut TcpStream, status: &str, body: &str) {
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(reply.as_bytes());
    let _ = socket.flush();
}

/// Read the request line and return its target (`/oauth/callback?...`).
fn read_request_target(socket: &mut TcpStream) -> Option<String> {
    let mut buffer = [0u8; 8192];
    let mut len = 0;
    // Read until the header block ends. A browser sends the request line and
    // headers in one or two segments; the read timeout bounds a stalled peer.
    let end = loop {
        if len == buffer.len() {
            return None;
        }
        let read = socket.read(&mut buffer[len..]).ok()?;
        if read == 0 {
            return None;
        }
        len += read;
        if let Some(end) = buffer[..len]
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
        {
            break end;
        }
    };
    let headers = std::str::from_utf8(&buffer[..end]).ok()?;
    let mut words = headers.lines().next()?.split_ascii_whitespace();
    if words.next()? != "GET" {
        return None;
    }
    let target = words.next()?;
    matches!(words.next(), Some("HTTP/1.1" | "HTTP/1.0")).then(|| target.to_owned())
}

// ---- token storage --------------------------------------------------------

/// Where refresh tokens live.
///
/// The desktop host uses the OS keychain; tests and the headless CLI can use the
/// in-memory variant. Tokens are never written next to the account record.
pub trait TokenStore: Send + Sync {
    fn put(&self, account: &str, refresh_token: &str) -> Result<(), AppError>;
    fn get(&self, account: &str) -> Result<Option<String>, AppError>;
    fn delete(&self, account: &str) -> Result<(), AppError>;
}

/// Process-local store. Used by tests and by callers that cannot reach a
/// keychain (headless runs); it does not survive a restart.
#[derive(Default)]
pub struct MemoryTokenStore {
    entries: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl TokenStore for MemoryTokenStore {
    fn put(&self, account: &str, refresh_token: &str) -> Result<(), AppError> {
        self.entries
            .lock()
            .map_err(|_| oauth_error("oauth_store", "token store is unavailable"))?
            .insert(account.to_owned(), refresh_token.to_owned());
        Ok(())
    }

    fn get(&self, account: &str) -> Result<Option<String>, AppError> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| oauth_error("oauth_store", "token store is unavailable"))?
            .get(account)
            .cloned())
    }

    fn delete(&self, account: &str) -> Result<(), AppError> {
        self.entries
            .lock()
            .map_err(|_| oauth_error("oauth_store", "token store is unavailable"))?
            .remove(account);
        Ok(())
    }
}

/// OS keychain store (Windows Credential Manager, macOS Keychain, Linux Secret
/// Service). One entry per account, keyed by `service` + account id.
pub struct KeychainTokenStore {
    service: String,
}

impl KeychainTokenStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(&self.service, account)
            .map_err(|_| oauth_error("oauth_store", "could not open the system keychain"))
    }
}

impl TokenStore for KeychainTokenStore {
    fn put(&self, account: &str, refresh_token: &str) -> Result<(), AppError> {
        self.entry(account)?
            .set_password(refresh_token)
            .map_err(|_| oauth_error("oauth_store", "could not save to the system keychain"))
    }

    fn get(&self, account: &str) -> Result<Option<String>, AppError> {
        match self.entry(account)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(oauth_error(
                "oauth_store",
                "could not read from the system keychain",
            )),
        }
    }

    fn delete(&self, account: &str) -> Result<(), AppError> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(oauth_error(
                "oauth_store",
                "could not remove from the system keychain",
            )),
        }
    }
}

// ---- one authorization at a time ------------------------------------------

/// Cancellation shared between the flow owner and whoever supersedes it.
///
/// A new authorization cancels the previous one before it binds a listener, so
/// two browser pages can never race for the same account. The flag is registered
/// synchronously in [`FlowGuard::begin`] — before any `await` — which is what
/// closes the window where a superseded flow would still accept a callback.
#[derive(Clone, Default)]
pub struct CancelToken {
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Owns the process-wide "one authorization at a time" slot.
///
/// Dropping the guard releases the slot but does **not** cancel: the flow that
/// owns it decides when it is done. Starting a new flow cancels the previous
/// token explicitly.
#[derive(Default)]
pub struct FlowSlot {
    current: std::sync::Mutex<Option<CancelToken>>,
}

impl FlowSlot {
    pub const fn new() -> Self {
        Self {
            current: std::sync::Mutex::new(None),
        }
    }

    /// Take the slot, cancelling whatever held it.
    ///
    /// Returns the token for the new flow. Registration happens under the lock,
    /// so two callers cannot both believe they own the slot.
    pub fn begin(&self) -> CancelToken {
        let token = CancelToken::default();
        let mut current = self.current.lock().expect("OAuth flow lock");
        if let Some(previous) = current.replace(token.clone()) {
            previous.cancel();
        }
        token
    }

    /// Release the slot when `token` still owns it (a later flow keeps its own).
    pub fn release(&self, token: &CancelToken) {
        let mut current = self.current.lock().expect("OAuth flow lock");
        let owned = current
            .as_ref()
            .is_some_and(|held| std::sync::Arc::ptr_eq(&held.flag, &token.flag));
        if owned {
            *current = None;
        }
    }
}

/// Process-wide slot used by the desktop host and the CLI.
pub static FLOW_SLOT: std::sync::LazyLock<FlowSlot> = std::sync::LazyLock::new(FlowSlot::new);

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> OAuthProvider {
        OAuthProvider {
            authorize_url: "https://accounts.example.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.example.com/token".into(),
            client_id: "test.apps.exampleusercontent.com".into(),
            client_secret: Some("secret".into()),
            scopes: vec!["openid".into(), "drive.readonly".into()],
            extra_authorize_params: vec![
                ("access_type".into(), "offline".into()),
                ("prompt".into(), "consent".into()),
            ],
            identity_url: Some("https://api.example.com/userinfo".into()),
            identity_label_path: Some("email".into()),
            identity_id_path: None,
        }
    }

    #[test]
    fn debug_output_never_shows_credentials() {
        let mut provider = provider();
        provider.client_secret = Some("sekrit-client-value".into());
        let tokens = AuthorizedTokens {
            access_token: "ya29.access-value".into(),
            refresh_token: "1//refresh-value".into(),
            expires_at: 1,
            granted_scope: vec!["openid".into()],
            label: "someone@example.com".into(),
            identity: "123".into(),
        };
        let refreshed = RefreshedToken {
            access_token: "ya29.second-access".into(),
            expires_at: 2,
            refresh_token: Some("1//rotated-value".into()),
            granted_scope: None,
        };
        let printed = format!("{provider:?} {tokens:?} {refreshed:?} {provider:#?}");
        for secret in [
            "sekrit-client-value",
            "ya29.access-value",
            "1//refresh-value",
            "ya29.second-access",
            "1//rotated-value",
        ] {
            assert!(
                !printed.contains(secret),
                "{secret} leaked into Debug output"
            );
        }
        assert!(printed.contains(REDACTED));
        // Non-secret fields stay visible for diagnostics.
        assert!(printed.contains("someone@example.com"));
        assert!(printed.contains("test.apps.exampleusercontent.com"));
    }

    #[test]
    fn authorize_url_carries_pkce_state_and_offline_params() {
        let pending = PendingAuthorization::new(provider(), 48123, "/oauth/callback").unwrap();
        let url = pending.authorize_url();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(
            params.get("access_type").map(String::as_str),
            Some("offline")
        );
        assert_eq!(params.get("prompt").map(String::as_str), Some("consent"));
        assert_eq!(
            params.get("response_type").map(String::as_str),
            Some("code")
        );
        assert_eq!(
            params.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1:48123/oauth/callback")
        );
        assert_eq!(
            params.get("scope").map(String::as_str),
            Some("openid drive.readonly")
        );
        assert!(params.get("state").is_some_and(|s| !s.is_empty()));
        assert!(params.get("code_challenge").is_some_and(|c| !c.is_empty()));
    }

    #[test]
    fn callback_requires_the_matching_state() {
        let pending = PendingAuthorization::new(provider(), 48123, "/oauth/callback").unwrap();
        let state = pending.state.clone();
        assert!(pending
            .callback(&format!("/oauth/callback?code=abc&state={state}"))
            .is_some());
        // Wrong state is not our callback.
        assert!(pending
            .callback("/oauth/callback?code=abc&state=other")
            .is_none());
        // Missing state too.
        assert!(pending.callback("/oauth/callback?code=abc").is_none());
        // A different path is ignored.
        assert!(pending
            .callback(&format!("/other?code=abc&state={state}"))
            .is_none());
        // Duplicate state is a redirect attack.
        assert!(pending
            .callback(&format!(
                "/oauth/callback?code=abc&state={state}&state={state}"
            ))
            .is_none());
    }

    #[test]
    fn callback_reports_a_denied_authorization() {
        let pending = PendingAuthorization::new(provider(), 48123, "/oauth/callback").unwrap();
        let state = pending.state.clone();
        let result = pending
            .callback(&format!(
                "/oauth/callback?error=access_denied&state={state}"
            ))
            .expect("our callback");
        assert!(result.is_err_and(|error| error.code() == "oauth_denied"));
    }

    #[test]
    fn callback_requires_a_code_when_not_denied() {
        let pending = PendingAuthorization::new(provider(), 48123, "/oauth/callback").unwrap();
        let state = pending.state.clone();
        let result = pending
            .callback(&format!("/oauth/callback?state={state}"))
            .expect("our callback");
        assert!(result.is_err());
    }

    #[test]
    fn provider_rejects_plain_http_endpoints() {
        let mut bad = provider();
        bad.authorize_url = "http://accounts.example.com/auth".into();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn loopback_endpoints_allow_only_plain_http_and_only_in_tests() {
        let mut local = provider();
        local.token_url = "http://127.0.0.1:9/token".into();
        assert!(
            local.validate().is_ok(),
            "tests may use an http loopback mock"
        );
        for scheme in ["ftp", "file", "ws", "gopher"] {
            let mut bad = provider();
            bad.token_url = format!("{scheme}://127.0.0.1:9/token");
            assert!(
                bad.validate().is_err(),
                "{scheme} on loopback must be refused"
            );
        }
        let mut other_host = provider();
        other_host.token_url = "http://localhost:9/token".into();
        assert!(other_host.validate().is_err());
    }

    #[test]
    fn provider_rejects_a_missing_client_id() {
        let mut bad = provider();
        bad.client_id = "  ".into();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn provider_rejects_empty_scopes() {
        let mut bad = provider();
        bad.scopes.clear();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn listener_binds_a_free_port_and_releases_it_on_drop() {
        let first = CallbackListener::bind(None, "/oauth/callback").unwrap();
        let port = first.port();
        assert!(port > 0);
        // A second listener must not reuse the same port while the first lives.
        let second = CallbackListener::bind(Some(port), "/oauth/callback").unwrap();
        assert_ne!(second.port(), port);
        drop(first);
        // Once released the preferred port is usable again.
        let third = CallbackListener::bind(Some(port), "/oauth/callback").unwrap();
        assert_eq!(third.port(), port);
    }

    #[test]
    fn listener_times_out_without_a_callback() {
        let listener = CallbackListener::bind(None, "/oauth/callback").unwrap();
        let pending =
            PendingAuthorization::new(provider(), listener.port(), "/oauth/callback").unwrap();
        let started = Instant::now();
        let error = listener
            .wait(&pending, Duration::from_millis(150), &|| false)
            .unwrap_err();
        assert_eq!(error.code(), "oauth_timeout");
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn listener_cancels_while_waiting() {
        let listener = CallbackListener::bind(None, "/oauth/callback").unwrap();
        let pending =
            PendingAuthorization::new(provider(), listener.port(), "/oauth/callback").unwrap();
        let error = listener
            .wait(&pending, Duration::from_secs(30), &|| true)
            .unwrap_err();
        assert_eq!(error.code(), "oauth_cancelled");
    }

    #[test]
    fn memory_store_round_trips_and_deletes() {
        let store = MemoryTokenStore::default();
        assert!(store.get("acct").unwrap().is_none());
        store.put("acct", "refresh-1").unwrap();
        assert_eq!(store.get("acct").unwrap().as_deref(), Some("refresh-1"));
        store.delete("acct").unwrap();
        assert!(store.get("acct").unwrap().is_none());
        // Deleting a missing entry is not an error.
        store.delete("acct").unwrap();
    }

    #[test]
    fn reserved_authorize_params_cannot_be_overridden() {
        let mut p = provider();
        p.extra_authorize_params = vec![
            ("access_type".into(), "offline".into()),
            // Attempts to hijack protocol parameters must be ignored.
            ("response_type".into(), "token".into()),
            ("client_id".into(), "evil".into()),
            ("redirect_uri".into(), "https://evil.example/cb".into()),
            ("state".into(), "fixed".into()),
            ("scope".into(), "drive".into()),
            ("code_challenge".into(), "x".into()),
            ("code_challenge_method".into(), "plain".into()),
            ("Code_Challenge_Method".into(), "plain".into()),
        ];
        let pending = PendingAuthorization::new(p, 48123, "/oauth/callback").unwrap();
        let url = pending.authorize_url();
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let value = |name: &str| {
            pairs
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(value("response_type"), ["code"]);
        assert_eq!(value("code_challenge_method"), ["S256"]);
        assert_ne!(value("client_id"), ["evil"]);
        assert_ne!(value("state"), ["fixed"]);
        assert_ne!(value("redirect_uri"), ["https://evil.example/cb"]);
        // Non-reserved extras still pass through.
        assert_eq!(value("access_type"), ["offline"]);
    }

    #[test]
    fn wrong_state_answers_rejected_but_keeps_the_flow_waiting() {
        let pending = PendingAuthorization::new(provider(), 48123, "/oauth/callback").unwrap();
        // A stale page's state is rejected for that request only.
        assert!(matches!(
            pending.inspect("/oauth/callback?code=x&state=stale"),
            CallbackOutcome::Rejected
        ));
        // A request for another path is not ours at all.
        assert!(matches!(
            pending.inspect("/other?code=x"),
            CallbackOutcome::NotOurs
        ));
        // The flow still accepts the real callback afterwards.
        let state = pending.state.clone();
        assert!(matches!(
            pending.inspect(&format!("/oauth/callback?code=ok&state={state}")),
            CallbackOutcome::Finished(Ok(_))
        ));
    }

    #[test]
    fn a_new_flow_cancels_the_previous_one() {
        let slot = FlowSlot::new();
        let first = slot.begin();
        assert!(!first.is_cancelled());
        let second = slot.begin();
        assert!(
            first.is_cancelled(),
            "starting a flow cancels the previous one"
        );
        assert!(!second.is_cancelled());
        // Releasing the superseded token must not free the new one.
        slot.release(&first);
        let third = slot.begin();
        assert!(
            second.is_cancelled(),
            "the slot still belonged to the second flow"
        );
        assert!(!third.is_cancelled());
    }

    #[test]
    fn releasing_the_owner_clears_the_slot() {
        let slot = FlowSlot::new();
        let token = slot.begin();
        slot.release(&token);
        let next = slot.begin();
        assert!(!next.is_cancelled(), "a released slot starts clean");
    }

    #[test]
    fn expiry_is_skewed_back_by_a_minute() {
        let now = chrono::Utc::now().timestamp();
        let at = AuthorizedTokens::expiry_from(3600);
        // 3600s lifetime minus the 60s skew, within a couple of seconds of test time.
        assert!(
            (at - (now + 3540)).abs() <= 3,
            "expires_at {at} vs {}",
            now + 3540
        );
        // A lifetime shorter than the skew never goes negative.
        assert!(AuthorizedTokens::expiry_from(10) >= now - 60);
    }

    #[test]
    fn callback_paths_are_normalized() {
        assert_eq!(
            normalize_callback_path("/oauth/callback"),
            "/oauth/callback"
        );
        assert_eq!(normalize_callback_path("oauth/callback"), "/oauth/callback");
        assert_eq!(normalize_callback_path("  "), "/callback");
    }

    #[test]
    fn json_path_reads_nested_labels() {
        let value = serde_json::json!({"email": "a@b.c", "user": {"id": 42}});
        assert_eq!(json_path(&value, "email").as_deref(), Some("a@b.c"));
        assert_eq!(json_path(&value, "user.id").as_deref(), Some("42"));
        assert!(json_path(&value, "missing").is_none());
    }

    #[test]
    fn token_diagnostic_redacts_unrecognized_provider_text() {
        let known = OAuthFailure {
            error: "invalid_grant".into(),
            error_description: Some("Malformed auth code.".into()),
        };
        assert_eq!(
            known.safe_diagnostic(),
            ("invalid_grant", "Malformed auth code")
        );
        let untrusted = OAuthFailure {
            error: "arbitrary provider data".into(),
            error_description: Some("Malformed auth code: example-sensitive-value".into()),
        };
        assert_eq!(
            untrusted.safe_diagnostic(),
            ("other", "redacted (unrecognized provider text)")
        );
    }
}
