//! Bounded, host-authorized HTTPS requests for plugin hosts.
//!
//! Each redirect is checked independently and DNS results are pinned to the
//! connection, so a hostname cannot pass validation and then rebind to a LAN
//! address. Applications supply grants from their own trusted registry.

use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use url::Url;

const MAX_REDIRECTS: usize = 5;
const MAX_RESPONSE_BYTES: usize = 192 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest file `net.download` will write into the Vault. Larger than a text
/// response because papers and attachments are legitimately tens of megabytes,
/// still bounded so one call cannot fill the disk.
pub const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
/// `net.download` timeout. The call is synchronous, so there is no progress or
/// cancellation; the deadline is the only bound on a slow transfer.
///
/// The broker call runs inside the worker's invocation budget, so a longer
/// deadline could never be reached. Kept equal to the longest invocation budget
/// (`agentero_plugin_host::CLI_TIME_LIMIT`, 30 s); `agentero-plugin-service`
/// tests assert the two stay in step.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Serialize)]
pub struct FetchResponse {
    pub status: u16,
    pub url: String,
    pub body: String,
}

/// Result of a download. The file is already in the Vault; the plugin gets no
/// bytes back, only what it needs to reference the file it asked for.
#[derive(Debug, Serialize)]
pub struct DownloadResponse {
    /// Vault-relative path, normalized with `/` separators.
    pub path: String,
    pub bytes: u64,
    /// Lowercase hex SHA-256 of the written bytes.
    pub sha256: String,
    pub url: String,
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113))
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(ip) = ip.to_ipv4_mapped() {
        return public_v4(ip);
    }
    let s = ip.segments();
    // Globally routable unicast only; exclude transition, protocol-assignment,
    // benchmarking and documentation blocks.
    (s[0] & 0xe000) == 0x2000
        && !(s[0] == 0x2001 && (s[1] <= 0x01ff || s[1] == 0x0db8))
        && s[0] != 0x2002
        && !(s[0] == 0x3fff && s[1] <= 0x0fff)
}

/// Test-only: a local mock server speaks plain HTTP on loopback. Production
/// builds never take this branch, so the https-only and public-address rules
/// stay exactly as strict as they are for a real plugin.
#[cfg(test)]
fn test_endpoint(url: &Url) -> bool {
    url.scheme() == "http"
        && url
            .host_str()
            .is_some_and(|host| matches!(host, "127.0.0.1" | "localhost" | "[::1]"))
}

#[cfg(test)]
fn test_address(ip: IpAddr) -> bool {
    ip.is_loopback()
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

/// Whether a declared host pattern covers a bare hostname (no URL involved).
fn authorized_host_host_only(host: &str, declared_hosts: &[String]) -> bool {
    let host = host.to_ascii_lowercase();
    declared_hosts.iter().any(|item| {
        let item = item.to_ascii_lowercase();
        match item.strip_prefix("*.") {
            Some(suffix) => host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}")),
            None => item == host,
        }
    })
}

fn authorized_host(
    url: &Url,
    declared_hosts: &[String],
    grants: &[String],
) -> Result<String, String> {
    #[cfg(test)]
    let test_http = test_endpoint(url);
    #[cfg(not(test))]
    let test_http = false;
    if (url.scheme() != "https" && !test_http)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("plugin_network_https_required".into());
    }
    let host = url
        .host_str()
        .ok_or("plugin_invalid_url")?
        .to_ascii_lowercase();
    let declared = declared_hosts.iter().any(|item| {
        let item = item.to_ascii_lowercase();
        if let Some(suffix) = item.strip_prefix("*.") {
            host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}"))
        } else {
            item == host
        }
    });
    if !declared || !grants.iter().any(|grant| grant == &format!("net:{host}")) {
        return Err("plugin_permission_denied".into());
    }
    Ok(host)
}

/// A credential the host attaches to one outbound request.
///
/// The plugin never sees `value`; it only names a declared `network.secrets`
/// key and the host resolves the token.
pub struct Credential<'a> {
    pub header: &'a str,
    pub value: &'a str,
    /// Hosts allowed to receive this header. A redirect to another host drops it.
    pub hosts: &'a [String],
}

