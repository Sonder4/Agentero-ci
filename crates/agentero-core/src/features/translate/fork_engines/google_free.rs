//! Google Translate free web endpoint (`translate_a/single`, `client=gtx`),
//! restored from
//! `4bd955a76^:crates/agentero-core/src/features/translate/sources/google.rs`.
//!
//! Unofficial and keyless. Usually unreachable from mainland China without a
//! proxy; the settings copy says so.

use crate::error::AppError;
use crate::http;
use serde_json::Value;
use std::time::Duration;

/// `google`: the consumer web host.
pub(super) const HOST_WEB: &str = "https://translate.google.com";
/// `googleapi`: the API host, same gtx contract.
pub(super) const HOST_API: &str = "https://translate.googleapis.com";

/// `client` values tried in order. `gtx` is the classic id; Google answers it
/// with HTTP 429 from some exit IPs (seen 2026-11-28 for reqwest while curl on
/// the same IP got 200), and `dict-chrome-ex` (the Chrome extension's id) then
/// still works on the same endpoint with the same response shape. A 429 moves
/// on to the next id once; any other failure is returned as is.
const CLIENT_IDS: &[&str] = &["gtx", "dict-chrome-ex"];

pub(super) async fn translate_google(
    host: &str,
    text: &str,
    source: &str,
    target: &str,
    timeout: Duration,
) -> Result<String, AppError> {
    let client = super::super::sources::mt_client(timeout, http::BROWSER_USER_AGENT)?;
    let sl = if source == "auto" { "auto" } else { source };
    let url = format!("{}/translate_a/single", host.trim_end_matches('/'));
    let mut last_error = None;
    for client_id in CLIENT_IDS {
        let resp = client
            .get(&url)
            .query(&[
                ("client", *client_id),
                ("sl", sl),
                ("tl", target),
                ("dt", "t"),
                ("q", text),
            ])
            .send()
            .await
            // No URL: its `q=` query carries the text being translated.
            .map_err(|e| super::super::sources::send_error("Google translate", e))?;
        let (status, body) = super::super::read_body(resp).await?;
        if status.is_success() {
            return parse_google_gtx_body(&body);
        }
        let error = super::super::http_err(status, &body, "Google Translate");
        if status != reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(error);
        }
        log::debug!(target: "agentero::translate", "google client={client_id} throttled (429)");
        last_error = Some(error);
    }
    Err(last_error.unwrap_or_else(|| AppError::message("Google Translate: no client id")))
}

/// Joins the translated piece of every segment in `body[0]`. Both client ids
/// return this shape; `dict-chrome-ex` adds extra trailing fields per segment.
fn parse_google_gtx_body(body: &str) -> Result<String, AppError> {
    let v: Value = serde_json::from_str(body)
        .map_err(|e| AppError::message(format!("Google translate parse: {e}")))?;
    let Some(segments) = v.get(0).and_then(Value::as_array) else {
        return Err(AppError::message("Unexpected Google translation response"));
    };
    let out: String = segments
        .iter()
        .filter_map(|seg| seg.get(0).and_then(Value::as_str))
        .collect();
    if out.is_empty() {
        return Err(AppError::message("Empty Google translation result"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_google_segments() {
        let body = r#"[[["你好","Hello",null,null,10]],null,"en"]"#;
        assert_eq!(parse_google_gtx_body(body).unwrap(), "你好");
    }

    #[test]
    fn parse_google_joins_segments() {
        let body = r#"[[["第一句。","First.",null,null,10],["第二句。","Second.",null,null,10]],null,"en"]"#;
        assert_eq!(parse_google_gtx_body(body).unwrap(), "第一句。第二句。");
    }

    #[test]
    fn parse_google_dict_chrome_ex_segments() {
        let body = r#"[[["第一句话在这里。","First sentence here. ",null,null,3,null,null,[[]],[[["6ffa","en_zh_2023q1.md"]]]],["接下来是第二句话！","Second sentence follows!",null,null,3,null,null,[[]],[[["6ffa","en_zh_2023q1.md"]]]]],null,"en"]"#;
        assert_eq!(
            parse_google_gtx_body(body).unwrap(),
            "第一句话在这里。接下来是第二句话！"
        );
    }

    #[test]
    fn tries_gtx_first() {
        assert_eq!(CLIENT_IDS, &["gtx", "dict-chrome-ex"]);
    }

    #[test]
    fn parse_google_rejects_bad_bodies() {
        assert!(parse_google_gtx_body("<html>").is_err());
        assert!(parse_google_gtx_body("{}").is_err());
        assert!(parse_google_gtx_body("[[]]").is_err());
    }
}
