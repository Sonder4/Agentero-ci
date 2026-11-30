//! Minimal WebDAV client — exactly what sync needs and nothing more: GET /
//! conditional PUT / DELETE / MKCOL, over Basic auth (works with Nutstore
//! app passwords, Nextcloud app tokens and NAS deployments alike).
//! Implements the [`RemoteStore`] contract; retry/error plumbing is shared
//! in `store.rs`.
//!
//! The HEAD protocol requires conditional writes. The opt-in journal writes
//! immutable records and blobs with plain PUT in a separate store.

use crate::error::AppError;
use crate::features::sync::config::{normalize_webdav_url, SyncBackendConfig};
use crate::features::sync::store::{
    check, etag_of, send_with_retries, LockOutcome, PutCondition, PutOutcome, RemoteStore,
    PUBLISH_LOCK_TTL_SECS,
};
use std::collections::{BTreeSet, HashSet};
use std::sync::Mutex;

const PROPFIND_BODY: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#;

// A provider may return 750 rows including the collection itself with no
// continuation marker. The boundary applies to each directory independently.
pub(super) const JOURNAL_LIST_LIMIT: usize = 749;

/// Lock listing asks for the server clock (`getlastmodified`) so arbitration
/// never depends on client clock skew.
const PROPFIND_LOCKS_BODY: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:getlastmodified/><d:resourcetype/></d:prop></d:propfind>"#;

pub struct WebdavClient {
    http: reqwest::Client,
    /// PUTs with a body: no read timeout, size-based total timeout.
    upload_http: reqwest::Client,
    /// `scheme://host[:port]` of the configured server directory URL.
    origin: String,
    /// Directory path segments below the origin, e.g. `["dav", "agentero"]`.
    dir: Vec<String>,
    username: String,
    password: String,
    /// Directory paths (decoded, `dav/agentero/blobs`) known to exist this
    /// session — WebDAV needs an explicit MKCOL before the first PUT into
    /// a directory, and the layout only ever uses a handful of them.
    known_dirs: Mutex<HashSet<String>>,
    /// Nonce written into the publish lock this client currently holds.
    lock_nonce: Mutex<Option<String>>,
}

impl WebdavClient {
    pub(super) async fn journal_put(&self, key: &str, body: Vec<u8>) -> Result<(), AppError> {
        self.ensure_parent_dirs(key).await?;
        let response = self
            .send(reqwest::Method::PUT, &self.url_for(key)?, &[], body)
            .await?;
        check(response, "PUT", key).await.map(|_| ())
    }

    /// Only the successful creator of this collection may initialize vault.json.
    pub(super) async fn create_journal(&self) -> Result<(), AppError> {
        if !self.list_collection("").await?.is_empty() {
            return Err(AppError::message(
                "initialize the WebDAV journal in an empty directory",
            ));
        }
        let url = format!("{}/", self.url_for("manifests")?);
        let response = self.send(method("MKCOL")?, &url, &[], Vec::new()).await?;
        if response.status() != reqwest::StatusCode::CREATED {
            return Err(AppError::message(format!(
                "journal initialization did not acquire the collection ({})",
                response.status()
            )));
        }
        Ok(())
    }

    pub(super) async fn list_journal_records(&self) -> Result<BTreeSet<String>, AppError> {
        let invalid = || AppError::message("unexpected WebDAV journal entry");
        let mut records = BTreeSet::new();
        for bucket in self.list_collection("manifests").await? {
            if bucket.len() != 1 || !bucket.bytes().all(lower_hex) {
                return Err(invalid());
            }
            for name in self.list_collection(&format!("manifests/{bucket}")).await? {
                let id = name
                    .strip_suffix(".json")
                    .filter(|id| {
                        id.starts_with(&bucket) && id.len() == 64 && id.bytes().all(lower_hex)
                    })
                    .ok_or_else(invalid)?;
                records.insert(id.to_owned());
            }
        }
        Ok(records)
    }

    pub(super) async fn test_journal(&self) -> Result<(), AppError> {
        self.list_journal_records().await?;
        let key = format!(".sync-probe-{}", uuid::Uuid::new_v4().simple());
        self.journal_put(&key, b"journal".to_vec()).await?;
        let read = self.get(&key).await;
        self.delete(&key).await?;
        if read?.is_none_or(|(body, _)| body != b"journal") {
            return Err(AppError::message(
                "WebDAV journal probe could not read its upload",
            ));
        }
        Ok(())
    }

    pub(super) async fn journal_record(
        &self,
        key: &str,
        limit: usize,
    ) -> Result<Vec<u8>, AppError> {
        let response = self
            .send(reqwest::Method::GET, &self.url_for(key)?, &[], Vec::new())
            .await?;
        read_limited(check(response, "GET", key).await?, limit).await
    }

    async fn list_collection(&self, key: &str) -> Result<BTreeSet<String>, AppError> {
        let url = format!("{}/", self.url_for(key)?.trim_end_matches('/'));
        let response = self
            .send(
                method("PROPFIND")?,
                &url,
                &[("Depth", "1".into())],
                PROPFIND_BODY.to_vec(),
            )
            .await?;
        if response.status() != reqwest::StatusCode::MULTI_STATUS {
            return Err(AppError::message(format!(
                "incomplete WebDAV listing ({})",
                response.status()
            )));
        }
        let bytes = read_limited(response, 4 * 1024 * 1024).await?;
        collection_entries(&url, &bytes)
    }

    pub fn new(cfg: &SyncBackendConfig) -> Result<Self, AppError> {
        // `normalized()` only runs on save; re-normalize so configs persisted
        // before the Jianguoyun-root expansion exist are healed on read.
        let mut url = url::Url::parse(&normalize_webdav_url(&cfg.webdav_url))
            .map_err(|e| AppError::message(format!("invalid WebDAV URL: {e}")))?;
        // Credentials travel only as Basic auth from the username and password
        // fields. Drop any `user:pass@` so request URLs, logs and errors never
        // carry it (validate() rejects such URLs on save).
        let _ = url.set_username("");
        let _ = url.set_password(None);
        // `scheme://host[:port]` without the path or query.
        let origin = url[..url::Position::BeforePath].to_string();
        let dir = url
            .path()
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .collect();
        Ok(Self {
            http: super::store::sync_http_client()?,
            upload_http: super::store::sync_upload_client()?,
            origin,
            dir,
            username: cfg.webdav_username.trim().to_string(),
            password: cfg.webdav_password.clone(),
            known_dirs: Mutex::new(HashSet::new()),
            lock_nonce: Mutex::new(None),
        })
    }

    /// DELETE an object. 404 counts as success (idempotent cleanup).
    async fn delete(&self, key: &str) -> Result<(), AppError> {
        let resp = self
            .send(method("DELETE")?, &self.url_for(key)?, &[], Vec::new())
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        check(resp, "DELETE", key).await.map(|_| ())
    }