fn header_allowed(host: &str, hosts: &[String]) -> bool {
    hosts.iter().any(|item| {
        let item = item.to_ascii_lowercase();
        match item.strip_prefix("*.") {
            Some(suffix) => host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}")),
            None => item == host,
        }
    })
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn valid_plugin_id(plugin_id: &str) -> bool {
    !plugin_id.is_empty()
        && plugin_id.len() <= 80
        && plugin_id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b".-".contains(&c))
}

/// Build a client whose DNS is pinned to the addresses we just validated, so a
/// hostname cannot pass validation and then rebind to a LAN address.
fn pinned_client(
    plugin_id: &str,
    host: &str,
    addrs: &[std::net::SocketAddr],
    timeout: Duration,
) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .resolve_to_addrs(host, addrs)
        .user_agent(format!("Agentero-Plugin/{plugin_id}"))
        .build()
        .map_err(|_| "plugin_network_failed".to_string())
}

/// Resolve and validate every address for one hop.
async fn resolve_hop(host: &str, port: u16) -> Result<Vec<std::net::SocketAddr>, String> {
    let addrs: Vec<_> =
        tokio::time::timeout(REQUEST_TIMEOUT, tokio::net::lookup_host((host, port)))
            .await
            .map_err(|_| "plugin_network_timeout")?
            .map_err(|_| "plugin_network_dns_failed")?
            .collect();
    #[cfg(test)]
    let denied = addrs
        .iter()
        .any(|addr| !public_ip(addr.ip()) && !test_address(addr.ip()));
    #[cfg(not(test))]
    let denied = addrs.iter().any(|addr| !public_ip(addr.ip()));
    if addrs.is_empty() || denied {
        return Err("plugin_network_address_denied".into());
    }
    Ok(addrs)
}

fn validate_credential(
    credential: &Credential<'_>,
    declared_hosts: &[String],
) -> Result<(), String> {
    if !valid_header_name(credential.header) || credential.value.len() > 8192 {
        return Err("plugin_invalid_secret".into());
    }
    // A header can only be attached to a host the manifest also declares.
    if !credential
        .hosts
        .iter()
        .all(|host| authorized_host_host_only(host, declared_hosts))
    {
        return Err("plugin_invalid_secret".into());
    }
    Ok(())
}

fn redirect_target(url: &Url, response: &reqwest::Response) -> Result<Url, String> {
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or("plugin_network_invalid_redirect")?;
    url.join(location)
        .map_err(|_| "plugin_network_invalid_redirect".to_string())
}

/// Perform a GET. No application cookies, proxy credentials or automatic
/// redirects are used. A caller can cancel this future by dropping it.
pub async fn fetch(
    plugin_id: &str,
    raw_url: &str,
    declared_hosts: &[String],
    grants: &[String],
    credential: Option<Credential<'_>>,
) -> Result<FetchResponse, String> {
    if !valid_plugin_id(plugin_id) {
        return Err("plugin_invalid_manifest".into());
    }
    if let Some(credential) = credential.as_ref() {
        validate_credential(credential, declared_hosts)?;
    }
    let mut url = Url::parse(raw_url).map_err(|_| "plugin_invalid_url")?;
    for step in 0..=MAX_REDIRECTS {
        let host = authorized_host(&url, declared_hosts, grants)?;
        let port = url.port_or_known_default().ok_or("plugin_invalid_url")?;
        let addrs = resolve_hop(&host, port).await?;
        let client = pinned_client(plugin_id, &host, &addrs, REQUEST_TIMEOUT)?;
        let mut request = client.get(url.clone());
        if let Some(credential) = credential.as_ref() {
            if header_allowed(&host, credential.hosts) {
                request = request.header(credential.header, credential.value);
            }
        }
        let mut response = request.send().await.map_err(|_| "plugin_network_failed")?;
        if response.status().is_redirection() {
            if step == MAX_REDIRECTS {
                return Err("plugin_network_redirect_limit".into());
            }
            url = redirect_target(&url, &response)?;
            continue;
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_RESPONSE_BYTES as u64)
        {
            return Err("plugin_network_response_too_large".into());
        }
        let status = response.status().as_u16();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "plugin_network_failed")?
        {
            if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err("plugin_network_response_too_large".into());
            }
            body.extend_from_slice(&chunk);
        }
        let body = String::from_utf8(body).map_err(|_| "plugin_network_invalid_utf8")?;
        return Ok(FetchResponse {
            status,
            url: url.to_string(),
            body,
        });
    }
    Err("plugin_network_redirect_limit".into())
}

