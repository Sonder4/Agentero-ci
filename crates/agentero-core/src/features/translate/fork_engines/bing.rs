//! Bing Translator free web endpoint (`bing`).
//!
//! UNOFFICIAL: this scrapes the bing.com translator page and replays its form
//! post. It depends on the page markup (`IG:"…"`, `data-iid="translator.…"`,
//! `params_AbusePreventionHelper = [key,"token",ttl]`) and on the
//! `ttranslatev3` response shape, so a Bing redesign can break it at any time.
//! The older `edge.microsoft.com/translate/auth` token route used before
//! `232872fe5` now answers 404.
//!
//! Flow: GET <https://www.bing.com/translator>, parse IG / IID / key / token,
//! then POST `ttranslatev3?isVertical=1&IG=..&IID=..` with the form fields
//! `fromLang`, `to`, `text`, `token`, `key`. The session is cached process-wide
//! until its token expires. A failed request drops the cache, fetches the page
//! once more and retries once; it never loops.

use crate::error::AppError;
use crate::http;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PAGE_URL: &str = "https://www.bing.com/translator";
const DEFAULT_ORIGIN: &str = "https://www.bing.com";
/// Hosts the translator page may land on after its regional redirect.
const BING_HOSTS: &[&str] = &["www.bing.com", "cn.bing.com", "bing.com"];

/// The web form rejects a request above ~1000 characters with
/// `{"statusCode":400}` (989 passed, 1034 failed on 2026-11-28).
const MAX_CHUNK_CHARS: usize = 1000;

/// Upper bound on token reuse, and the margin taken off Bing's own TTL.
const MAX_SESSION_TTL: Duration = Duration::from_secs(60 * 60);
const SESSION_TTL_MARGIN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
struct BingSession {
    /// `https://<host>` that served the page; the form post goes there.
    origin: String,
    ig: String,
    iid: String,
    key: String,
    token: String,
    ttl: Duration,
}

struct CachedSession {
    session: BingSession,
    expires_at: Instant,
}

static SESSION: Mutex<Option<CachedSession>> = Mutex::new(None);

pub(super) async fn translate_bing(
    text: &str,
    source: &str,
    target: &str,
    timeout: Duration,
) -> Result<String, AppError> {
    let client = super::super::sources::mt_client(timeout, http::BROWSER_USER_AGENT)?;
    let from = if source == "auto" {
        "auto-detect".to_string()
    } else {
        bing_lang(source)
    };
    let to = bing_lang(target);
    let joiner = if is_cjk_lang(&to) { "" } else { " " };
    let mut out = Vec::new();
    for chunk in split_chunks(text, MAX_CHUNK_CHARS) {
        out.push(translate_chunk(&client, chunk, &from, &to).await?);
    }
    Ok(out.join(joiner))
}

async fn translate_chunk(
    client: &reqwest::Client,
    text: &str,
    from: &str,
    to: &str,
) -> Result<String, AppError> {
    let session = load_session(client, false).await?;
    match post_once(client, &session, text, from, to).await {
        Ok(translated) => Ok(translated),
        Err(Attempt::Fatal(error)) => Err(error),
        Err(Attempt::Retry(first)) => {
            log::debug!(target: "agentero::translate", "bing retry with a fresh page: {first}");
            let fresh = load_session(client, true).await?;
            post_once(client, &fresh, text, from, to)
                .await
                .map_err(Attempt::into_error)
        }
    }
}

/// Cached session, or a freshly scraped one when `refresh` is set or the cache
/// is empty or expired.
async fn load_session(client: &reqwest::Client, refresh: bool) -> Result<BingSession, AppError> {
    if !refresh {
        let guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_ref() {
            if Instant::now() < cached.expires_at {
                return Ok(cached.session.clone());
            }
        }
    }
    let resp = client
        .get(PAGE_URL)
        .send()
        .await
        .map_err(|e| super::super::sources::send_error("Bing translator page", e))?;
    let origin = session_origin(resp.url())
        .ok_or_else(|| AppError::message("Bing translator page redirected away from bing.com"))?;
    let (status, body) = super::super::read_body(resp).await?;
    if !status.is_success() {
        return Err(super::super::http_err(
            status,
            &body,
            "Bing translator page",
        ));
    }
    let mut session = parse_session(&body)?;
    session.origin = origin;
    let ttl = session
        .ttl
        .min(MAX_SESSION_TTL)
        .saturating_sub(SESSION_TTL_MARGIN);
    let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(CachedSession {
        session: session.clone(),
        expires_at: Instant::now() + ttl,
    });
    Ok(session)
}

