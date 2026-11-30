//! Drive v3 object store. The folder and every HEAD slot are addressed by ID.
//! Publication creates the current empty slot and leaves prior records intact.

use super::config::SyncBackendConfig;
use super::engine::HeadPointer;
use super::snapshot::hash_bytes;
use super::store::{PutCondition, PutOutcome, RemoteStore};
use crate::error::AppError;
use crate::features::google_drive::DriveClient;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

const FILES: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER: &str = "application/vnd.google-apps.folder";
const BINARY: &str = "application/octet-stream";
const FIELDS: &str = "id,name,mimeType,parents,trashed,description,sha256Checksum";
const FORMAT: &str = "agentero-sync-head-chain-v1";
const MAX_CHAIN: u64 = 4096; // Published records, excluding genesis.
const MAX_CHAIN_TIME: Duration = Duration::from_secs(180);
const MAX_METADATA: usize = 16 * 1024;
const MAX_MEDIA: usize = 272 * 1024 * 1024;
const MAX_BLOB_PAGES: usize = 16;

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Layout {
    format: String,
    genesis_id: String,
    vault_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    next_id: String,
    publication: Option<Publication>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Publication {
    previous: String,
    head: HeadPointer,
    manifest: Media,
    vault_hash: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Media {
    id: String,
    hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    id: String,
    name: String,
    mime_type: String,
    trashed: bool,
    #[serde(default)]
    parents: Vec<String>,
    description: Option<String>,
    sha256_checksum: Option<String>,
}

struct Tip {
    tag: String,
    record: Record,
    seen: HashSet<String>,
    manifests: HashMap<String, Media>,
}

pub(super) struct GoogleDriveStore {
    drive: DriveClient,
    http: Client,
    folder_id: String,
    pinned_layout: Mutex<Option<Layout>>,
    // HEAD reads always start at genesis. The snapshot supplies the exact slot
    // for a subsequent If-Match and the IDs of published manifests.
    tip: Mutex<Option<Tip>>,
    staged_manifests: Mutex<HashMap<String, Media>>,
}

fn invalid(detail: &str) -> AppError {
    AppError::domain(
        "google_drive_sync_invalid",
        format!("Google Drive sync: {detail}"),
    )
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn manifest_key(key: &str, version: u64) -> bool {
    key.strip_prefix(&format!("manifests/{version:010}-"))
        .and_then(|name| name.strip_suffix(".json.gz"))
        .is_some_and(|nonce| hex(nonce, 32))
}

fn blob_name(key: &str) -> Option<&str> {
    let (prefix, hash) = key.strip_prefix("blobs/")?.split_once('/')?;
    (hex(hash, 64) && hash.starts_with(prefix) && prefix.len() == 2).then_some(hash)
}

fn transport(error: reqwest::Error) -> AppError {
    AppError::message(format!(
        "Google Drive sync request: {}",
        error.without_url()
    ))
}

fn client() -> Result<Client, AppError> {
    crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(transport)
}

async fn send(request: RequestBuilder) -> Result<Response, AppError> {
    request.send().await.map_err(transport)
}

fn success(response: Response) -> Result<Response, AppError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(AppError::message(format!(
            "Google Drive sync HTTP {}",
            response.status()
        )))
    }
}

async fn bounded(mut response: Response, limit: usize) -> Result<Vec<u8>, AppError> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(invalid("response exceeds the size limit"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if chunk.len() > limit - body.len() {
            return Err(invalid("response exceeds the size limit"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn json<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, AppError> {
    Ok(serde_json::from_slice(
        &bounded(success(response)?, MAX_METADATA).await?,
    )?)
}

async fn generate(http: &Client, token: &str, count: usize) -> Result<Vec<String>, AppError> {
    #[derive(Deserialize)]
    struct Ids {
        ids: Vec<String>,
    }
    let request = http
        .get(format!("{FILES}/generateIds"))
        .bearer_auth(token)
        .query(&[("count", count.to_string().as_str()), ("space", "drive")]);
    let Ids { ids } = json(send(request).await?).await?;
    if ids.len() != count
        || ids.iter().any(|id| !valid_id(id))
        || ids.iter().collect::<HashSet<_>>().len() != count
    {
        return Err(invalid("invalid generated IDs"));
    }
    Ok(ids)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Create<'a> {
    id: &'a str,
    name: &'a str,
    mime_type: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    parents: Option<[&'a str; 1]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
}

impl Create<'_> {
    fn matches(&self, file: &File) -> bool {
        !file.trashed
            && file.id == self.id
            && file.name == self.name
            && file.mime_type == self.mime_type
            && self.parents.is_none_or(|parents| file.parents == parents)
            && file.description.as_deref() == self.description
    }
}

async fn create(
    http: &Client,
    token: &str,
    metadata: Create<'_>,
    media: Option<Vec<u8>>,
) -> Result<Option<File>, AppError> {
    let request = if let Some(media) = media {
        if media.len() > MAX_MEDIA {
            return Err(invalid("upload exceeds the size limit"));
        }
        let boundary = uuid::Uuid::new_v4().simple().to_string();
        let prefix = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: {BINARY}\r\n\r\n", serde_json::to_string(&metadata)?);
        let suffix = format!("\r\n--{boundary}--\r\n");
        let length = prefix.len() + media.len() + suffix.len();
        let body = futures_util::stream::iter([
            Ok::<_, std::io::Error>(prefix.into_bytes()),
            Ok(media),
            Ok(suffix.into_bytes()),
        ]);
        http.post(UPLOAD)
            .query(&[("uploadType", "multipart")])
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .header("Content-Length", length)
            .body(reqwest::Body::wrap_stream(body))
    } else {
        http.post(FILES).json(&metadata)
    };
    let response = send(request.query(&[("fields", FIELDS)]).bearer_auth(token)).await?;
    if response.status() == StatusCode::CONFLICT {
        return Ok(None);
    }
    let file = json(response).await?;
    if !metadata.matches(&file) {
        return Err(invalid(
            "create response did not match the requested object",
        ));
    }
    Ok(Some(file))
}

/// Provision a new My Drive folder. A folder left incomplete by an interrupted
/// provision is rejected on bind because its required genesis is missing.
pub async fn create_sync_folder(account_id: &str, name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 255 || name.chars().any(char::is_control) {
        return Err(invalid(
            "folder name must be 1–255 bytes without control characters",
        ));
    }
    let drive = DriveClient::for_account(account_id.trim())?;
    let token = drive.token().await?;
    let http = client()?;
    let ids = generate(&http, &token, 4).await?;
    let folder_id = &ids[0];
    let layout = serde_json::to_string(&Layout {
        format: FORMAT.into(),
        genesis_id: ids[1].clone(),
        vault_id: ids[2].clone(),
    })?;
    create(
        &http,
        &token,
        Create {
            id: folder_id,
            name,
            mime_type: FOLDER,
            parents: None,
            description: Some(&layout),
        },
        None,
    )
    .await?
    .ok_or_else(|| invalid("generated folder ID is occupied"))?;
    let root = serde_json::to_string(&Record {
        next_id: ids[3].clone(),
        publication: None,
    })?;
    create(
        &http,
        &token,
        Create {
            id: &ids[1],
            name: "HEAD genesis",
            mime_type: BINARY,
            parents: Some([folder_id]),
            description: Some(&root),
        },
        None,
    )
    .await?
    .ok_or_else(|| invalid("generated genesis ID is occupied"))?;
    Ok(folder_id.clone())
}

impl GoogleDriveStore {
    pub(super) fn new(cfg: &SyncBackendConfig) -> Result<Self, AppError> {
        cfg.validate()?;
        Ok(Self {
            drive: DriveClient::for_account(cfg.google_drive_account_id.trim())?,
            http: client()?,
            folder_id: cfg.google_drive_folder_id.trim().into(),
            tip: Mutex::new(None),
            pinned_layout: Mutex::new(None),
            staged_manifests: Mutex::new(HashMap::new()),
        })
    }

    async fn file(&self, token: &str, id: &str) -> Result<Option<File>, AppError> {
        let request = self
            .http
            .get(format!("{FILES}/{id}"))
            .bearer_auth(token)
            .query(&[("fields", FIELDS)]);
        let response = send(request).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let file: File = json(response).await?;
        if file.id != id || file.trashed {
            return Err(invalid("incorrect or trashed object"));
        }
        Ok(Some(file))
    }

    fn check_child(&self, file: &File) -> Result<(), AppError> {
        check_child_of(file, &self.folder_id)
    }

    async fn layout(&self, token: &str) -> Result<Layout, AppError> {
        let folder = self
            .file(token, &self.folder_id)
            .await?
            .ok_or_else(|| invalid("sync folder is missing or inaccessible"))?;
        let layout: Layout = serde_json::from_str(description(&folder)?)?;
        if folder.mime_type != FOLDER
            || layout.format != FORMAT
            || !valid_id(&layout.vault_id)
            || !valid_id(&layout.genesis_id)
            || layout.vault_id == layout.genesis_id
            || layout.vault_id == self.folder_id
            || layout.genesis_id == self.folder_id
        {
            return Err(invalid("invalid sync folder layout"));
        }
        let mut pinned = self
            .pinned_layout
            .lock()
            .expect("Drive layout lock poisoned");
        match pinned.as_ref() {
            Some(expected) if expected != &layout => {
                return Err(invalid("sync folder layout changed during this pass"));
            }
            None => *pinned = Some(layout.clone()),
            _ => {}
        }
        Ok(layout)
    }

    async fn vault(&self, token: &str, layout: &Layout) -> Result<Option<String>, AppError> {
        let Some(file) = self.file(token, &layout.vault_id).await? else {
            return Ok(None);
        };
        self.check_child(&file)?;
        let body = description(&file)?;
        super::engine::validate_drive_vault(body.as_bytes())?;
        Ok(Some(body.into()))
    }

    async fn read_tip(&self, token: &str) -> Result<Tip, AppError> {
        let layout = self.layout(token).await?;
        let mut id = layout.genesis_id.clone();
        let mut seen = HashSet::from([self.folder_id.clone(), layout.vault_id.clone()]);
        let mut manifests = HashMap::new();
        let mut previous: Option<(String, Record)> = None;
        for version in 0..=MAX_CHAIN + 1 {
            if !seen.insert(id.clone()) {
                return Err(invalid("HEAD chain reuses an ID"));
            }
            let Some(file) = self.file(token, &id).await? else {
                let (tag, record) =
                    previous.ok_or_else(|| invalid("HEAD genesis is missing or inaccessible"))?;
                if let Some(publication) = &record.publication {
                    let body = self.vault(token, &layout).await?;
                    require_vault_hash(body.as_deref(), &publication.vault_hash)?;
                }
                return Ok(Tip {
                    tag,
                    record,
                    seen,
                    manifests,
                });
            };
            if version > MAX_CHAIN {
                return Err(invalid("HEAD chain exceeds the record limit"));
            }
            self.check_child(&file)?;
            let body = description(&file)?;
            let record: Record = serde_json::from_str(body)?;
            let prior = previous.as_ref().map(|(tag, record)| {
                let vault_hash = record.publication.as_ref().map(|p| p.vault_hash.as_str());
                (tag.as_str(), vault_hash)
            });
            validate_link(&record, prior, version, &mut seen)?;
            if let Some(p) = &record.publication {
                manifests.insert(p.head.manifest_key.clone(), p.manifest.clone());
            }
            // The engine expects a strong ETag. This token identifies the
            // immutable record by both Drive ID and metadata checksum.
            let tag = format!("\"{id}:{}\"", hash_bytes(body.as_bytes()));
            id.clone_from(&record.next_id);
            previous = Some((tag, record));
        }
        unreachable!("chain bound returns before exhausting the loop")
    }

    async fn refresh_tip(&self, token: &str) -> Result<Option<(Vec<u8>, String)>, AppError> {
        let tip = tokio::time::timeout(MAX_CHAIN_TIME, self.read_tip(token))
            .await
            .map_err(|_| invalid("HEAD chain traversal exceeded its time limit"))??;
        let head = match &tip.record.publication {
            Some(p) => Some((serde_json::to_vec(&p.head)?, tip.tag.clone())),
            None => None,
        };
        *self.tip.lock().expect("Drive tip lock poisoned") = Some(tip);
        Ok(head)
    }

    async fn child_create(
        &self,
        token: &str,
        id: &str,
        name: &str,
        description: Option<&str>,
        media: Option<Vec<u8>>,
    ) -> Result<Option<File>, AppError> {
        create(
            &self.http,
            token,
            Create {
                id,
                name,
                mime_type: BINARY,
                parents: Some([&self.folder_id]),
                description,
            },
            media,
        )
        .await
    }

    async fn put_head(
        &self,
        token: &str,
        body: &[u8],
        condition: PutCondition,
    ) -> Result<PutOutcome, AppError> {
        let head: HeadPointer = serde_json::from_slice(body)?;
        let (slot, previous, version, mut seen, previous_vault) = {
            let guard = self.tip.lock().expect("Drive tip lock poisoned");
            let tip = guard
                .as_ref()
                .ok_or_else(|| invalid("read HEAD before publication"))?;
            let matches = match condition {
                PutCondition::IfNoneMatch => tip.record.publication.is_none(),
                PutCondition::IfMatch(tag) => tip.record.publication.is_some() && tag == tip.tag,
                // Degraded (unconditional) publication is a WebDAV-only opt-in;
                // Drive always enforces CAS, so this never matches.
                PutCondition::Unconditional => false,
            };
            if !matches {
                return Ok(PutOutcome::PreconditionFailed);
            }
            let publication = tip.record.publication.as_ref();
            (
                tip.record.next_id.clone(),
                tip.tag.clone(),
                publication.map_or(1, |p| p.head.version + 1),
                tip.seen.clone(),
                publication.map(|p| p.vault_hash.clone()),
            )
        };
        if version > MAX_CHAIN
            || head.version != version
            || !manifest_key(&head.manifest_key, version)
        {
            return Err(invalid(
                "invalid HEAD version, manifest key, or chain limit",
            ));
        }
        let staged = self
            .staged_manifests
            .lock()
            .expect("Drive manifest lock poisoned")
            .get(&head.manifest_key)
            .cloned();
        let manifest = match staged {
            Some(media) => media,
            None => self.find_staged_manifest(token, &head.manifest_key).await?,
        };
        let layout = self.layout(token).await?;
        let vault = self
            .vault(token, &layout)
            .await?
            .ok_or_else(|| invalid("publish vault identity before HEAD"))?;
        let vault_hash = hash_bytes(vault.as_bytes());
        if previous_vault
            .as_deref()
            .is_some_and(|expected| expected != vault_hash)
        {
            return Err(invalid("vault identity changed during publication"));
        }
        let next_id = generate(&self.http, token, 1).await?.remove(0);
        if seen.contains(&next_id) || seen.contains(&manifest.id) || next_id == manifest.id {
            return Err(invalid("generated publication IDs overlap the chain"));
        }
        let record = serde_json::to_string(&Record {
            next_id,
            publication: Some(Publication {
                previous: previous.clone(),
                head,
                manifest,
                vault_hash,
            }),
        })?;
        let outcome = self
            .child_create(token, &slot, "HEAD record", Some(&record), None)
            .await?;
        if outcome.is_some() {
            return Ok(PutOutcome::Ok);
        }
        // An inaccessible ID is not evidence of a competing publication.
        // Keep the engine's pending intent if the apparent winner is hidden.
        let winner = self
            .file(token, &slot)
            .await?
            .ok_or_else(|| invalid("conflicting HEAD slot is missing or inaccessible"))?;
        self.check_child(&winner)?;
        let body = description(&winner)?;
        if body == record {
            return Ok(PutOutcome::Ok);
        }
        validate_link(
            &serde_json::from_str(body)?,
            Some((&previous, previous_vault.as_deref())),
            version,
            &mut seen,
        )?;
        Ok(PutOutcome::PreconditionFailed)
    }

    /// The staging cache lives in memory, so a store recreated between the
    /// manifest upload and the HEAD publication (a restart) starts empty.
    /// Look the manifest up in the sync folder by its key instead: exactly
    /// one live child may carry the name, and its content must match the
    /// checksum Drive reports before it is linked into the chain.
    async fn find_staged_manifest(&self, token: &str, key: &str) -> Result<Media, AppError> {
        if key.contains(['\'', '\\']) {
            return Err(invalid("invalid manifest key"));
        }
        let query = format!(
            "'{}' in parents and trashed = false and name = '{key}'",
            self.folder_id
        );
        let fields = format!("nextPageToken,incompleteSearch,files({FIELDS})");
        let page: StagedPage = json(
            send(self.http.get(FILES).bearer_auth(token).query(&[
                ("q", query.as_str()),
                ("fields", fields.as_str()),
                ("pageSize", "2"),
            ]))
            .await?,
        )
        .await?;
        let media = staged_manifest_from_page(page, key, &self.folder_id)?;
        // Downloads verify the body against the reported checksum.
        self.download(token, media.clone())
            .await?
            .ok_or_else(|| invalid("staged manifest is missing"))?;
        self.staged_manifests
            .lock()
            .expect("Drive manifest lock poisoned")
            .insert(key.into(), media.clone());
        Ok(media)
    }

    async fn find_blob(&self, token: &str, name: &str) -> Result<Option<File>, AppError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            files: Vec<File>,
            next_page_token: Option<String>,
            #[serde(default)]
            incomplete_search: bool,
        }
        let query = format!(
            "'{}' in parents and trashed = false and name = '{name}'",
            self.folder_id
        );
        let fields = format!("nextPageToken,incompleteSearch,files({FIELDS})");
        let mut page_token = None::<String>;
        for _ in 0..MAX_BLOB_PAGES {
            let mut request = self.http.get(FILES).bearer_auth(token).query(&[
                ("q", query.as_str()),
                ("fields", fields.as_str()),
                ("pageSize", "1"),
            ]);
            if let Some(page_token) = &page_token {
                request = request.query(&[("pageToken", page_token)]);
            }
            let page: Page = json(send(request).await?).await?;
            if page.incomplete_search {
                return Err(invalid("incomplete blob search"));
            }
            if let Some(file) = page.files.into_iter().next() {
                self.check_child(&file)?;
                if file.name != name {
                    return Err(invalid("blob name did not match the requested hash"));
                }
                return Ok(Some(file));
            }
            let Some(next) = page.next_page_token else {
                return Ok(None);
            };
            page_token = Some(next);
        }
        Err(invalid("blob lookup exceeded the page limit"))
    }

    async fn download(
        &self,
        token: &str,
        media: Media,
    ) -> Result<Option<(Vec<u8>, String)>, AppError> {
        if !valid_id(&media.id) || !hex(&media.hash, 64) {
            return Err(invalid("invalid media ID or checksum"));
        }
        let response = send(
            self.http
                .get(format!("{FILES}/{}", media.id))
                .bearer_auth(token)
                .query(&[("alt", "media")]),
        )
        .await?;
        let body = bounded(success(response)?, MAX_MEDIA).await?;
        check_media_hash(&body, &media.hash)?;
        Ok(Some((body, media.id)))
    }
}

/// One `files.list` page from the staged-manifest lookup.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagedPage {
    files: Vec<File>,
    next_page_token: Option<String>,
    #[serde(default)]
    incomplete_search: bool,
}

/// The single staged manifest `key` in `folder_id`, from one lookup page.
/// Pure so every refusal is testable without Drive.
fn staged_manifest_from_page(
    page: StagedPage,
    key: &str,
    folder_id: &str,
) -> Result<Media, AppError> {
    if page.incomplete_search || page.next_page_token.is_some() {
        return Err(invalid("incomplete manifest search"));
    }
    let mut files = page.files.into_iter();
    let file = match (files.next(), files.next()) {
        (Some(file), None) => file,
        (None, _) => return Err(invalid("manifest was not staged for publication")),
        (Some(_), Some(_)) => {
            return Err(invalid(
                "manifest key matches more than one Drive file; remove the duplicate",
            ))
        }
    };
    check_child_of(&file, folder_id)?;
    if file.name != key {
        return Err(invalid("manifest name did not match the requested key"));
    }
    let hash = file
        .sha256_checksum
        .filter(|hash| hex(hash, 64))
        .ok_or_else(|| invalid("staged manifest checksum is missing"))?;
    Ok(Media { id: file.id, hash })
}

fn check_child_of(file: &File, folder_id: &str) -> Result<(), AppError> {
    if file.trashed
        || !valid_id(&file.id)
        || file.mime_type != BINARY
        || file.parents != [folder_id]
    {
        return Err(invalid("incorrect object type or sync folder membership"));
    }
    Ok(())
}

fn check_media_hash(body: &[u8], hash: &str) -> Result<(), AppError> {
    if hash_bytes(body) != hash {
        return Err(invalid("media checksum mismatch"));
    }
    Ok(())
}

fn require_vault_hash(body: Option<&str>, hash: &str) -> Result<(), AppError> {
    if body.is_some_and(|value| hash_bytes(value.as_bytes()) == hash) {
        Ok(())
    } else {
        Err(invalid(
            "published HEAD has a missing or changed vault identity",
        ))
    }
}

fn description(file: &File) -> Result<&str, AppError> {
    file.description
        .as_deref()
        .filter(|s| !s.is_empty() && s.len() <= MAX_METADATA / 2)
        .ok_or_else(|| invalid("missing or oversized sync metadata"))
}

fn validate_link(
    record: &Record,
    previous: Option<(&str, Option<&str>)>,
    slot: u64,
    seen: &mut HashSet<String>,
) -> Result<(), AppError> {
    match (&record.publication, previous) {
        (None, None) if slot == 0 => {}
        (Some(p), Some((tag, vault_hash)))
            if p.previous == tag
                && p.head.version == slot
                && manifest_key(&p.head.manifest_key, slot)
                && !p.head.updated_at.is_empty()
                && p.head.updated_at.len() <= 64
                && valid_id(&p.manifest.id)
                && hex(&p.manifest.hash, 64)
                && hex(&p.vault_hash, 64)
                && vault_hash.is_none_or(|hash| hash == p.vault_hash)
                && seen.insert(p.manifest.id.clone()) => {}
        _ => return Err(invalid("broken HEAD chain link")),
    }
    if !valid_id(&record.next_id) || seen.contains(&record.next_id) {
        return Err(invalid("invalid or reused successor ID"));
    }
    Ok(())
}

impl RemoteStore for GoogleDriveStore {
    async fn ensure_root(&self) -> Result<(), AppError> {
        self.get("HEAD").await?;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, AppError> {
        let token = self.drive.token().await?;
        match key {
            "HEAD" => self.refresh_tip(&token).await,
            "vault.json" => {
                let layout = self.layout(&token).await?;
                let body = self.vault(&token, &layout).await?;
                let tip = self.tip.lock().expect("Drive tip lock poisoned");
                if let Some(publication) =
                    tip.as_ref().and_then(|tip| tip.record.publication.as_ref())
                {
                    require_vault_hash(body.as_deref(), &publication.vault_hash)?;
                }
                Ok(body.map(|body| (body.into_bytes(), layout.vault_id)))
            }
            _ if key.starts_with("manifests/") => {
                // An accepted recovery checkpoint can load its manifest before
                // the engine's first HEAD read.
                let needs_tip = self.tip.lock().expect("Drive tip lock poisoned").is_none();
                if needs_tip {
                    self.refresh_tip(&token).await?;
                }
                let media = self
                    .tip
                    .lock()
                    .expect("Drive tip lock poisoned")
                    .as_ref()
                    .and_then(|tip| tip.manifests.get(key))
                    .cloned()
                    .ok_or_else(|| {
                        invalid("manifest is not referenced by the verified HEAD chain")
                    })?;
                let file = self
                    .file(&token, &media.id)
                    .await?
                    .ok_or_else(|| invalid("published manifest is missing or inaccessible"))?;
                self.check_child(&file)?;
                if file.sha256_checksum.as_deref() != Some(media.hash.as_str()) {
                    return Err(invalid("published manifest checksum changed"));
                }
                self.download(&token, media).await
            }
            _ => {
                let name = blob_name(key).ok_or_else(|| invalid("invalid blob key"))?;
                let Some(file) = self.find_blob(&token, name).await? else {
                    return Ok(None);
                };
                let hash = file
                    .sha256_checksum
                    .ok_or_else(|| invalid("blob checksum is missing"))?;
                self.download(&token, Media { id: file.id, hash }).await
            }
        }
    }

    async fn put(
        &self,
        key: &str,
        body: Vec<u8>,
        condition: PutCondition,
    ) -> Result<PutOutcome, AppError> {
        let token = self.drive.token().await?;
        if key == "HEAD" {
            return self.put_head(&token, &body, condition).await;
        }
        if !matches!(condition, PutCondition::IfNoneMatch) {
            return Err(invalid("sync objects are immutable"));
        }
        if key == "vault.json" {
            let layout = self.layout(&token).await?;
            super::engine::validate_drive_vault(&body)?;
            let value = std::str::from_utf8(&body)
                .map_err(|_| invalid("invalid vault identity encoding"))?;
            let created = self
                .child_create(&token, &layout.vault_id, key, Some(value), None)
                .await?;
            return match created {
                Some(_) => Ok(PutOutcome::Ok),
                None if self.vault(&token, &layout).await?.is_some() => {
                    Ok(PutOutcome::PreconditionFailed)
                }
                None => Err(invalid("vault identity ID is occupied but inaccessible")),
            };
        }
        let manifest = key
            .strip_prefix("manifests/")
            .and_then(|name| name.split_once('-'))
            .and_then(|(version, _)| version.parse::<u64>().ok())
            .is_some_and(|version| {
                (1..=MAX_CHAIN).contains(&version) && manifest_key(key, version)
            });
        let name = if manifest {
            key
        } else {
            blob_name(key).ok_or_else(|| invalid("invalid object key"))?
        };
        if body.len() > MAX_MEDIA {
            return Err(invalid("upload exceeds the size limit"));
        }
        let id = generate(&self.http, &token, 1).await?.remove(0);
        let hash = hash_bytes(&body);
        let file = self
            .child_create(&token, &id, name, None, Some(body))
            .await?
            .ok_or_else(|| invalid("generated media ID is occupied"))?;
        if file.sha256_checksum.as_deref() != Some(hash.as_str()) {
            return Err(invalid(
                "upload checksum did not match the submitted content",
            ));
        }
        if manifest {
            self.staged_manifests
                .lock()
                .expect("Drive manifest lock poisoned")
                .insert(key.into(), Media { id, hash });
        }
        Ok(PutOutcome::Ok)
    }

    async fn probe_conditional_writes(&self) -> Result<bool, AppError> {
        let token = self.drive.token().await?;
        self.layout(&token).await?;
        let id = generate(&self.http, &token, 1).await?.remove(0);
        let name = format!("Agentero sync probe {id}");
        self.child_create(&token, &id, &name, Some("original"), None)
            .await?
            .ok_or_else(|| invalid("new probe ID is occupied"))?;
        let duplicate: Result<bool, AppError> = async {
            let conflict = self
                .child_create(&token, &id, &name, Some("duplicate"), None)
                .await?
                .is_none();
            let file = self
                .file(&token, &id)
                .await?
                .ok_or_else(|| invalid("probe is missing"))?;
            self.check_child(&file)?;
            Ok(conflict && file.name == name && file.description.as_deref() == Some("original"))
        }
        .await;
        // Only clean up the unique ID after the first create was confirmed.
        let cleanup = send(
            self.http
                .delete(format!("{FILES}/{id}"))
                .bearer_auth(&token),
        )
        .await
        .and_then(success);
        let supported = duplicate?;
        cleanup?;
        Ok(supported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER_ID: &str = "folder1";
    const KEY: &str = "manifests/0000000001-0123456789abcdef0123456789abcdef.json.gz";

    fn file_json(name: &str, sha: Option<&str>, parent: &str) -> serde_json::Value {
        let mut file = serde_json::json!({
            "id": "file1",
            "name": name,
            "mimeType": BINARY,
            "trashed": false,
            "parents": [parent],
        });
        if let Some(sha) = sha {
            file["sha256Checksum"] = sha.into();
        }
        file
    }

    fn page(files: Vec<serde_json::Value>, next: Option<&str>) -> StagedPage {
        let mut page = serde_json::json!({ "files": files });
        if let Some(next) = next {
            page["nextPageToken"] = next.into();
        }
        serde_json::from_value(page).unwrap()
    }

    fn rejection(page: StagedPage) -> String {
        match staged_manifest_from_page(page, KEY, FOLDER_ID) {
            Ok(_) => panic!("accepted"),
            Err(e) => format!("{e} {e:?}"),
        }
    }

    /// 70: the staged-manifest lookup tells a missing manifest from a
    /// duplicated one, and refuses every other inconsistent page.
    #[test]
    fn staged_manifest_lookup_reports_each_failure_distinctly() {
        let sha = hash_bytes(b"manifest");
        let good = || file_json(KEY, Some(&sha), FOLDER_ID);

        let media = staged_manifest_from_page(page(vec![good()], None), KEY, FOLDER_ID).unwrap();
        assert_eq!(media.id, "file1");
        assert_eq!(media.hash, sha);

        let none = rejection(page(vec![], None));
        assert!(none.contains("not staged"), "{none}");
        let two = rejection(page(vec![good(), good()], None));
        assert!(two.contains("more than one"), "{two}");
        assert!(!two.contains("not staged"), "{two}");

        let paged = rejection(page(vec![good()], Some("next")));
        assert!(paged.contains("incomplete"), "{paged}");
        let mut incomplete = page(vec![good()], None);
        incomplete.incomplete_search = true;
        assert!(rejection(incomplete).contains("incomplete"));

        let missing = rejection(page(vec![file_json(KEY, None, FOLDER_ID)], None));
        assert!(missing.contains("checksum is missing"), "{missing}");
        let short = rejection(page(vec![file_json(KEY, Some("abc"), FOLDER_ID)], None));
        assert!(short.contains("checksum is missing"), "{short}");

        let renamed = rejection(page(
            vec![file_json("manifests/other", Some(&sha), FOLDER_ID)],
            None,
        ));
        assert!(renamed.contains("name did not match"), "{renamed}");
        let outside = rejection(page(vec![file_json(KEY, Some(&sha), "elsewhere")], None));
        assert!(outside.contains("folder membership"), "{outside}");
    }

    #[test]
    fn downloaded_manifest_must_match_its_checksum() {
        let sha = hash_bytes(b"manifest");
        assert!(check_media_hash(b"manifest", &sha).is_ok());
        let error = check_media_hash(b"tampered", &sha).unwrap_err();
        assert!(format!("{error} {error:?}").contains("checksum mismatch"));
    }
}