/// Everything one download needs that is not the credential.
pub struct DownloadRequest<'a> {
    pub plugin_id: &'a str,
    pub url: &'a str,
    pub declared_hosts: &'a [String],
    pub grants: &'a [String],
    /// Vault-relative path the caller already validated; echoed back unchanged.
    pub rel: &'a str,
    pub dest: &'a std::path::Path,
    pub max_bytes: u64,
}

/// Download one file into the Vault.
///
/// Bytes go straight to a sibling temporary file and are renamed into place only
/// after the whole body arrives and the size limit holds, so a failed or
/// oversized transfer never leaves a partial file at `dest`. The plugin receives
/// the path, byte count and SHA-256 — never the content.
///
/// `dest` must already be a validated, Vault-relative path; callers run their
/// own write guard (unsaved editors, multi-window, cancellation) before this.
pub async fn download(
    request: DownloadRequest<'_>,
    credential: Option<Credential<'_>>,
) -> Result<DownloadResponse, String> {
    download_with_deadline(request, credential, DOWNLOAD_TIMEOUT).await
}

/// Error for a `net.download` that ran out of time. It names the limit and the
/// likely cause so a CLI or agent caller can tell a slow transfer from a hung
/// plugin. Hosts also map a worker timeout during a download to this error.
pub fn download_timeout_error() -> String {
    format!(
        "plugin_download_timeout: the download took longer than {} s; the file is too large or the network is too slow",
        DOWNLOAD_TIMEOUT.as_secs()
    )
}

async fn download_with_deadline(
    request: DownloadRequest<'_>,
    credential: Option<Credential<'_>>,
    deadline: Duration,
) -> Result<DownloadResponse, String> {
    use sha2::{Digest, Sha256};
    use std::io::Write as _;

    let DownloadRequest {
        plugin_id,
        url: raw_url,
        declared_hosts,
        grants,
        rel,
        dest,
        max_bytes,
    } = request;

    if !valid_plugin_id(plugin_id) {
        return Err("plugin_invalid_manifest".into());
    }
    if let Some(credential) = credential.as_ref() {
        validate_credential(credential, declared_hosts)?;
    }
    let mut url = Url::parse(raw_url).map_err(|_| "plugin_invalid_url")?;
    for step in 0..=MAX_REDIRECTS {
        let host = authorized_host(&url, declared_hosts, grants)?;
        let port = url.port_or_known_default().ok_or("plugin_invalid_url")?;
        let addrs = resolve_hop(&host, port).await?;
        let client = pinned_client(plugin_id, &host, &addrs, deadline)?;
        let mut request = client.get(url.clone());
        if let Some(credential) = credential.as_ref() {
            if header_allowed(&host, credential.hosts) {
                request = request.header(credential.header, credential.value);
            }
        }
        let mut response = request.send().await.map_err(transfer_error)?;
        if response.status().is_redirection() {
            if step == MAX_REDIRECTS {
                return Err("plugin_network_redirect_limit".into());
            }
            url = redirect_target(&url, &response)?;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!(
                "plugin_network_status:{}",
                response.status().as_u16()
            ));
        }
        if response
            .content_length()
            .is_some_and(|size| size > max_bytes)
        {
            return Err("plugin_network_response_too_large".into());
        }

        // Same directory as the target so the final rename stays on one volume.
        let parent = dest.parent().ok_or("plugin_invalid_path")?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|_| "plugin_download_failed".to_string())?;
        let mut temp = tempfile::Builder::new()
            .prefix(".agentero-download-")
            .tempfile_in(parent)
            .map_err(|_| "plugin_download_failed".to_string())?;

        let mut hasher = Sha256::new();
        let mut written: u64 = 0;
        let result = tokio::time::timeout(deadline, async {
            while let Some(chunk) = response.chunk().await.map_err(transfer_error)? {
                written = written.saturating_add(chunk.len() as u64);
                if written > max_bytes {
                    return Err("plugin_network_response_too_large".to_string());
                }
                hasher.update(&chunk);
                temp.write_all(&chunk)
                    .map_err(|_| "plugin_download_failed".to_string())?;
            }
            Ok::<(), String>(())
        })
        .await;
        match result {
            Ok(Ok(())) => {}
            // Dropping `temp` removes the partial file on both error paths.
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err(download_timeout_error()),
        }
        temp.as_file()
            .sync_all()
            .map_err(|_| "plugin_download_failed".to_string())?;
        temp.persist(dest)
            .map_err(|_| "plugin_download_failed".to_string())?;
        return Ok(DownloadResponse {
            path: rel.to_string(),
            bytes: written,
            sha256: hex::encode(hasher.finalize()),
            url: url.to_string(),
        });
    }
    Err("plugin_network_redirect_limit".into())
}