fn drop_session() {
    let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

enum Attempt {
    /// Likely a stale token or a transient failure: refetch the page once.
    Retry(AppError),
    /// The request itself is bad (e.g. too long); a new token will not help.
    Fatal(AppError),
}

impl Attempt {
    fn into_error(self) -> AppError {
        match self {
            Attempt::Retry(e) | Attempt::Fatal(e) => e,
        }
    }
}

async fn post_once(
    client: &reqwest::Client,
    session: &BingSession,
    text: &str,
    from: &str,
    to: &str,
) -> Result<String, Attempt> {
    let resp = client
        .post(format!("{}/ttranslatev3", session.origin))
        .query(&[
            ("isVertical", "1"),
            ("IG", session.ig.as_str()),
            ("IID", session.iid.as_str()),
        ])
        .header("Referer", format!("{}/translator", session.origin))
        .form(&[
            ("fromLang", from),
            ("to", to),
            ("text", text),
            ("token", session.token.as_str()),
            ("key", session.key.as_str()),
        ])
        .send()
        .await
        // No URL in the error: its query carries the session's IG / IID.
        .map_err(|e| Attempt::Retry(super::super::sources::send_error("Bing translate", e)))?;
    let (status, body) = super::super::read_body(resp)
        .await
        .map_err(Attempt::Retry)?;
    if status == reqwest::StatusCode::BAD_REQUEST {
        return Err(Attempt::Fatal(super::super::http_err(
            status,
            &body,
            "Bing Translate",
        )));
    }
    if !status.is_success() {
        drop_session();
        return Err(Attempt::Retry(super::super::http_err(
            status,
            &body,
            "Bing Translate",
        )));
    }
    match parse_translation(&body) {
        Ok(text) => Ok(text),
        Err(BingReply::Rejected(400)) => Err(Attempt::Fatal(AppError::message(
            "Bing Translate rejected the request (status 400; text may be too long)",
        ))),
        Err(BingReply::Rejected(code)) => {
            drop_session();
            Err(Attempt::Retry(AppError::message(format!(
                "Bing Translate rejected the request (status {code}; token may have expired)"
            ))))
        }
        Err(BingReply::Unexpected(error)) => Err(Attempt::Retry(error)),
    }
}

#[derive(Debug)]
enum BingReply {
    /// `{"statusCode":N,...}` instead of a translation (205 = stale token).
    Rejected(i64),
    Unexpected(AppError),
}

fn parse_translation(body: &str) -> Result<String, BingReply> {
    // An empty 2xx body is Bing declining the post (seen on the tablet as a
    // JSON "EOF while parsing"); name it instead of the parser position.
    if body.trim().is_empty() {
        return Err(BingReply::Unexpected(AppError::message(
            "Bing Translate returned an empty response",
        )));
    }
    let v: Value = serde_json::from_str(body).map_err(|e| {
        BingReply::Unexpected(AppError::message(format!("Bing translate parse: {e}")))
    })?;
    if let Some(code) = v.get("statusCode").and_then(Value::as_i64) {
        return Err(BingReply::Rejected(code));
    }
    v.get(0)
        .and_then(|x| x.get("translations"))
        .and_then(|x| x.get(0))
        .and_then(|x| x.get("text"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            BingReply::Unexpected(AppError::message("Unexpected Bing translation response"))
        })
}

/// Extracts the request parameters from the translator page. Each missing
/// piece is reported by name, so a page change is easy to diagnose.
fn parse_session(html: &str) -> Result<BingSession, AppError> {
    let missing = |what: &str| {
        AppError::message(format!(
            "Bing translator page changed: {what} not found (unofficial endpoint)"
        ))
    };
    let ig = quoted_after(html, "IG:\"").ok_or_else(|| missing("IG"))?;
    let iid = iid_from(html).ok_or_else(|| missing("data-iid"))?;
    let params = bracket_after(html, "params_AbusePreventionHelper")
        .ok_or_else(|| missing("params_AbusePreventionHelper"))?;
    let values: Value =
        serde_json::from_str(params).map_err(|_| missing("params_AbusePreventionHelper values"))?;
    let key = match values.get(0) {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => return Err(missing("key")),
    };
    let token = values
        .get(1)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| missing("token"))?
        .to_string();
    let ttl = values
        .get(2)
        .and_then(Value::as_u64)
        .map(Duration::from_millis)
        .unwrap_or(MAX_SESSION_TTL);
    Ok(BingSession {
        origin: DEFAULT_ORIGIN.to_string(),
        ig: ig.to_string(),
        iid: iid.to_string(),
        key,
        token,
        ttl,
    })
}