    /// Decoded directory paths from the origin down to the configured dir.
    fn dir_paths(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.dir.len());
        let mut acc = String::new();
        for seg in &self.dir {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            out.push(acc.clone());
        }
        out
    }

    /// Create every not-yet-known directory of `dirs` (ancestors first).
    async fn mkcol_dirs(&self, dirs: &[String]) -> Result<(), AppError> {
        let mkcol = method("MKCOL")?;
        for dir in dirs {
            if dir.is_empty() || self.dir_known(dir) {
                continue;
            }
            // Trailing slash: the canonical collection form.
            let url = format!("{}/", self.url_for_dir(dir)?);
            let resp = self.send(mkcol.clone(), &url, &[], Vec::new()).await?;
            let status = resp.status();
            if status.is_success()
                || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
                || status == reqwest::StatusCode::FORBIDDEN
            {
                // 405 = exists. 403 = exists but protected (Nutstore answers
                // MKCOL on its `/dav` root with OperationNotAllowed); a truly
                // read-only location fails loudly on the next PUT instead.
                if let Ok(mut set) = self.known_dirs.lock() {
                    set.insert(dir.clone());
                }
                continue;
            }
            return check(resp, "MKCOL", dir).await.map(|_| ());
        }
        Ok(())
    }

    async fn ensure_parent_dirs(&self, key: &str) -> Result<(), AppError> {
        let segs: Vec<&str> = key.split('/').filter(|s| !s.is_empty()).collect();
        let mut dirs = self.dir_paths();
        let mut acc = dirs.last().cloned().unwrap_or_default();
        for seg in &segs[..segs.len().saturating_sub(1)] {
            if acc.is_empty() {
                acc = (*seg).to_string();
            } else {
                acc = format!("{acc}/{seg}");
            }
            dirs.push(acc.clone());
        }
        // The longest needed directory existing implies its ancestors do too.
        if dirs.last().map(|d| self.dir_known(d)).unwrap_or(true) {
            return Ok(());
        }
        self.mkcol_dirs(&dirs).await
    }

    fn remember_dirs(&self, dirs: &[String]) {
        if let Ok(mut set) = self.known_dirs.lock() {
            set.extend(dirs.iter().cloned());
        }
    }

    fn dir_known(&self, dir: &str) -> bool {
        self.known_dirs
            .lock()
            .map(|set| set.contains(dir))
            .unwrap_or(false)
    }

    /// URL of the configured server directory (collection form).
    fn dir_url(&self) -> Result<String, AppError> {
        Ok(format!("{}/", self.url_for_dir(&self.dir.join("/"))?))
    }

    /// URL of a decoded directory path relative to the origin.
    fn url_for_dir(&self, dir: &str) -> Result<String, AppError> {
        let mut url = self.origin.clone();
        push_segments(&mut url, dir)?;
        Ok(url)
    }

    /// URL of a store key (`blobs/ab/<sha>` → origin + dir + segments).
    /// `""` names the configured directory itself.
    fn url_for(&self, key: &str) -> Result<String, AppError> {
        let mut url = self.url_for_dir(&self.dir.join("/"))?;
        push_segments(&mut url, key)?;
        Ok(url)
    }

    /// Send one authenticated request; transport-level retries live in
    /// `send_with_retries`.
    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> Result<reqwest::Response, AppError> {
        send_with_retries(&method, url, || {
            let mut req = super::store::sync_request(
                &self.http,
                &self.upload_http,
                method.clone(),
                url,
                body.len(),
            )
            .basic_auth(&self.username, Some(&self.password));
            for (name, value) in headers {
                req = req.header(*name, value.clone());
            }
            if !body.is_empty() || method == reqwest::Method::PUT {
                req = req.body(body.clone());
            }
            req
        })
        .await
    }
}

impl RemoteStore for WebdavClient {
    /// Connection test: PROPFIND the configured directory, creating it (and
    /// its parents) when missing so users can point at one that does not
    /// exist yet. Auth failures surface as errors from `check`.
    async fn ensure_root(&self) -> Result<(), AppError> {
        let resp = self
            .send(
                method("PROPFIND")?,
                &self.dir_url()?,
                &[("Depth", "0".to_string())],
                PROPFIND_BODY.to_vec(),
            )
            .await?;
        match resp.status() {
            reqwest::StatusCode::MULTI_STATUS => {
                self.remember_dirs(&self.dir_paths());
                Ok(())
            }
            reqwest::StatusCode::NOT_FOUND => self.mkcol_dirs(&self.dir_paths()).await,
            _ => check(resp, "PROPFIND", &self.dir.join("/"))
                .await
                .map(|_| ()),
        }
    }