/// The client-wide deadline reports through reqwest; keep it the same error as
/// the body deadline so callers see one timeout code for a download.
fn transfer_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        download_timeout_error()
    } else {
        "plugin_network_failed".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_private_and_special_address_ranges() {
        for raw in [
            "127.0.0.1",
            "10.0.0.2",
            "100.64.0.1",
            "169.254.169.254",
            "192.168.0.1",
            "198.18.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "2002::1",
        ] {
            assert!(!public_ip(raw.parse().unwrap()), "{raw}");
        }
        for raw in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
            assert!(public_ip(raw.parse().unwrap()), "{raw}");
        }
    }

    #[test]
    fn both_declaration_and_exact_host_grant_are_required() {
        let declared = vec!["*.example.org".to_string()];
        let grants = vec!["net:api.example.org".to_string()];
        let check = |raw: &str| authorized_host(&Url::parse(raw).unwrap(), &declared, &grants);
        assert!(check("https://api.example.org/x").is_ok());
        assert!(check("http://api.example.org/x").is_err());
        assert!(check("https://user@api.example.org/x").is_err());
        assert!(check("https://example.org/x").is_err());
        assert!(check("https://evil.example.org/x").is_err());
        assert!(check("https://api.example.org.evil/x").is_err());
    }

    // ---- net.download against a local mock server ----
    //
    // These live in-module so `#[cfg(test)]` relaxations in `authorized_host`
    // and `resolve_hop` apply: an integration test is compiled without `cfg(test)`
    // and would see the strict https / public-address rules instead.

    mod download_tests {
        use super::*;
        use std::{
            collections::HashMap,
            io::{Read, Write},
            net::{TcpListener, TcpStream},
            sync::{
                atomic::{AtomicBool, AtomicUsize, Ordering},
                Arc, Mutex,
            },
            time::Duration,
        };

        struct Route {
            status: u16,
            body: Vec<u8>,
            location: Option<String>,
        }

        struct MockServer {
            base: String,
            seen: Arc<Mutex<HashMap<String, Vec<String>>>>,
            hits: Arc<AtomicUsize>,
            shutdown: Arc<AtomicBool>,
        }

        impl MockServer {
            fn start(routes: Vec<(&'static str, Route)>) -> Self {
                let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
                let port = listener.local_addr().unwrap().port();
                let base = format!("http://127.0.0.1:{port}");
                let seen = Arc::new(Mutex::new(HashMap::new()));
                let hits = Arc::new(AtomicUsize::new(0));
                let shutdown = Arc::new(AtomicBool::new(false));
                let table = Arc::new(
                    routes
                        .into_iter()
                        .map(|(path, route)| (path.to_string(), route))
                        .collect::<HashMap<_, _>>(),
                );
                let log = seen.clone();
                let count = hits.clone();
                let stop = shutdown.clone();
                std::thread::spawn(move || {
                    listener.set_nonblocking(true).unwrap();
                    while !stop.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((socket, _)) => {
                                let table = table.clone();
                                let log = log.clone();
                                let count = count.clone();
                                std::thread::spawn(move || serve(socket, &table, &log, &count));
                            }
                            Err(_) => std::thread::sleep(Duration::from_millis(10)),
                        }
                    }
                });
                Self {
                    base,
                    seen,
                    hits,
                    shutdown,
                }
            }

            fn url(&self, path: &str) -> String {
                format!("{}{path}", self.base)
            }

            /// Bare host without the port: grants and manifests name hosts only.
            fn host(&self) -> String {
                self.base
                    .trim_start_matches("http://")
                    .split(':')
                    .next()
                    .unwrap()
                    .to_string()
            }
        }

        impl Drop for MockServer {
            fn drop(&mut self) {
                self.shutdown.store(true, Ordering::Relaxed);
            }
        }

        fn serve(
            mut socket: TcpStream,
            routes: &HashMap<String, Route>,
            seen: &Mutex<HashMap<String, Vec<String>>>,
            hits: &AtomicUsize,
        ) {
            // macOS and Windows hand the listener's non-blocking mode to the
            // accepted socket; the read would then miss a late request.
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0u8; 4096];
            let read = socket.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let mut lines = request.lines();
            let path = lines
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            let authorization = lines
                .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                .map(|line| line["authorization:".len()..].trim().to_string());
            hits.fetch_add(1, Ordering::Relaxed);
            seen.lock()
                .unwrap()
                .entry(path.clone())
                .or_default()
                .extend(authorization);

            let Some(route) = routes.get(&path) else {
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                return;
            };
            if let Some(location) = route.location.as_ref() {
                let reply = format!(
                    "HTTP/1.1 {status} Moved\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    status = route.status
                );
                let _ = socket.write_all(reply.as_bytes());
                return;
            }
            let header = format!(
                "HTTP/1.1 {status} OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
                status = route.status,
                len = route.body.len()
            );
            let _ = socket.write_all(header.as_bytes());
            let _ = socket.write_all(&route.body);
        }

        fn ok(body: Vec<u8>) -> Route {
            Route {
                status: 200,
                body,
                location: None,
            }
        }

        fn redirect(to: &str) -> Route {
            Route {
                status: 302,
                body: Vec::new(),
                location: Some(to.to_string()),
            }
        }

        fn grants(server: &MockServer) -> Vec<String> {
            vec![format!("net:{}", server.host())]
        }

        fn hosts(server: &MockServer) -> Vec<String> {
            vec![server.host()]
        }

        #[tokio::test]
        async fn writes_a_binary_file_and_reports_its_digest() {
            let payload: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
            let server = MockServer::start(vec![("/paper.pdf", ok(payload.clone()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("papers/demo/paper.pdf");

            let response = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/paper.pdf"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "papers/demo/paper.pdf",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap();

            assert_eq!(std::fs::read(&dest).unwrap(), payload);
            assert_eq!(response.path, "papers/demo/paper.pdf");
            assert_eq!(response.bytes, 4096);
            assert_eq!(response.sha256.len(), 64);
            assert!(response.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            // The reply carries no content, only the reference.
            let json = serde_json::to_value(&response).unwrap();
            assert!(json.get("body").is_none());
            assert!(json.get("content").is_none());
        }

        #[tokio::test]
        async fn a_body_over_the_limit_leaves_no_file_behind() {
            let server = MockServer::start(vec![("/big.bin", ok(vec![7u8; 64 * 1024]))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("big.bin");

            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/big.bin"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "big.bin",
                    dest: &dest,
                    max_bytes: 1024,
                },
                None,
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_network_response_too_large");
            assert!(
                !dest.exists(),
                "partial file must not be left at the target"
            );
            let leftovers: Vec<_> = std::fs::read_dir(vault.path())
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect();
            assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
        }

        #[tokio::test]
        async fn a_host_outside_the_grant_is_refused_before_any_request() {
            let server = MockServer::start(vec![("/paper.pdf", ok(b"pdf".to_vec()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("paper.pdf");

            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/paper.pdf"),
                    declared_hosts: &hosts(&server),
                    grants: &[],
                    rel: "paper.pdf",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_permission_denied");
            assert!(!dest.exists());
            assert_eq!(server.hits.load(Ordering::Relaxed), 0);
        }

        #[tokio::test]
        async fn a_declared_host_without_a_grant_is_also_refused() {
            let server = MockServer::start(vec![("/paper.pdf", ok(b"pdf".to_vec()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("paper.pdf");

            // Declared in the manifest but not granted by the user.
            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/paper.pdf"),
                    declared_hosts: &hosts(&server),
                    grants: &["net:example.org".to_string()],
                    rel: "paper.pdf",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_permission_denied");
            assert_eq!(server.hits.load(Ordering::Relaxed), 0);
        }

        #[tokio::test]
        async fn follows_a_redirect_to_another_granted_path() {
            let server = MockServer::start(vec![
                ("/start", redirect("/final")),
                ("/final", ok(b"redirected body".to_vec())),
            ]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("out.bin");

            let response = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/start"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "out.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap();

            assert_eq!(std::fs::read(&dest).unwrap(), b"redirected body");
            assert!(response.url.ends_with("/final"));
        }

        #[tokio::test]
        async fn a_redirect_off_the_granted_host_is_refused() {
            let server =
                MockServer::start(vec![("/start", redirect("https://evil.example.org/x"))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("out.bin");

            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/start"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "out.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_permission_denied");
            assert!(!dest.exists());
        }

        #[tokio::test]
        async fn a_named_account_attaches_a_bearer_header() {
            let server = MockServer::start(vec![("/drive/file", ok(b"file bytes".to_vec()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("drive/file.bin");

            download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/drive/file"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "drive/file.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                Some(Credential {
                    header: "Authorization",
                    value: "Bearer test-token",
                    hosts: &hosts(&server),
                }),
            )
            .await
            .unwrap();

            let seen = server.seen.lock().unwrap();
            assert_eq!(
                seen.get("/drive/file").unwrap(),
                &vec!["Bearer test-token".to_string()]
            );
        }

        #[tokio::test]
        async fn a_credential_scoped_to_another_host_is_not_attached() {
            let server = MockServer::start(vec![("/drive/file", ok(b"file bytes".to_vec()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("file.bin");
            // Both hosts must be declared; only the other one is allowlisted for
            // the credential, so this request goes out bare.
            let declared = vec![server.host(), "other.example.org".to_string()];
            let other = vec!["other.example.org".to_string()];

            download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/drive/file"),
                    declared_hosts: &declared,
                    grants: &grants(&server),
                    rel: "file.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                Some(Credential {
                    header: "Authorization",
                    value: "Bearer test-token",
                    hosts: &other,
                }),
            )
            .await
            .unwrap();

            let seen = server.seen.lock().unwrap();
            assert!(seen.get("/drive/file").unwrap().is_empty());
        }

        #[tokio::test]
        async fn a_credential_for_an_undeclared_host_is_rejected_up_front() {
            let server = MockServer::start(vec![("/file", ok(b"x".to_vec()))]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("file.bin");
            let undeclared = vec!["undeclared.example.org".to_string()];

            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/file"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "file.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                Some(Credential {
                    header: "Authorization",
                    value: "Bearer test-token",
                    hosts: &undeclared,
                }),
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_invalid_secret");
            assert_eq!(server.hits.load(Ordering::Relaxed), 0);
        }

        #[tokio::test]
        async fn a_non_success_status_fails_without_writing() {
            let server = MockServer::start(vec![(
                "/missing",
                Route {
                    status: 404,
                    body: Vec::new(),
                    location: None,
                },
            )]);
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("missing.bin");

            let error = download(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &server.url("/missing"),
                    declared_hosts: &hosts(&server),
                    grants: &grants(&server),
                    rel: "missing.bin",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
            )
            .await
            .unwrap_err();

            assert_eq!(error, "plugin_network_status:404");
            assert!(!dest.exists());
        }

        /// Headers and a few bytes arrive, then the body stalls past the deadline.
        fn stalling_server() -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buffer = [0u8; 4096];
                let _ = socket.read(&mut buffer);
                let _ = socket.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\npartial-bytes",
                );
                let _ = socket.flush();
                std::thread::sleep(Duration::from_secs(3));
            });
            (format!("http://127.0.0.1:{port}"), handle)
        }

        #[tokio::test]
        async fn a_stalled_download_times_out_with_a_clear_error_and_no_partial_file() {
            let (base, server) = stalling_server();
            let host = "127.0.0.1".to_string();
            let vault = tempfile::tempdir().unwrap();
            let dest = vault.path().join("papers/big/paper.pdf");

            let error = download_with_deadline(
                DownloadRequest {
                    plugin_id: "com.example.plugin",
                    url: &format!("{base}/big.pdf"),
                    declared_hosts: std::slice::from_ref(&host),
                    grants: &[format!("net:{host}")],
                    rel: "papers/big/paper.pdf",
                    dest: &dest,
                    max_bytes: MAX_DOWNLOAD_BYTES,
                },
                None,
                Duration::from_millis(400),
            )
            .await
            .unwrap_err();

            assert!(error.starts_with("plugin_download_timeout:"), "{error}");
            assert!(error.contains("30 s"), "{error}");
            assert!(
                error.contains("too large") && error.contains("too slow"),
                "{error}"
            );
            // Neither the target nor the sibling temporary file is left behind.
            assert!(!dest.exists());
            let leftovers: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert!(leftovers.is_empty(), "{leftovers:?}");
            server.join().unwrap();
        }
    }
}