/// Scheme + host of the page that issued the session, when it is a Bing host.
///
/// `www.bing.com` redirects by region (mainland China lands on `cn.bing.com`,
/// and back the other way), and the IG / token only work on the host that
/// issued them. Anything else (a captive portal, a login wall) is refused
/// instead of receiving the form post.
fn session_origin(url: &reqwest::Url) -> Option<String> {
    let host = url.host_str()?;
    (url.scheme() == "https" && BING_HOSTS.contains(&host)).then(|| format!("https://{host}"))
}

/// The non-empty text between `prefix` and the next `"`.
fn quoted_after<'a>(haystack: &'a str, prefix: &str) -> Option<&'a str> {
    let start = haystack.find(prefix)? + prefix.len();
    let rest = &haystack[start..];
    let value = &rest[..rest.find('"')?];
    (!value.is_empty()).then_some(value)
}

/// The translator box's `data-iid` (`#rich_tta`), else the first
/// `translator.*` one on the page.
fn iid_from(html: &str) -> Option<&str> {
    if let Some(at) = html.find("id=\"rich_tta\"") {
        let tag_end = html[at..].find('>').map_or(html.len(), |i| at + i);
        if let Some(iid) = quoted_after(&html[at..tag_end], "data-iid=\"") {
            return Some(iid);
        }
    }
    let start = html.find("data-iid=\"translator.")? + "data-iid=\"".len();
    let rest = &html[start..];
    Some(&rest[..rest.find('"')?])
}

/// The `[...]` literal assigned after `name` (no nested brackets expected).
fn bracket_after<'a>(haystack: &'a str, name: &str) -> Option<&'a str> {
    let after = &haystack[haystack.find(name)? + name.len()..];
    let open = after.find('[')?;
    // Only whitespace and `=` may sit between the name and the literal.
    if !after[..open].chars().all(|c| c == '=' || c.is_whitespace()) {
        return None;
    }
    let close = after[open..].find(']')? + open;
    Some(&after[open..=close])
}

/// Bing codes for the app's language tags.
fn bing_lang(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh-hans" | "zh-sg" => "zh-Hans".to_string(),
        "zh-tw" | "zh-hk" | "zh-hant" => "zh-Hant".to_string(),
        _ => super::super::lang_base(code).to_ascii_lowercase(),
    }
}

fn is_cjk_lang(bing_code: &str) -> bool {
    matches!(super::super::lang_base(bing_code), "zh" | "ja" | "ko")
}

/// Splits `text` into pieces of at most `limit` chars, preferring a sentence
/// end, then whitespace, then a hard cut. Pieces are trimmed; empty ones are
/// skipped.
fn split_chunks(text: &str, limit: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some((hard_cut, _)) = rest.char_indices().nth(limit) else {
            chunks.push(rest);
            break;
        };
        let window = &rest[..hard_cut];
        let cut = window
            .char_indices()
            .rfind(|(_, c)| matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '\n'))
            .map(|(i, c)| i + c.len_utf8())
            .or_else(|| {
                window
                    .char_indices()
                    .rfind(|(_, c)| c.is_whitespace())
                    .map(|(i, _)| i)
            })
            .filter(|&i| i > 0)
            .unwrap_or(hard_cut);
        let piece = rest[..cut].trim();
        if !piece.is_empty() {
            chunks.push(piece);
        }
        rest = rest[cut..].trim_start();
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed copy of the 2026-11-28 page: the pieces the parser reads, plus
    /// look-alike noise around them.
    const PAGE_FIXTURE: &str = r#"<!DOCTYPE html><html><head>
