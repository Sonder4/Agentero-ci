//! Backend-agnostic storage contract (Strategy): every backend implements
//! [`RemoteStore`], the engine is generic over it, and [`SyncStore`] is the
//! single composition point that picks a concrete client from the config at
//! runtime. Adding a backend = one new client module implementing the trait
//! + one enum variant.
//!
//! The engine-facing surface is deliberately narrow: `get` (with etag) and
//! conditional `put` carry the whole CAS protocol; `ensure_root` and the
//! conditional-write probe exist for `sync_configure`'s connection test.

use crate::error::AppError;
use crate::features::sync::agentero::AgenteroClient;
use crate::features::sync::config::{SyncBackendConfig, SyncBackendKind};
use crate::features::sync::google_drive::GoogleDriveStore;
use crate::features::sync::s3::S3Client;
use crate::features::sync::webdav::WebdavClient;
use std::future::Future;
use std::path::Path;

pub enum PutCondition {
    /// Create-only (`If-None-Match: *`).
    IfNoneMatch,
    /// Replace-only when unchanged (`If-Match: <etag>`).
    IfMatch(String),
    /// Plain PUT, no precondition. Only the opt-in degraded protocol may use
    /// it, and only for keys whose safety does not rest on CAS (the HEAD
    /// publish under the publish lock, and first-contact `vault.json` with
    /// read-back verification). Content-addressed blobs and unique-key
    /// manifests keep `IfNoneMatch` even in degraded mode: ignoring servers
    /// treat it as a plain PUT, enforcing servers save re-uploads.
    Unconditional,
}

impl PutCondition {
    pub(super) fn header(self) -> Result<Option<(&'static str, String)>, AppError> {
        match self {
            Self::Unconditional => Ok(None),
            Self::IfNoneMatch => Ok(Some(("If-None-Match", "*".into()))),
            Self::IfMatch(tag)
                if tag
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                    .is_some_and(|opaque| {
                        opaque
                            .bytes()
                            .all(|byte| byte == 0x21 || (0x23..=0x7e).contains(&byte))
                    }) =>
            {
                Ok(Some(("If-Match", tag)))
            }
            Self::IfMatch(_) => Err(AppError::message("remote did not supply a strong ETag")),
        }
    }
}

/// Outcome of a degraded-mode publish-lock attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum LockOutcome {
    /// This device holds the lock and may publish HEAD. `since` is taken
    /// before the acquisition's first request, so the lock is never older
    /// than the caller believes.
    Acquired { since: std::time::Instant },
    /// Another device holds a live lock; back off and retry.
    Busy,
    /// The backend has no publish-lock implementation (only WebDAV does in
    /// phase 1); degraded sync must not run against it.
    Unsupported,
}

/// How long a publish lock stays valid without a release. The hold window is
/// only a few requests (re-read HEAD, publish, read back), so no refresh is
/// needed; a holder that exceeds this aborts its pass instead of publishing.
pub(crate) const PUBLISH_LOCK_TTL_SECS: i64 = 90;