    /// GET an object. `None` on 404; otherwise `(body, etag)`.
    async fn get(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, AppError> {
        let resp = self
            .send(method("GET")?, &self.url_for(key)?, &[], Vec::new())
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let resp = check(resp, "GET", key).await?;
        let etag = etag_of(&resp);
        let body = resp
            .bytes()
            .await
            .map_err(|e| AppError::message(format!("GET {key}: {e}")))?;
        Ok(Some((body.to_vec(), etag)))
    }

    async fn put(
        &self,
        key: &str,
        body: Vec<u8>,
        condition: PutCondition,
    ) -> Result<PutOutcome, AppError> {
        self.ensure_parent_dirs(key).await?;
        let headers: Vec<(&str, String)> = condition.header()?.into_iter().collect();
        let resp = self
            .send(method("PUT")?, &self.url_for(key)?, &headers, body)
            .await?;
        if resp.status() == reqwest::StatusCode::PRECONDITION_FAILED {
            return Ok(PutOutcome::PreconditionFailed);
        }
        check(resp, "PUT", key).await?;
        Ok(PutOutcome::Ok)
    }

    async fn probe_conditional_writes(&self) -> Result<bool, AppError> {
        let key = format!(".sync-probe-{}", uuid::Uuid::new_v4().simple());
        let result = super::store::probe_conditions(self, &key).await;
        let cleanup = self.delete(&key).await;
        result.and_then(|supported| cleanup.map(|_| supported))
    }

    /// Joplin-style soft lock: PUT this device's lock file, list `locks/`,
    /// and let arbitration (oldest live lock wins) decide the holder. Only
    /// needs GET, PUT and PROPFIND, which work on servers that ignore
    /// conditional headers (fnOS built-in WebDAV).
    ///
    /// `getlastmodified` has one-second precision, so a provisional winner
    /// waits past that second and must win a second listing too. Seeing any
    /// other live lock within a second of its own there is a tie: both sides
    /// release and retry after a jittered backoff instead of trusting the id
    /// order.
    async fn try_acquire_publish_lock(&self, device_id: &str) -> Result<LockOutcome, AppError> {
        // Age the lock from before every round trip below, so the engine's
        // TTL/2 guard never trusts a lock file older than it believes.
        let since = std::time::Instant::now();
        let key = lock_key(device_id)?;
        self.ensure_parent_dirs(&key).await?;
        // Another copy of this vault on this installation has the same
        // device id. Never overwrite its live lock: wait until it is released
        // or expires. A lock this client left behind in a crash blocks the
        // same way, for at most `PUBLISH_LOCK_TTL_SECS`.
        if self.own_id_lock_live(&key).await? {
            log::info!(
                target: "agentero::sync",
                "publish lock {key} is held by another copy of this vault; backing off"
            );
            return Ok(LockOutcome::Busy);
        }
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let body = serde_json::to_vec(&LockInfo {
            device_id: device_id.to_string(),
            acquired_at: crate::time::now_rfc3339_millis(),
            nonce: nonce.clone(),
        })?;
        let put_started = std::time::Instant::now();
        self.put(&key, body, PutCondition::Unconditional).await?;
        // A slow server may list a competing PUT late: wait at least twice
        // as long as our own PUT took.
        let confirm_delay = LOCK_CONFIRM_DELAY.max(put_started.elapsed() * 2);
        let confirmation = match self.lock_winner(device_id).await {
            Ok(true) => {
                tokio::time::sleep(confirm_delay).await;
                self.confirm_lock(device_id).await
            }
            Ok(false) => Ok(Confirmation::Lost),
            Err(e) => Err(e),
        };
        // Winning the listings only proves a lock file with this device id
        // is oldest. It must still hold this acquisition's nonce.
        let owner = match confirmation {
            Ok(Confirmation::Won) => self.get(&key).await.map(|current| {
                Some(lock_owner(
                    current.as_ref().map(|(b, _)| b.as_slice()),
                    &nonce,
                ))
            }),
            Ok(Confirmation::Tie) => {
                log::info!(
                    target: "agentero::sync",
                    "publish lock {key} tied with another device's lock; releasing and retrying"
                );
                Ok(None)
            }
            Ok(Confirmation::Lost) => Ok(None),
            Err(e) => Err(e),
        };
        match owner {
            Ok(Some(LockOwner::Mine)) => {
                if let Ok(mut held) = self.lock_nonce.lock() {
                    *held = Some(nonce);
                }
                Ok(LockOutcome::Acquired { since })
            }
            // Another writer with this device id replaced the file: it is
            // theirs, so leave it in place.
            Ok(Some(LockOwner::Theirs)) => {
                log::warn!(
                    target: "agentero::sync",
                    "publish lock {key} was overwritten by another writer; backing off"
                );
                Ok(LockOutcome::Busy)
            }
            // Lost, tied, or our file vanished or is unreadable: leave no lock
            // of ours behind.
            Ok(Some(LockOwner::Unknown) | None) => {
                let _ = self.delete(&key).await;
                Ok(LockOutcome::Busy)
            }
            Err(e) => {
                let _ = self.delete(&key).await;
                Err(e)
            }
        }
    }

    /// Delete the lock file only while it still carries the nonce this client
    /// wrote. Anything else (another writer's nonce, a vanished or unreadable
    /// file, a failed read) is left in place to expire.
    async fn release_publish_lock(&self, device_id: &str) -> Result<(), AppError> {
        let key = lock_key(device_id)?;
        let held = self.lock_nonce.lock().ok().and_then(|mut held| held.take());
        if let Some(nonce) = held {
            let current = match self.get(&key).await {
                Ok(current) => current,
                Err(e) => {
                    log::warn!(
                        target: "agentero::sync",
                        "could not read publish lock {key} before releasing it ({e}); leaving it to expire"
                    );
                    return Ok(());
                }
            };
            match lock_owner(current.as_ref().map(|(b, _)| b.as_slice()), &nonce) {
                LockOwner::Mine => {}
                LockOwner::Unknown => return Ok(()),
                LockOwner::Theirs => {
                    log::warn!(
                        target: "agentero::sync",
                        "publish lock {key} was replaced by another writer; leaving it in place"
                    );
                    return Ok(());
                }
            }
        }
        self.delete(&key).await
    }
}

/// One lock file's arbitration evidence: device id plus its timestamp in
/// server-clock seconds (PROPFIND `getlastmodified`), falling back to the
/// lock content's `acquiredAt` when the server omits the property.
struct LockCandidate {
    device_id: String,
    ts: i64,
    /// Aged only by client clocks (`acquiredAt` against a listing without a
    /// `Date` header): the lock gets twice the TTL before it counts as
    /// expired, so a clock behind ours cannot expire it early.
    widened: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LockInfo {
    device_id: String,
    acquired_at: String,
    /// Random per acquisition; older clients omit it.
    #[serde(default)]
    nonce: String,
}

/// Lock files live at `locks/<deviceId>.json`; the id is a persisted UUID,
/// but validate anyway so a hostile value cannot escape the directory.
fn lock_key(device_id: &str) -> Result<String, AppError> {
    if device_id.is_empty()
        || device_id.len() > 64
        || !device_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(AppError::message("invalid sync device id"));
    }
    Ok(format!("locks/{device_id}.json"))
}

/// Whether `candidate` is still live at `now` (all times in seconds).
fn lock_live(candidate: &LockCandidate, now: i64, ttl: i64) -> bool {
    let ttl = if candidate.widened {
        ttl.saturating_mul(2)
    } else {
        ttl
    };
    now.saturating_sub(candidate.ts) < ttl && candidate.ts <= now.saturating_add(ttl)
}

/// Provisional winner among live locks: oldest timestamp first, ties by
/// lexicographic device id. Expired locks are ignored. Pure so arbitration
/// is unit-testable without HTTP.
fn arbitrate_locks(candidates: &[LockCandidate], now: i64, ttl: i64) -> Option<String> {
    candidates
        .iter()
        .filter(|c| lock_live(c, now, ttl))
        .min_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.device_id.cmp(&b.device_id)))
        .map(|c| c.device_id.clone())
}

/// Verdict of the confirming listing.
#[derive(Debug, PartialEq, Eq)]
enum Confirmation {
    Won,
    Lost,
    /// Another live lock sits within a second of ours. Listing resolution
    /// cannot order the two, so neither side may hold the lock.
    Tie,
}

/// Judge the confirming listing for `device_id`. Unlike the provisional
/// round, a near-simultaneous lock is never broken by id order.
fn judge_confirmation(
    candidates: &[LockCandidate],
    device_id: &str,
    now: i64,
    ttl: i64,
) -> Confirmation {
    let live: Vec<&LockCandidate> = candidates
        .iter()
        .filter(|c| lock_live(c, now, ttl))
        .collect();
    let Some(mine) = live.iter().find(|c| c.device_id == device_id) else {
        return Confirmation::Lost;
    };
    if live
        .iter()
        .any(|c| c.device_id != device_id && c.ts.abs_diff(mine.ts) <= 1)
    {
        return Confirmation::Tie;
    }
    if arbitrate_locks(candidates, now, ttl).as_deref() == Some(device_id) {
        Confirmation::Won
    } else {
        Confirmation::Lost
    }
}

/// Who wrote a lock file, judged by its nonce.
#[derive(Debug, PartialEq, Eq)]
enum LockOwner {
    /// It carries this acquisition's nonce.
    Mine,
    /// A valid lock with another nonce: another writer with this device id.
    Theirs,
    /// Missing or unreadable.
    Unknown,
}

