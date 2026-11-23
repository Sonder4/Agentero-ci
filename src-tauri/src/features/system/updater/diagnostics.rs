use std::error::Error as _;

use reqwest_updater::{Client, ClientBuilder};
use tauri_plugin_updater::Error;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    HttpStatus(u16),
    Timeout,
    Connect,
    Tls,
    RedirectRejected,
    InvalidManifest,
    Signature,
    Other,
}

impl Reason {
    pub(super) fn no_release(self, stable: bool) -> bool {
        stable && self == Self::HttpStatus(404)
    }

    pub(super) fn label(self) -> String {
        match self {
            Self::HttpStatus(code) => format!("http_status={code}"),
            Self::Timeout => "reason=timeout".into(),
            Self::Connect => "reason=connect/dns".into(),
            Self::Tls => "reason=tls".into(),
            Self::RedirectRejected => "reason=redirect_rejected".into(),
            Self::InvalidManifest => "reason=invalid_manifest".into(),
            Self::Signature => "reason=signature".into(),
            Self::Other => "reason=other".into(),
        }
    }
}

pub(super) fn request_reason(error: &reqwest_updater::Error) -> Reason {
    if let Some(status) = error.status() {
        return Reason::HttpStatus(status.as_u16());
    }
    if error.is_timeout() {
        return Reason::Timeout;
    }
    if error.is_redirect() {
        return Reason::RedirectRejected;
    }
    let mut source = error.source();
    while let Some(cause) = source {
        let tls = cause.is::<rustls::Error>()
            || cause
                .downcast_ref::<std::io::Error>()
                .and_then(std::io::Error::get_ref)
                .is_some_and(|inner| inner.is::<rustls::Error>());
        // Some connector layers stringify the rustls error. Inspect only to
        // classify it; never return/log the source text (it may contain a URL).
        let detail = cause.to_string().to_ascii_lowercase();
        if tls
            || [
                "tls handshake",
                "invalid peer certificate",
                "certificate verify failed",
                "received corrupt message",
                "invalidcontenttype",
                "tls alert",
            ]
            .iter()
            .any(|kind| detail.contains(kind))
        {
            return Reason::Tls;
        }
        source = cause.source();
    }
    if error.is_connect() {
        Reason::Connect
    } else if error.is_decode() {
        Reason::InvalidManifest
    } else {
        Reason::Other
    }
}

pub(super) fn updater_reason(error: &Error) -> Reason {
    match error {
        Error::Reqwest(error) => request_reason(error),
        Error::Serialization(_)
        | Error::Semver(_)
        | Error::ReleaseNotFound
        | Error::TargetNotFound(_)
        | Error::TargetsNotFound(_) => Reason::InvalidManifest,
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => Reason::Signature,
        _ => Reason::Other,
    }
}

pub(super) fn secure_client(client: ClientBuilder) -> ClientBuilder {
    client
        .https_only(true)
        .redirect(reqwest_updater::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 8 && super::policy::allowed_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("updater redirect rejected")
            }
        }))
}

// The plugin discards non-success status codes as ReleaseNotFound. Fetch once
// here, then let restore_update apply its normal target/version selection.
pub(super) async fn manifest(
    client: &Client,
    endpoint: &Url,
) -> Result<Option<serde_json::Value>, Reason> {
    let response = client
        .get(endpoint.clone())
        .header(reqwest_updater::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|error| request_reason(&error))?;
    if response.status() == reqwest_updater::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(Reason::HttpStatus(response.status().as_u16()));
    }
    response
        .json()
        .await
        .map(Some)
        .map_err(|error| request_reason(&error))
}