pub(super) async fn probe_conditions(
    store: &impl RemoteStore,
    key: &str,
) -> Result<bool, AppError> {
    if store.put(key, vec![1], PutCondition::IfNoneMatch).await? != PutOutcome::Ok {
        return Ok(false);
    }
    let Some((_, tag)) = store.get(key).await? else {
        return Ok(false);
    };
    if store.put(key, vec![2], PutCondition::IfNoneMatch).await? != PutOutcome::PreconditionFailed
        || store
            .put(key, vec![2], PutCondition::IfMatch(tag.clone()))
            .await?
            != PutOutcome::Ok
    {
        return Ok(false);
    }
    Ok(
        store.put(key, vec![3], PutCondition::IfMatch(tag)).await?
            == PutOutcome::PreconditionFailed,
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum PutOutcome {
    Ok,
    /// The conditional write lost a race (412) — caller decides how to retry.
    PreconditionFailed,
}

/// The storage operations the sync engine relies on. Futures are `Send` so
/// generic engine functions stay usable from Tauri commands.
pub trait RemoteStore: Send + Sync {
    /// Verify credentials and that the store root is usable; backends that
    /// can (WebDAV) create the configured root when missing.
    fn ensure_root(&self) -> impl Future<Output = Result<(), AppError>> + Send;
    /// GET an object. `None` on 404; otherwise `(body, etag)`.
    fn get(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<(Vec<u8>, String)>, AppError>> + Send;
    fn put(
        &self,
        key: &str,
        body: Vec<u8>,
        condition: PutCondition,
    ) -> impl Future<Output = Result<PutOutcome, AppError>> + Send;
    /// Connection-test probe: whether conditional PUTs actually enforce. A
    /// store whose GET carries no strong ETag cannot express `If-Match`, so
    /// it reports `false` rather than failing.
    fn probe_conditional_writes(&self) -> impl Future<Output = Result<bool, AppError>> + Send;
    /// Degraded-mode publish lock: try to become the sole HEAD publisher.
    /// Default: unsupported. Only WebDAV implements it (phase 1); the engine
    /// refuses degraded sync on backends that answer `Unsupported`.
    fn try_acquire_publish_lock(
        &self,
        _device_id: &str,
    ) -> impl Future<Output = Result<LockOutcome, AppError>> + Send {
        async { Ok(LockOutcome::Unsupported) }
    }
    /// Best-effort release of this device's publish lock. TTL covers crashes;
    /// a failed release must never fail the pass that already published.
    fn release_publish_lock(
        &self,
        _device_id: &str,
    ) -> impl Future<Output = Result<(), AppError>> + Send {
        async { Ok(()) }
    }
}

/// Runtime selection between the compiled-in backends.
pub(super) enum SyncStore {
    S3(S3Client),
    Webdav(WebdavClient),
    /// Boxed: the Drive client carries token state and is several times the
    /// size of the other backends (clippy::large_enum_variant).
    GoogleDrive(Box<GoogleDriveStore>),
    Agentero(AgenteroClient),
}

impl SyncStore {
    pub(super) fn new(cfg: &SyncBackendConfig, vault: &Path) -> Result<Self, AppError> {
        match cfg.backend {
            SyncBackendKind::S3 => Ok(Self::S3(S3Client::new(cfg)?)),
            SyncBackendKind::Webdav => Ok(Self::Webdav(WebdavClient::new(cfg)?)),
            SyncBackendKind::GoogleDrive => {
                Ok(Self::GoogleDrive(Box::new(GoogleDriveStore::new(cfg)?)))
            }
            SyncBackendKind::Agentero => Ok(Self::Agentero(AgenteroClient::new(cfg, vault)?)),
            SyncBackendKind::Git => Err(AppError::message(
                "git sync does not use the blob/manifest store",
            )),
        }
    }
}

impl RemoteStore for SyncStore {
    async fn ensure_root(&self) -> Result<(), AppError> {
        match self {
            Self::S3(c) => c.ensure_root().await,
            Self::Webdav(c) => c.ensure_root().await,
            Self::GoogleDrive(c) => c.ensure_root().await,
            Self::Agentero(c) => c.ensure_root().await,
        }
    }

    async fn get(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, AppError> {
        match self {
            Self::S3(c) => c.get(key).await,
            Self::Webdav(c) => c.get(key).await,
            Self::GoogleDrive(c) => c.get(key).await,
            Self::Agentero(c) => c.get(key).await,
        }
    }

    async fn put(
        &self,
        key: &str,
        body: Vec<u8>,
        condition: PutCondition,
    ) -> Result<PutOutcome, AppError> {
        match self {
            Self::S3(c) => c.put(key, body, condition).await,
            Self::Webdav(c) => c.put(key, body, condition).await,
            Self::GoogleDrive(c) => c.put(key, body, condition).await,
            Self::Agentero(c) => c.put(key, body, condition).await,
        }
    }

    async fn probe_conditional_writes(&self) -> Result<bool, AppError> {
        match self {
            Self::S3(c) => c.probe_conditional_writes().await,
            Self::Webdav(c) => c.probe_conditional_writes().await,
            Self::GoogleDrive(c) => c.probe_conditional_writes().await,
            Self::Agentero(c) => c.probe_conditional_writes().await,
        }
    }

    async fn try_acquire_publish_lock(&self, device_id: &str) -> Result<LockOutcome, AppError> {
        match self {
            Self::Webdav(c) => c.try_acquire_publish_lock(device_id).await,
            _ => Ok(LockOutcome::Unsupported),
        }
    }

    async fn release_publish_lock(&self, device_id: &str) -> Result<(), AppError> {
        match self {
            Self::Webdav(c) => c.release_publish_lock(device_id).await,
            _ => Ok(()),
        }
    }
}

// ---- HTTP plumbing shared by the backend clients -------------------------
//
// One retry loop and one error formatter, so a backend client only decides
// how to build its authenticated request.

/// Connect timeout for the S3, WebDAV and Agentero clients.
pub(crate) const SYNC_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// Longest wait for the next chunk of a response on requests without an
/// upload body. reqwest also runs this timer while a request body is being
/// written (measured in `read_timeout_cuts_off_a_slow_upload`), so uploads
/// use [`sync_upload_client`] instead.
pub(crate) const SYNC_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
/// Slowest upload rate a PUT is given time for, in bytes per second.
const SYNC_MIN_UPLOAD_RATE: u64 = 32 * 1024;
/// Fixed allowance on top of the size-based upload time: server processing
/// and the response.
const SYNC_UPLOAD_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

/// The HTTP client the S3, WebDAV and Agentero stores share for requests
/// without an upload body: the app proxy settings plus connect and read
/// timeouts.
pub(crate) fn sync_http_client() -> Result<reqwest::Client, AppError> {
    crate::http::client_builder()
        .connect_timeout(SYNC_CONNECT_TIMEOUT)
        .read_timeout(SYNC_READ_TIMEOUT)
        .build()
        .map_err(|e| AppError::message(e.to_string()))
}

/// Client for PUTs with a body: no read timeout (it would fire while a slow
/// upload is still sending), a per-request total timeout from
/// [`upload_timeout`] instead.
pub(crate) fn sync_upload_client() -> Result<reqwest::Client, AppError> {
    crate::http::client_builder()
        .connect_timeout(SYNC_CONNECT_TIMEOUT)
        .build()
        .map_err(|e| AppError::message(e.to_string()))
}

/// Total time allowed for uploading `bytes`: the size at
/// [`SYNC_MIN_UPLOAD_RATE`] plus [`SYNC_UPLOAD_GRACE`].
pub(crate) fn upload_timeout(bytes: usize) -> std::time::Duration {
    SYNC_UPLOAD_GRACE + std::time::Duration::from_secs(bytes as u64 / SYNC_MIN_UPLOAD_RATE)
}

/// Start a request on the right client: a PUT with a body goes through
/// `upload` with a size-based timeout, everything else through `http`.
pub(crate) fn sync_request(
    http: &reqwest::Client,
    upload: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    body_len: usize,
) -> reqwest::RequestBuilder {
    if method == reqwest::Method::PUT && body_len > 0 {
        upload
            .request(method, url)
            .timeout(upload_timeout(body_len))
    } else {
        http.request(method, url)
    }
}

/// Never replay a conditional PUT after a transport error: a lost success
/// response followed by a 412 is not evidence that another writer won.
///
/// Logs and errors name only the host and path of `url`: no userinfo, no
/// query (a presigned or tokenized query must not reach the log).
pub(crate) async fn send_with_retries(
    method: &reqwest::Method,
    url: &str,
    build: impl Fn() -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, AppError> {
    let target = url_for_log(url);
    let mut last_err = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(200 * attempt as u64)).await;
        }
        match build().send().await {
            Ok(resp) => return Ok(resp),
            Err(e) if method != reqwest::Method::PUT && (e.is_connect() || e.is_request()) => {
                let e = e.without_url();
                log::warn!(
                    target: "agentero::sync",
                    "{method} {target} attempt {}: {}",
                    attempt + 1,
                    error_chain(&e)
                );
                last_err = Some(e);
            }
            Err(e) => {
                return Err(AppError::message(format!(
                    "{method} {target}: {}",
                    error_chain(&e.without_url())
                )))
            }
        }
    }
    let e = last_err.expect("loop sets last_err before exiting");
    Err(AppError::message(format!(
        "{method} {target}: {}",
        error_chain(&e)
    )))
}

/// `host[:port]/path` of a request URL, for logs and error messages.
pub(crate) fn url_for_log(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(parsed) => {
            let host = parsed.host_str().unwrap_or_default();
            match parsed.port() {
                Some(port) => format!("{host}:{port}{}", parsed.path()),
                None => format!("{host}{}", parsed.path()),
            }
        }
        Err(_) => "<invalid url>".into(),
    }
}

/// Turn a non-success response into an error with a short body excerpt.
pub(crate) async fn check(
    resp: reqwest::Response,
    op: &str,
    key: &str,
) -> Result<reqwest::Response, AppError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    let detail: String = body.chars().take(300).collect();
    Err(AppError::message(format!("{op} {key}: {status} {detail}")))
}