/// [`LockOwner`] of the lock file `bytes` (`None`: it does not exist).
fn lock_owner(bytes: Option<&[u8]>, nonce: &str) -> LockOwner {
    let Some(bytes) = bytes else {
        return LockOwner::Unknown;
    };
    match serde_json::from_slice::<LockInfo>(bytes) {
        Ok(info) if info.nonce == nonce => LockOwner::Mine,
        Ok(_) => LockOwner::Theirs,
        Err(_) => LockOwner::Unknown,
    }
}

/// The lock content's `acquiredAt` in Unix seconds, if readable.
fn content_ts(bytes: &[u8]) -> Option<i64> {
    let info = serde_json::from_slice::<LockInfo>(bytes).ok()?;
    chrono::DateTime::parse_from_rfc3339(&info.acquired_at)
        .ok()
        .map(|dt| dt.timestamp())
}

/// Whether a lock file written under this installation's device id is live.
/// Its writer shares this machine's clock, so `acquiredAt` is compared with
/// the local clock directly. Unreadable content is not a live lock.
fn own_id_lock_live_at(bytes: &[u8], now: i64, ttl: i64) -> bool {
    content_ts(bytes)
        .is_some_and(|ts| now.saturating_sub(ts) < ttl && ts <= now.saturating_add(ttl))
}

impl WebdavClient {
    /// [`own_id_lock_live_at`] for the lock file at `key`, now.
    async fn own_id_lock_live(&self, key: &str) -> Result<bool, AppError> {
        Ok(self.get(key).await?.is_some_and(|(bytes, _)| {
            own_id_lock_live_at(
                &bytes,
                chrono::Utc::now().timestamp(),
                PUBLISH_LOCK_TTL_SECS,
            )
        }))
    }

    /// The second listing, after the confirm delay.
    async fn confirm_lock(&self, device_id: &str) -> Result<Confirmation, AppError> {
        let (candidates, server_now) = self.list_locks().await?;
        Ok(judge_confirmation(
            &candidates,
            device_id,
            server_now,
            PUBLISH_LOCK_TTL_SECS,
        ))
    }

    /// Whether this device holds the oldest live lock in a fresh listing.
    /// Lock ages are measured against the server's `Date` header, the same
    /// clock that stamps `getlastmodified`.
    async fn lock_winner(&self, device_id: &str) -> Result<bool, AppError> {
        let (candidates, server_now) = self.list_locks().await?;
        Ok(
            arbitrate_locks(&candidates, server_now, PUBLISH_LOCK_TTL_SECS).as_deref()
                == Some(device_id),
        )
    }

    /// PROPFIND Depth:1 over `locks/`, reduced to arbitration candidates,
    /// plus the server's current time in seconds (its `Date` header; the
    /// local clock only when the server sends none).
    async fn list_locks(&self) -> Result<(Vec<LockCandidate>, i64), AppError> {
        let url = format!("{}/", self.url_for("locks")?);
        let resp = self
            .send(
                method("PROPFIND")?,
                &url,
                &[("Depth", "1".to_string())],
                PROPFIND_LOCKS_BODY.to_vec(),
            )
            .await?;
        let date = server_date(&resp);
        let server_now = date.unwrap_or_else(|| chrono::Utc::now().timestamp());
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok((Vec::new(), server_now));
        }
        let resp = check(resp, "PROPFIND", "locks").await?;
        let xml = resp
            .text()
            .await
            .map_err(|e| AppError::message(format!("PROPFIND locks: {e}")))?;
        let mut out = Vec::new();
        let doc = roxmltree::Document::parse(&xml)
            .map_err(|e| AppError::message(format!("PROPFIND locks: invalid XML: {e}")))?;
        for response in doc.descendants().filter(|n| n.has_tag_name("response")) {
            let href = response
                .children()
                .find(|n| n.has_tag_name("href"))
                .and_then(|n| n.text())
                .unwrap_or_default();
            // The collection itself and anything but lock files are noise.
            if href.ends_with('/') {
                continue;
            }
            let name = percent_decode(href.rsplit('/').find(|s| !s.is_empty()).unwrap_or_default());
            let Some(device_id) = name.strip_suffix(".json") else {
                continue;
            };
            if lock_key(device_id).is_err() {
                continue;
            }
            let mtime = response
                .descendants()
                .find(|n| n.has_tag_name("getlastmodified"))
                .and_then(|n| n.text())
                .and_then(parse_http_date);
            let (ts, widened) = match mtime {
                Some(ts) => (ts, false),
                None => {
                    // Server omits getlastmodified: fall back to the lock's
                    // own content timestamp (the writer's clock).
                    let key = format!("locks/{name}");
                    let Some((bytes, _)) = self.get(&key).await? else {
                        continue;
                    };
                    match content_ts(&bytes) {
                        Some(ts) => {
                            log::info!(
                                target: "agentero::sync",
                                "lock {key}: no getlastmodified; aged by its acquiredAt against {}",
                                if date.is_none() {
                                    "the local clock, with twice the TTL"
                                } else {
                                    "the server Date"
                                }
                            );
                            (ts, date.is_none())
                        }
                        // Unreadable: treat it as just taken, never as expired.
                        None => {
                            log::info!(
                                target: "agentero::sync",
                                "lock {key}: no getlastmodified and no readable acquiredAt; \
                                 treating it as just taken"
                            );
                            (server_now, false)
                        }
                    }
                }
            };
            out.push(LockCandidate {
                device_id: device_id.to_string(),
                ts,
                widened,
            });
        }
        if date.is_none() {
            log::info!(
                target: "agentero::sync",
                "lock listing has no Date header; lock ages use the local clock"
            );
        }
        Ok((out, server_now))
    }
}

/// How long a provisional lock winner waits before confirming. Longer than
/// the one-second resolution of `getlastmodified`.
const LOCK_CONFIRM_DELAY: std::time::Duration = std::time::Duration::from_millis(1_100);

/// The response's `Date` header in Unix seconds, if present and parseable.
fn server_date(resp: &reqwest::Response) -> Option<i64> {
    resp.headers()
        .get(reqwest::header::DATE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_http_date)
}

/// IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`) as RFC 4918 requires;
/// RFC 2822 (`+0000`) as a lenient second chance.
fn parse_http_date(value: &str) -> Option<i64> {
    let value = value.trim();
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(value, "%a, %d %b %Y %H:%M:%S GMT") {
        return Some(dt.and_utc().timestamp());
    }
    chrono::DateTime::parse_from_rfc2822(value)
        .ok()
        .map(|dt| dt.timestamp())
}