<script>_G={Region:"US",Lang:"en-US",ST:(typeof si_ST!=='undefined'?si_ST:new Date),Mkt:"en-US",IG:"A135621D41254D2AB7EAADB36ABE5638",EventID:"abc"};</script>
</head><body>
<div id="tta_phrasebook" class="tta_phraseb" data-iid="translator.5024"></div>
<div id="rich_tta" data-iid="translator.5023" data-dir="ltr">
<script>var params_RichTranslateHelper = [true,null,false,"Bing",false];
var params_AbusePreventionHelper = [1795805437149,"yzlTJ9tR5_92z8kHh90vtIbbwb3Bhrr_",3600000];</script>
</div>
<div id="tta_outGDCont" data-iid="translator.5026"></div>
</body></html>"#;

    #[test]
    fn parses_session_from_page_fixture() {
        let s = parse_session(PAGE_FIXTURE).unwrap();
        assert_eq!(s.ig, "A135621D41254D2AB7EAADB36ABE5638");
        assert_eq!(s.iid, "translator.5023");
        assert_eq!(s.key, "1795805437149");
        assert_eq!(s.token, "yzlTJ9tR5_92z8kHh90vtIbbwb3Bhrr_");
        assert_eq!(s.ttl, Duration::from_millis(3_600_000));
    }

    #[test]
    fn falls_back_to_first_translator_iid() {
        let html = PAGE_FIXTURE.replace(
            "id=\"rich_tta\" data-iid=\"translator.5023\"",
            "id=\"rich_tta\"",
        );
        assert_eq!(parse_session(&html).unwrap().iid, "translator.5024");
    }

    #[test]
    fn names_the_missing_piece_when_the_page_changes() {
        for (needle, what) in [
            ("IG:\"", "IG"),
            ("data-iid=", "data-iid"),
            (
                "params_AbusePreventionHelper",
                "params_AbusePreventionHelper",
            ),
        ] {
            let html = PAGE_FIXTURE.replace(needle, "x");
            let err = parse_session(&html).unwrap_err().to_string();
            assert!(err.contains(what), "{needle}: {err}");
        }
        let no_token = PAGE_FIXTURE.replace("\"yzlTJ9tR5_92z8kHh90vtIbbwb3Bhrr_\"", "\"\"");
        assert!(parse_session(&no_token)
            .unwrap_err()
            .to_string()
            .contains("token"));
        assert!(parse_session("").is_err());
    }

    #[test]
    fn parses_translation_and_rejections() {
        let ok = r#"[{"translations":[{"text":"你好","to":"zh-Hans"}],"detectedLanguage":{"language":"en"}}]"#;
        assert_eq!(parse_translation(ok).unwrap(), "你好");
        assert!(matches!(
            parse_translation(r#"{"statusCode":205,"errorMessage":""}"#),
            Err(BingReply::Rejected(205))
        ));
        assert!(matches!(
            parse_translation(r#"{"statusCode":400,"errorMessage":""}"#),
            Err(BingReply::Rejected(400))
        ));
        assert!(matches!(
            parse_translation("<html>"),
            Err(BingReply::Unexpected(_))
        ));
        assert!(matches!(
            parse_translation(r#"[{"translations":[]}]"#),
            Err(BingReply::Unexpected(_))
        ));
    }

    #[test]
    fn maps_language_codes() {
        assert_eq!(bing_lang("zh-CN"), "zh-Hans");
        assert_eq!(bing_lang("zh-TW"), "zh-Hant");
        assert_eq!(bing_lang("en"), "en");
        assert_eq!(bing_lang("ja-JP"), "ja");
        assert!(is_cjk_lang("zh-Hans"));
        assert!(!is_cjk_lang("en"));
    }

    #[test]
    fn splits_long_text_at_sentence_ends() {
        let sentence = "The quick brown fox jumps over the lazy dog. ";
        let text = sentence.repeat(60);
        let chunks = split_chunks(&text, MAX_CHUNK_CHARS);
        assert!(chunks.len() >= 3);
        for c in &chunks {
            assert!(c.chars().count() <= MAX_CHUNK_CHARS);
            assert!(c.ends_with('.'), "{c}");
        }
        assert_eq!(chunks.join(" "), text.trim());
        assert_eq!(split_chunks("  short  ", MAX_CHUNK_CHARS), vec!["short"]);
        // No break point at all: hard cut on a char boundary.
        let cjk = "字".repeat(25);
        let parts = split_chunks(&cjk, 10);
        assert_eq!(
            parts.iter().map(|p| p.chars().count()).collect::<Vec<_>>(),
            vec![10, 10, 5]
        );
    }
}

// LOCAL VERIFICATION ONLY — remove this module before committing.
#[cfg(test)]
mod origin_local_tests {
    use super::*;

    fn url(s: &str) -> reqwest::Url {
        reqwest::Url::parse(s).unwrap()
    }

    #[test]
    fn posts_back_to_the_host_that_served_the_page() {
        assert_eq!(
            session_origin(&url("https://cn.bing.com/translator?mkt=zh-CN")).as_deref(),
            Some("https://cn.bing.com")
        );
        assert_eq!(
            session_origin(&url("https://www.bing.com/translator")).as_deref(),
            Some("https://www.bing.com")
        );
    }

    #[test]
    fn refuses_a_redirect_away_from_bing() {
        assert_eq!(
            session_origin(&url("https://portal.example.com/login")),
            None
        );
        assert_eq!(session_origin(&url("http://cn.bing.com/translator")), None);
        assert_eq!(
            session_origin(&url("https://bing.com.evil.example/translator")),
            None
        );
    }

    #[test]
    fn names_an_empty_reply() {
        match parse_translation("  ") {
            Err(BingReply::Unexpected(e)) => assert!(e.to_string().contains("empty response")),
            other => panic!("{other:?}"),
        }
    }
}