/// The entity tag (quoted or bare) as the server spelled it, or "".
pub(crate) fn etag_of(resp: &reqwest::Response) -> String {
    resp.headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// reqwest's `Display` stops at the first source; walk the chain so transport
/// failures surface their real cause (connection reset, timeout, …).
pub(crate) fn error_chain(err: &reqwest::Error) -> String {
    let mut out = err.to_string();
    let mut source = std::error::Error::source(err);
    while let Some(s) = source {
        out.push_str(&format!(": {s}"));
        source = s.source();
    }
    out
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Loopback server for one request: drains the body `chunk` bytes at a
    /// time with `pause` between reads, then answers `201`. Returns the URL
    /// and a handle resolving to the number of body bytes it read.
    async fn slow_sink(
        chunk: usize,
        pause: std::time::Duration,
    ) -> (String, tokio::task::JoinHandle<usize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; chunk];
            let mut raw = Vec::new();
            let (head_end, length) = loop {
                let n = sock.read(&mut buf).await.unwrap();
                assert!(n > 0, "client closed before sending headers");
                raw.extend_from_slice(&buf[..n]);
                if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..i]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (i + 4, length);
                }
            };
            let mut body = raw.len() - head_end;
            while body < length {
                tokio::time::sleep(pause).await;
                match sock.read(&mut buf).await {
                    Ok(0) | Err(_) => return body,
                    Ok(n) => body += n,
                }
            }
            let _ = sock
                .write_all(
                    b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            body
        });
        (format!("http://{addr}/blob"), task)
    }

    /// 67 measurement: reqwest's `read_timeout` also runs while the request
    /// body is being written, so an upload that keeps making progress but
    /// lasts longer than the timeout fails with "operation timed out". With
    /// the 60 s production value this cuts off any blob upload over 60 s.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn read_timeout_cuts_off_a_slow_upload() {
        let (url, server) = slow_sink(256 * 1024, std::time::Duration::from_millis(40)).await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .read_timeout(std::time::Duration::from_millis(500))
            .build()
            .unwrap();
        let result = client
            .put(&url)
            .body(vec![0u8; 24 * 1024 * 1024])
            .send()
            .await;
        let _ = server.await;
        let error = result.expect_err("a slow upload outlived read_timeout");
        assert!(error.is_timeout(), "{}", super::error_chain(&error));
    }

    /// The upload path (no read timeout, size-based total timeout) lets the
    /// same slow upload finish.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn upload_client_lets_a_slow_upload_finish() {
        let (url, server) = slow_sink(256 * 1024, std::time::Duration::from_millis(40)).await;
        let size = 24 * 1024 * 1024;
        let upload = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(super::SYNC_CONNECT_TIMEOUT)
            .build()
            .unwrap();
        let other = reqwest::Client::builder()
            .no_proxy()
            .read_timeout(std::time::Duration::from_millis(500))
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let response = super::sync_request(&other, &upload, reqwest::Method::PUT, &url, size)
            .body(vec![0u8; size])
            .send()
            .await
            .unwrap_or_else(|e| panic!("{}", super::error_chain(&e)));
        assert_eq!(response.status(), 201);
        assert!(started.elapsed() > std::time::Duration::from_millis(500));
        assert_eq!(server.await.unwrap(), size);
    }

    #[test]
    fn upload_timeout_grows_with_size() {
        assert_eq!(upload_timeout_secs(0), 60);
        // 64 MiB at 32 KiB/s is 2048 s, plus the 60 s grace.
        assert_eq!(upload_timeout_secs(64 * 1024 * 1024), 2108);
    }

    fn upload_timeout_secs(bytes: usize) -> u64 {
        super::upload_timeout(bytes).as_secs()
    }
}