async fn read_limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, AppError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| AppError::message(e.to_string()))?
    {
        if chunk.len() > limit - bytes.len() {
            return Err(AppError::message("WebDAV journal response too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn lower_hex(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

fn collection_entries(url: &str, bytes: &[u8]) -> Result<BTreeSet<String>, AppError> {
    let invalid = || AppError::message("incomplete WebDAV directory listing");
    let document = roxmltree::Document::parse(std::str::from_utf8(bytes).map_err(|_| invalid())?)
        .map_err(|_| invalid())?;
    let root = document.root_element();
    let base = url::Url::parse(url).map_err(|_| invalid())?;
    let dav = |tag| ("DAV:", tag);
    if !root.has_tag_name(dav("multistatus")) {
        return Err(invalid());
    }
    let mut names = BTreeSet::new();
    let mut saw_self = false;
    for row in root.children().filter(|n| n.is_element()) {
        if !row.has_tag_name(dav("response")) {
            return Err(invalid());
        }
        let href = row
            .children()
            .find(|n| n.has_tag_name(dav("href")))
            .and_then(|n| n.text())
            .ok_or_else(invalid)?;
        let target = base.join(href).map_err(|_| invalid())?;
        if target.origin() != base.origin()
            || target.query().is_some()
            || target.fragment().is_some()
        {
            return Err(invalid());
        }
        let kind = row
            .children()
            .filter(|n| n.has_tag_name(dav("propstat")))
            .find_map(|stat| {
                let status = stat
                    .children()
                    .find(|n| n.has_tag_name(dav("status")))?
                    .text()?;
                if status.split_whitespace().nth(1) != Some("200") {
                    return None;
                }
                stat.children()
                    .find(|n| n.has_tag_name(dav("prop")))?
                    .children()
                    .find(|n| n.has_tag_name(dav("resourcetype")))
            })
            .ok_or_else(invalid)?;
        // Servers differ in how they escape an href (`%E4` vs `%e4`, or raw
        // UTF-8), so compare decoded segments rather than encoded strings.
        let target_segs = decoded_segments(target.path());
        let base_segs = decoded_segments(base.path());
        if target_segs == base_segs {
            if saw_self || !kind.children().any(|n| n.has_tag_name(dav("collection"))) {
                return Err(invalid());
            }
            saw_self = true;
        } else {
            let name = target_segs
                .strip_prefix(base_segs.as_slice())
                .and_then(|rest| match rest {
                    [name] if !name.is_empty() => Some(name.clone()),
                    _ => None,
                })
                .ok_or_else(invalid)?;
            if !names.insert(name) {
                return Err(invalid());
            }
        }
    }
    // Nutstore can cap a successful multistatus at 750 rows including self.
    // Without a continuation guarantee this prototype refuses the entire pass.
    if !saw_self {
        return Err(invalid());
    }
    if names.len() >= JOURNAL_LIST_LIMIT {
        return Err(AppError::message(
            "WebDAV directory listing may be truncated at 750 rows",
        ));
    }
    Ok(names)
}

fn method(name: &str) -> Result<reqwest::Method, AppError> {
    reqwest::Method::from_bytes(name.as_bytes()).map_err(|e| AppError::message(e.to_string()))
}

/// Append `/`-separated decoded segments to `url`, each percent-encoded.
/// `""` appends nothing. Rejects an empty, `.` or `..` segment and any
/// segment holding `%`, `?`, `#` or `\`, so a hostile key can neither climb
/// out of the sync directory nor smuggle a query or a pre-encoded escape.
pub(super) fn push_segments(url: &mut String, path: &str) -> Result<(), AppError> {
    if path.is_empty() {
        return Ok(());
    }
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['%', '?', '#', '\\']) {
            return Err(AppError::message(format!(
                "unsafe remote path segment in {path:?}"
            )));
        }
        url.push('/');
        url.push_str(&encode_path_segment(seg));
    }
    Ok(())
}

/// Percent-encode one path segment (unreserved chars pass through; `/` is
/// never part of a segment here, but encoding it keeps hostile manifest
/// paths from escaping the directory). Kept separate from the S3 client's
/// SigV4 canonical encoder: same charset today, different specs to follow.
fn encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Decoded, non-empty segments of a URL path (`/a%20b/c/` → `["a b", "c"]`).
fn decoded_segments(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(percent_decode)
        .collect()
}

/// Percent-decode a path segment: `Url::parse` hands us already-encoded
/// input, so `new` normalizes back to raw segments for symmetric encoding.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(url: &str) -> WebdavClient {
        WebdavClient::new(&SyncBackendConfig {
            backend: crate::features::sync::config::SyncBackendKind::Webdav,
            webdav_url: url.into(),
            webdav_username: "u".into(),
            webdav_password: "p".into(),
            ..SyncBackendConfig::default()
        })
        .unwrap()
    }

    #[test]
    fn parses_origin_and_dir_segments() {
        let c = client("https://dav.jianguoyun.com/dav/agentero/");
        assert_eq!(c.origin, "https://dav.jianguoyun.com");
        assert_eq!(c.dir, vec!["dav".to_string(), "agentero".to_string()]);
        assert_eq!(
            c.url_for("HEAD").unwrap(),
            "https://dav.jianguoyun.com/dav/agentero/HEAD"
        );
        assert_eq!(
            c.url_for("blobs/ab/hash").unwrap(),
            "https://dav.jianguoyun.com/dav/agentero/blobs/ab/hash"
        );
    }

    #[test]
    fn jianguoyun_root_url_is_expanded_to_the_reserved_folder() {
        let c = client("https://dav.jianguoyun.com/dav/");
        assert_eq!(c.dir, vec!["dav".to_string(), "agentero".to_string()]);
        assert_eq!(
            c.url_for("vault.json").unwrap(),
            "https://dav.jianguoyun.com/dav/agentero/vault.json"
        );
    }

    #[test]
    fn server_root_url_has_no_dir_segments() {
        let c = client("https://example.com");
        assert!(c.dir.is_empty());
        assert_eq!(c.url_for("HEAD").unwrap(), "https://example.com/HEAD");
    }

    #[test]
    fn port_and_ipv6_loopback_survive_origin_parsing() {
        let c = client("http://127.0.0.1:5005/agentero");
        assert_eq!(c.origin, "http://127.0.0.1:5005");
        let c = client("http://[::1]:5005/agentero");
        assert_eq!(c.origin, "http://[::1]:5005");
    }

    #[test]
    fn segments_are_percent_encoded() {
        let c = client("https://example.com/my dir");
        assert_eq!(
            c.url_for("a b").unwrap(),
            "https://example.com/my%20dir/a%20b"
        );
    }

    #[test]
    fn url_for_rejects_escaping_segments() {
        let c = client("https://example.com/dav/agentero");
        assert_eq!(c.url_for("").unwrap(), "https://example.com/dav/agentero");
        for key in [
            "..",
            "blobs/../HEAD",
            "./HEAD",
            "a//b",
            "/HEAD",
            "HEAD/",
            "a%2F..",
            "HEAD?x=1",
            "HEAD#frag",
            "a\\b",
        ] {
            assert!(c.url_for(key).is_err(), "accepted {key:?}");
        }
        assert_eq!(
            c.url_for("blobs/ab/a.b").unwrap(),
            "https://example.com/dav/agentero/blobs/ab/a.b"
        );
    }

    #[test]
    fn credentials_in_the_url_are_dropped() {
        let at = '@';
        let c = client(&format!("https://user:pw{at}dav.example.com/dav/"));
        assert_eq!(c.origin, "https://dav.example.com");
        assert!(!c.url_for("HEAD").unwrap().contains(at));
    }

    #[test]
    fn listing_matches_hrefs_by_decoded_segments() {
        // Base directory is 论文 (E8 AE BA / E6 96 87), as `Url` encodes it.
        let base = "https://dav.example.com/dav/%E8%AE%BA%E6%96%87/manifests/";
        let row = |href: &str, collection: bool| {
            format!(
                r#"<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:resourcetype>{}</d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"#,
                if collection { "<d:collection/>" } else { "" }
            )
        };
        let xml = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">{}{}{}</d:multistatus>"#,
            // Self row with lowercase escapes.
            row("/dav/%e8%ae%ba%e6%96%87/manifests/", true),
            // Child row with raw UTF-8.
            row("/dav/论文/manifests/a/", true),
            // Child row with uppercase escapes of 笔记.json.
            row(
                "/dav/%E8%AE%BA%E6%96%87/manifests/%E7%AC%94%E8%AE%B0.json",
                false
            ),
        );
        let names = collection_entries(base, xml.as_bytes()).unwrap();
        assert_eq!(
            names,
            BTreeSet::from(["a".to_string(), "笔记.json".to_string()])
        );
    }

    #[test]
    fn listing_still_rejects_rows_outside_the_directory() {
        let base = "https://dav.example.com/dav/x/";
        let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/x/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/dav/y/z</d:href><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        assert!(collection_entries(base, xml.as_bytes()).is_err());
    }

    /// Minimal WebDAV stand-in on 127.0.0.1: one request per connection,
    /// answered by `route(method, path, request_number)`. Every request is
    /// recorded as `"METHOD /path"`.
    struct MockDav {
        base: String,
        requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    type Reply = (u16, Vec<(String, String)>, String);

    fn mock_dav(route: impl Fn(&str, &str, usize) -> Reply + Send + 'static) -> MockDav {
        mock_dav_with_body(move |method, path, n, _| route(method, path, n))
    }

    /// Like [`mock_dav`], but the route also sees the request body.
    fn mock_dav_with_body(
        route: impl Fn(&str, &str, usize, &str) -> Reply + Send + 'static,
    ) -> MockDav {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut socket) = socket else { break };
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    let Ok(n) = socket.read(&mut buf) else {
                        break None;
                    };
                    if n == 0 {
                        break None;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(i + 4);
                    }
                };
                let Some(head_end) = head_end else { continue };
                let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                let length = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                while raw.len() < head_end + length {
                    let Ok(n) = socket.read(&mut buf) else { break };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let mut parts = head.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let path = parts.next().unwrap_or_default().to_string();
                let n = {
                    let mut log = log.lock().unwrap();
                    log.push(format!("{method} {path}"));
                    log.len()
                };
                let request_body = String::from_utf8_lossy(&raw[head_end..]).to_string();
                let (status, headers, body) = route(&method, &path, n, &request_body);
                let mut reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in headers {
                    reply.push_str(&format!("{k}: {v}\r\n"));
                }
                reply.push_str("\r\n");
                reply.push_str(&body);
                let _ = socket.write_all(reply.as_bytes());
            }
        });
        MockDav {
            base: format!("http://127.0.0.1:{port}/dav"),
            requests,
        }
    }

    impl MockDav {
        fn count(&self, prefix: &str) -> usize {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.starts_with(prefix))
                .count()
        }
    }

    fn http_date(ts: i64) -> String {
        chrono::DateTime::from_timestamp(ts, 0)
            .unwrap()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string()
    }

    /// PROPFIND body listing `locks/<id>.json` files with their mtimes.
    fn lock_listing(locks: &[(&str, i64)]) -> String {
        let rows: String = locks
            .iter()
            .map(|(id, ts)| {
                format!(
                    "<d:response><d:href>/dav/locks/{id}.json</d:href><d:propstat><d:prop><d:getlastmodified>{}</d:getlastmodified><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                    http_date(*ts)
                )
            })
            .collect();
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/locks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>{rows}</d:multistatus>"#
        )
    }

    fn lock_body(device: &str, nonce: Option<&str>) -> String {
        match nonce {
            Some(nonce) => format!(
                r#"{{"deviceId":"{device}","acquiredAt":"2026-11-27T00:00:00Z","nonce":"{nonce}"}}"#
            ),
            None => format!(r#"{{"deviceId":"{device}","acquiredAt":"2026-11-27T00:00:00Z"}}"#),
        }
    }

    #[tokio::test]
    async fn release_keeps_a_lock_whose_nonce_changed() {
        let dav = mock_dav(|method, _, _| match method {
            "GET" => (200, vec![], lock_body("dev1", Some("theirs"))),
            _ => (204, vec![], String::new()),
        });
        let c = client(&dav.base);
        *c.lock_nonce.lock().unwrap() = Some("mine".into());
        c.release_publish_lock("dev1").await.unwrap();
        assert_eq!(dav.count("GET /dav/locks/dev1.json"), 1);
        assert_eq!(dav.count("DELETE"), 0, "deleted another writer's lock");
    }

    #[tokio::test]
    async fn release_deletes_a_lock_with_the_same_nonce() {
        let dav = mock_dav(|method, _, _| match method {
            "GET" => (200, vec![], lock_body("dev1", Some("mine"))),
            _ => (204, vec![], String::new()),
        });
        let c = client(&dav.base);
        *c.lock_nonce.lock().unwrap() = Some("mine".into());
        c.release_publish_lock("dev1").await.unwrap();
        assert_eq!(dav.count("DELETE /dav/locks/dev1.json"), 1);
        // The held nonce is spent: a second release is unconditional again.
        assert!(c.lock_nonce.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn release_without_a_held_nonce_deletes_as_before() {
        // A lock this client did not acquire in this session (or an old lock
        // file without a nonce) follows the previous rule: plain DELETE.
        let dav = mock_dav(|_, _, _| (204, vec![], String::new()));
        let c = client(&dav.base);
        c.release_publish_lock("dev1").await.unwrap();
        assert_eq!(dav.count("GET"), 0);
        assert_eq!(dav.count("DELETE /dav/locks/dev1.json"), 1);
        // Old lock files without a nonce still parse.
        let info: LockInfo = serde_json::from_str(&lock_body("dev1", None)).unwrap();
        assert!(info.nonce.is_empty());
    }

    #[tokio::test]
    async fn lock_age_uses_the_server_date_header() {
        // Lock written well beyond the TTL ago by the local clock, but only
        // five seconds before the server's own Date.
        let stamped = chrono::Utc::now().timestamp() - PUBLISH_LOCK_TTL_SECS - 3_600;
        let with_date = mock_dav(move |_, _, _| {
            (
                207,
                vec![("Date".into(), http_date(stamped + 5))],
                lock_listing(&[("dev1", stamped)]),
            )
        });
        let (candidates, server_now) = client(&with_date.base).list_locks().await.unwrap();
        assert_eq!(server_now, stamped + 5);
        assert_eq!(candidates.len(), 1);
        assert!(client(&with_date.base).lock_winner("dev1").await.unwrap());

        // No Date header: fall back to the local clock, so the lock is stale.
        let without_date =
            mock_dav(move |_, _, _| (207, vec![], lock_listing(&[("dev1", stamped)])));
        let (_, local_now) = client(&without_date.base).list_locks().await.unwrap();
        assert!((local_now - chrono::Utc::now().timestamp()).abs() <= 5);
        assert!(!client(&without_date.base)
            .lock_winner("dev1")
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn provisional_winner_backs_off_when_the_second_listing_loses() {
        // First listing: only dev2. Second listing (after the confirm delay):
        // dev1 has a lock within the same second, a tie, so dev2 must yield.
        let now = chrono::Utc::now().timestamp();
        let listings = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = listings.clone();
        let dav = mock_dav(move |method, _, _| match method {
            "PROPFIND" => {
                let n = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let body = if n == 0 {
                    lock_listing(&[("dev2", now)])
                } else {
                    lock_listing(&[("dev1", now - 1), ("dev2", now)])
                };
                (207, vec![("Date".into(), http_date(now))], body)
            }
            "MKCOL" => (405, vec![], String::new()),
            _ => (201, vec![], String::new()),
        });
        let c = client(&dav.base);
        let outcome = c.try_acquire_publish_lock("dev2").await.unwrap();
        assert!(matches!(outcome, LockOutcome::Busy));
        assert_eq!(listings.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(dav.count("DELETE /dav/locks/dev2.json"), 1);
        assert!(c.lock_nonce.lock().unwrap().is_none());
    }

    /// Mock server holding one lock file: PUT stores the body, GET returns
    /// it, DELETE removes it, unless `overwrite` replaces a PUT with another
    /// writer's lock.
    fn lock_store_dav(now: i64, overwrite: Option<String>) -> MockDav {
        let stored = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        mock_dav_with_body(move |method, path, _, body| match method {
            "PROPFIND" => (
                207,
                vec![("Date".into(), http_date(now))],
                lock_listing(&[("dev2", now)]),
            ),
            "MKCOL" => (405, vec![], String::new()),
            "PUT" if path.ends_with("/locks/dev2.json") => {
                *stored.lock().unwrap() = Some(overwrite.clone().unwrap_or_else(|| body.into()));
                (201, vec![], String::new())
            }
            "GET" if path.ends_with("/locks/dev2.json") => match stored.lock().unwrap().clone() {
                Some(lock) => (200, vec![], lock),
                None => (404, vec![], String::new()),
            },
            "DELETE" if path.ends_with("/locks/dev2.json") => {
                *stored.lock().unwrap() = None;
                (204, vec![], String::new())
            }
            _ => (201, vec![], String::new()),
        })
    }

    #[tokio::test]
    async fn acquire_then_release_removes_the_lock_file() {
        let now = chrono::Utc::now().timestamp();
        let dav = lock_store_dav(now, None);
        let c = client(&dav.base);
        let outcome = c.try_acquire_publish_lock("dev2").await.unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired { .. }));
        c.release_publish_lock("dev2").await.unwrap();
        assert_eq!(dav.count("DELETE /dav/locks/dev2.json"), 1);
        assert!(c.get("locks/dev2.json").await.unwrap().is_none());
    }

    /// S8-1: two copies of one vault on one installation share a device id.
    /// While one holds the lock, the other backs off without overwriting it,
    /// and gets it once the first releases.
    #[tokio::test]
    async fn copies_sharing_a_device_id_never_hold_the_lock_together() {
        let now = chrono::Utc::now().timestamp();
        let dav = lock_store_dav(now, None);
        let a = client(&dav.base);
        let b = client(&dav.base);
        assert!(matches!(
            a.try_acquire_publish_lock("dev2").await.unwrap(),
            LockOutcome::Acquired { .. }
        ));
        let puts = dav.count("PUT /dav/locks/dev2.json");
        assert!(matches!(
            b.try_acquire_publish_lock("dev2").await.unwrap(),
            LockOutcome::Busy
        ));
        assert_eq!(
            dav.count("PUT /dav/locks/dev2.json"),
            puts,
            "B overwrote A's live lock"
        );
        assert_eq!(dav.count("DELETE"), 0, "B deleted A's lock");
        a.release_publish_lock("dev2").await.unwrap();
        assert!(matches!(
            b.try_acquire_publish_lock("dev2").await.unwrap(),
            LockOutcome::Acquired { .. }
        ));
        // A's next attempt now meets B's live lock in turn.
        assert!(matches!(
            a.try_acquire_publish_lock("dev2").await.unwrap(),
            LockOutcome::Busy
        ));
        b.release_publish_lock("dev2").await.unwrap();
        assert_eq!(dav.count("DELETE /dav/locks/dev2.json"), 2);
    }

    /// S8-7: after winning both listings, a lock file that vanished or no
    /// longer parses is not ours: Busy, and our id's file is removed.
    #[tokio::test]
    async fn confirmation_read_of_a_missing_or_garbled_lock_is_busy() {
        let now = chrono::Utc::now().timestamp();
        for (status, body) in [(404, ""), (200, "garbage{"), (200, r#"{"deviceId":1}"#)] {
            let dav = mock_dav(move |method, _, _| match method {
                "PROPFIND" => (
                    207,
                    vec![("Date".into(), http_date(now))],
                    lock_listing(&[("dev2", now)]),
                ),
                "MKCOL" => (405, vec![], String::new()),
                "GET" => (status, vec![], body.to_string()),
                _ => (201, vec![], String::new()),
            });
            let c = client(&dav.base);
            let outcome = c.try_acquire_publish_lock("dev2").await.unwrap();
            assert!(matches!(outcome, LockOutcome::Busy), "{status} {body:?}");
            assert_eq!(
                dav.count("DELETE /dav/locks/dev2.json"),
                1,
                "{status} {body:?}"
            );
            assert!(c.lock_nonce.lock().unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn release_read_failure_leaves_the_lock_to_expire() {
        let dav = mock_dav(|method, _, _| match method {
            "GET" => (500, vec![], String::new()),
            _ => (204, vec![], String::new()),
        });
        let c = client(&dav.base);
        *c.lock_nonce.lock().unwrap() = Some("mine".into());
        c.release_publish_lock("dev1").await.unwrap();
        assert_eq!(dav.count("DELETE"), 0);
    }

    fn candidate(id: &str, ts: i64) -> LockCandidate {
        LockCandidate {
            device_id: id.into(),
            ts,
            widened: false,
        }
    }

    /// 64: a lock within a second of ours in the confirming listing is a tie
    /// even when id order would have made us win.
    #[test]
    fn confirmation_treats_a_same_second_lock_as_a_tie() {
        let ttl = PUBLISH_LOCK_TTL_SECS;
        let now = 1_000_000;
        // The provisional round saw only us.
        assert_eq!(
            arbitrate_locks(&[candidate("dev1", now)], now, ttl).as_deref(),
            Some("dev1")
        );
        // The confirming round sees dev2 in the same second: no id tiebreak.
        for other in [now, now - 1, now + 1] {
            let listing = [candidate("dev1", now), candidate("dev2", other)];
            assert_eq!(
                judge_confirmation(&listing, "dev1", now + 1, ttl),
                Confirmation::Tie
            );
            assert_eq!(
                judge_confirmation(&listing, "dev2", now + 1, ttl),
                Confirmation::Tie
            );
        }
        // Two seconds apart, the older lock wins outright.
        let listing = [candidate("dev1", now - 2), candidate("dev2", now)];
        assert_eq!(
            judge_confirmation(&listing, "dev1", now, ttl),
            Confirmation::Won
        );
        assert_eq!(
            judge_confirmation(&listing, "dev2", now, ttl),
            Confirmation::Lost
        );
        // An expired neighbour does not tie; a vanished own lock loses.
        let listing = [candidate("dev1", now), candidate("dev2", now - ttl)];
        assert_eq!(
            judge_confirmation(&listing, "dev1", now, ttl),
            Confirmation::Won
        );
        assert_eq!(
            judge_confirmation(&[candidate("dev2", now)], "dev1", now, ttl),
            Confirmation::Lost
        );
    }

    /// 63: the nonce, not the device id, says whose lock it is.
    #[test]
    fn lock_owner_is_decided_by_the_nonce() {
        let mine = lock_body("dev1", Some("n1"));
        assert_eq!(lock_owner(Some(mine.as_bytes()), "n1"), LockOwner::Mine);
        assert_eq!(lock_owner(Some(mine.as_bytes()), "n2"), LockOwner::Theirs);
        // An old client's lock without a nonce belongs to someone else.
        let old = lock_body("dev1", None);
        assert_eq!(lock_owner(Some(old.as_bytes()), "n1"), LockOwner::Theirs);
        assert_eq!(lock_owner(Some(b"garbage"), "n1"), LockOwner::Unknown);
        assert_eq!(lock_owner(None, "n1"), LockOwner::Unknown);
    }

    /// 66: without a `Date` header, an `acquiredAt`-aged lock gets twice the
    /// TTL; a server-stamped one keeps the plain TTL.
    #[test]
    fn client_clock_aged_locks_get_twice_the_ttl() {
        let ttl = PUBLISH_LOCK_TTL_SECS;
        let now = 1_000_000;
        let old = now - ttl - ttl / 2;
        let widened = LockCandidate {
            device_id: "dev1".into(),
            ts: old,
            widened: true,
        };
        assert!(lock_live(&widened, now, ttl));
        assert!(!lock_live(&candidate("dev1", old), now, ttl));
        assert!(!lock_live(
            &LockCandidate {
                ts: now - 2 * ttl,
                ..widened
            },
            now,
            ttl
        ));
    }

    /// 66: without `getlastmodified`, an unreadable `acquiredAt` counts as a
    /// lock taken just now, never as expired; a readable one is aged by it,
    /// widened only when the listing has no `Date`.
    #[tokio::test]
    async fn locks_without_mtime_fall_back_safely() {
        let now = chrono::Utc::now().timestamp();
        let listing = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/locks/bad.json</d:href><d:propstat><d:prop><d:resourcetype/></d:prop></d:propstat></d:response><d:response><d:href>/dav/locks/old.json</d:href><d:propstat><d:prop><d:resourcetype/></d:prop></d:propstat></d:response></d:multistatus>"#;
        for with_date in [true, false] {
            let dav = mock_dav(move |method, path, _| match method {
                "PROPFIND" => (
                    207,
                    if with_date {
                        vec![("Date".into(), http_date(now))]
                    } else {
                        vec![]
                    },
                    listing.to_string(),
                ),
                "GET" if path.ends_with("/bad.json") => {
                    (200, vec![], "{\"acquiredAt\":\"x\"".into())
                }
                "GET" => (200, vec![], lock_body("old", Some("n"))),
                _ => (404, vec![], String::new()),
            });
            let (candidates, server_now) = client(&dav.base).list_locks().await.unwrap();
            let bad = candidates.iter().find(|c| c.device_id == "bad").unwrap();
            assert_eq!(bad.ts, server_now, "with_date={with_date}");
            assert!(lock_live(bad, server_now, PUBLISH_LOCK_TTL_SECS));
            let old = candidates.iter().find(|c| c.device_id == "old").unwrap();
            assert_eq!(old.widened, !with_date);
        }
    }

    /// S8-1: the pre-PUT check of this device id's own lock uses its
    /// `acquiredAt` against the local clock; unreadable content is not live.
    #[test]
    fn own_id_lock_liveness() {
        let ttl = PUBLISH_LOCK_TTL_SECS;
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-27T00:00:00Z")
            .unwrap()
            .timestamp();
        let lock = lock_body("dev1", Some("n"));
        assert!(own_id_lock_live_at(lock.as_bytes(), at + ttl - 1, ttl));
        assert!(!own_id_lock_live_at(lock.as_bytes(), at + ttl, ttl));
        assert!(!own_id_lock_live_at(b"garbage", at, ttl));
    }

    #[tokio::test]
    async fn confirmed_winner_holds_the_lock_with_its_nonce() {
        let now = chrono::Utc::now().timestamp();
        let dav = lock_store_dav(now, None);
        let c = client(&dav.base);
        let outcome = c.try_acquire_publish_lock("dev2").await.unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired { .. }));
        assert_eq!(dav.count("PROPFIND"), 2);
        // Once before the PUT (S8-1), once to confirm the nonce (63).
        assert_eq!(dav.count("GET /dav/locks/dev2.json"), 2);
        assert_eq!(dav.count("DELETE"), 0);
        assert!(c.lock_nonce.lock().unwrap().is_some());
    }

    #[tokio::test]
    async fn winner_backs_off_when_its_lock_was_overwritten() {
        // Another writer with the same device id replaced the lock file
        // between our PUT and the confirmation: it is theirs, so we neither
        // hold it nor delete it.
        let now = chrono::Utc::now().timestamp();
        let dav = lock_store_dav(now, Some(lock_body("dev2", Some("theirs"))));
        let c = client(&dav.base);
        let outcome = c.try_acquire_publish_lock("dev2").await.unwrap();
        assert!(matches!(outcome, LockOutcome::Busy));
        assert_eq!(dav.count("DELETE"), 0);
        assert!(c.lock_nonce.lock().unwrap().is_none());
    }

    #[test]
    fn encode_path_segment_escapes_reserved() {
        assert_eq!(encode_path_segment("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(encode_path_segment("a b/c"), "a%20b%2Fc");
    }
}
