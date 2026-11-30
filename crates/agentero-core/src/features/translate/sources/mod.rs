pub mod azure;
pub mod cnki;
pub mod deepl;
pub mod google_cloud;
pub mod hunyuan_mt;
pub mod huoshanweb;
pub mod index_translate;
pub mod openai_compatible;
pub mod tencent_transmart;
// LOCAL VERIFICATION ONLY — remove with the file before committing.
#[cfg(test)]
mod transport_local_tests;

pub(crate) use super::{http_err, lang_base, optional_endpoint, read_body, required_api_key};

use crate::error::AppError;
use crate::http;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Share of a request's budget allowed for DNS + TCP + TLS.
///
/// reqwest's total `timeout` cannot say which stage stalled: a request that
/// never connected and one that connected but got no answer both end as
/// "timeout". A connect deadline inside the same budget (never longer) makes a
/// stalled connection fail as `connect_timeout`, so a plain `timeout` then
/// means the session was up and the service did not answer in time.
pub(crate) fn connect_budget(timeout: Duration) -> Duration {
    (timeout * 3 / 4)
        .max(Duration::from_millis(500))
        .min(timeout)
}

/// HTTP client for a machine-translation request: the shared proxy and
/// redirect policy, the request budget, and [`connect_budget`].
pub(crate) fn mt_client(timeout: Duration, user_agent: &str) -> Result<reqwest::Client, AppError> {
    http::client_builder()
        .timeout(timeout)
        .connect_timeout(connect_budget(timeout))
        .user_agent(user_agent)
        .redirect(reqwest::redirect::Policy::limited(
            http::DEFAULT_REDIRECT_LIMIT,
        ))
        .build()
        .map_err(|e| AppError::message(format!("http client: {e}")))
}

/// Why a request got no HTTP response, as a fixed label.
///
/// reqwest's `Display` only says "error sending request for url (…)": it names
/// the URL (a GET query can carry source text) and hides the cause. The label
/// comes from the error's own flags and its `source()` chain:
///
/// - `connect_timeout`: no connection (DNS, TCP or TLS) within
///   [`connect_budget`]. Which of the three stalled is not known here; the
///   `translate.transport.diag` line checks DNS and a bare TCP connect.
/// - `timeout`: connected, but no complete answer within the request budget.
/// - `dns`, `refused`, `reset`, `unreachable`, `eof`, `certificate` (the
///   server's certificate was rejected, e.g. expired), `tls`, `proxy`.
/// - `connect` / `request`: anything else, by reqwest's own flags.
pub(crate) fn transport_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        return if error.is_connect() {
            "connect_timeout"
        } else {
            "timeout"
        };
    }
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            match io.kind() {
                ErrorKind::TimedOut => return "timeout",
                ErrorKind::ConnectionRefused => return "refused",
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => return "reset",
                ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable => return "unreachable",
                ErrorKind::UnexpectedEof => return "eof",
                _ => {}
            }
        }
        let text = cause.to_string().to_ascii_lowercase();
        if text.contains("dns error") || text.contains("failed to lookup address") {
            return "dns";
        }
        if text.contains("certificate") {
            return "certificate";
        }
        if text.contains("handshake") || text.contains("tls") {
            return "tls";
        }
        if text.contains("proxy") || text.contains("socks") {
            return "proxy";
        }
        if text.contains("connection closed") {
            return "eof";
        }
        source = cause.source();
    }
    if error.is_connect() {
        "connect"
    } else {
        "request"
    }
}

/// Error for a translation request that never got a response.
///
/// Keeps the `error sending request` marker the WebView maps to its
/// "cannot reach the translation service" text, adds the [`transport_kind`]
/// label, and drops the URL. The log line carries only fixed fields. A
/// connection-stage failure also starts [`spawn_connect_diagnosis`].
pub(crate) fn send_error(provider: &str, error: reqwest::Error) -> AppError {
    let kind = transport_kind(&error);
    log::warn!(
        target: "agentero::translate",
        "translate.transport provider={provider} kind={kind} connect={} timeout={} proxy={}",
        error.is_connect(),
        error.is_timeout(),
        http::effective_proxy_url().is_some(),
    );
    if is_connection_stage(kind) {
        if let Some(url) = error.url() {
            if let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) {
                spawn_connect_diagnosis(host.to_string(), port);
            }
        }
    }
    AppError::message(format!(
        "{provider} request failed: error sending request ({kind})"
    ))
}

/// Kinds where the connection itself never came up.
fn is_connection_stage(kind: &str) -> bool {
    matches!(
        kind,
        "connect_timeout" | "connect" | "dns" | "refused" | "reset" | "unreachable" | "tls"
    )
}

/// One diagnosis per host per interval, so a batch of failing requests does
/// not open a burst of probe connections.
const DIAG_INTERVAL: Duration = Duration::from_secs(60);
const DIAG_STEP_TIMEOUT: Duration = Duration::from_secs(3);
static LAST_DIAG: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// After a connection-stage failure, check in the background whether the host
/// resolves and accepts a bare TCP connection, then log one fixed-field line:
/// `translate.transport.diag host=… dns=… addrs=… fake_ip=… tcp=… tcp_ms=…`.
/// Nothing is written to the socket: no TLS, no request, no text. `tcp=ok`
/// after a `connect_timeout` places the stall after the TCP handshake (TLS or
/// a middlebox); `tcp=timeout` places it in TCP. With a proxy configured the
/// request never dialled the host itself, so the probe is skipped. `fake_ip`
/// flags 198.18.0.0/15, the range proxy TUN modes hand out as DNS answers.
fn spawn_connect_diagnosis(host: String, port: u16) {
    if http::effective_proxy_url().is_some() {
        return;
    }
    {
        let mut guard = LAST_DIAG.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        let now = Instant::now();
        if map
            .get(&host)
            .is_some_and(|at| now.duration_since(*at) < DIAG_INTERVAL)
        {
            return;
        }
        map.insert(host.clone(), now);
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        let line = diagnose_connect(&host, port).await;
        log::warn!(target: "agentero::translate", "translate.transport.diag host={host} {line}");
    });
}

pub(crate) async fn diagnose_connect(host: &str, port: u16) -> String {
    let lookup =
        tokio::time::timeout(DIAG_STEP_TIMEOUT, tokio::net::lookup_host((host, port))).await;
    let addrs: Vec<SocketAddr> = match lookup {
        Ok(Ok(found)) => found.take(4).collect(),
        Ok(Err(_)) => return "dns=fail".to_string(),
        Err(_) => return "dns=timeout".to_string(),
    };
    let Some(first) = addrs.first().copied() else {
        return "dns=empty".to_string();
    };
    let listed = addrs
        .iter()
        .map(|a| a.ip().to_string())
        .collect::<Vec<_>>()
        .join(",");
    let fake_ip = addrs.iter().any(|a| is_fake_ip(a.ip()));
    let started = Instant::now();
    let tcp = match tokio::time::timeout(DIAG_STEP_TIMEOUT, tokio::net::TcpStream::connect(first))
        .await
    {
        Ok(Ok(_stream)) => "ok",
        Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => "refused",
        Ok(Err(_)) => "error",
        Err(_) => "timeout",
    };
    format!(
        "dns=ok addrs={listed} fake_ip={fake_ip} tcp={tcp} tcp_ms={}",
        started.elapsed().as_millis()
    )
}

/// 198.18.0.0/15: the benchmark range Clash / Mihomo style TUN proxies use for
/// fake-IP DNS answers.
fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 198 && (b == 18 || b == 19)
        }
        IpAddr::V6(_) => false,
    }
}
