//! Free MT engines this fork keeps after upstream removed them: Google gtx
//! (`google` / `googleapi`, dropped in `4bd955a76`) and Bing web (`bing`,
//! dropped in `232872fe5`, rewritten here for the bing.com web endpoint).
//!
//! Everything fork-specific lives in this module and `fork_engines/`, so an
//! upstream sync only meets the few wiring lines in `mod.rs`: the ids appended
//! to [`super::FREE_PROVIDERS`] and the [`dispatch`] call at the top of
//! `translate_with_provider`. The tests below fail if a merge drops either.

use crate::error::AppError;
use std::time::Duration;

mod bing;
mod google_free;

/// Fork-only free MT ids, in settings order. Each one must also be listed in
/// [`super::FREE_PROVIDERS`] (the CLI's `--provider` allow-list) and in the
/// frontend's `FORK_FREE_MT_PROVIDER_IDS` (`src/lib/translate/fork-providers.ts`).
/// Only tests read it: `FREE_PROVIDERS` must stay a plain literal list.
#[cfg_attr(not(test), allow(dead_code))]
pub const FORK_FREE_PROVIDERS: &[&str] = &["googleapi", "google", "bing"];

/// Test-only id that proves `translate_with_provider` reaches [`dispatch`]
/// without a network call.
#[cfg(test)]
const WIRING_TEST_PROVIDER: &str = "fork-wiring-test";

/// Runs a fork engine, or returns `None` for every other id so the upstream
/// dispatch handles it.
pub(super) async fn dispatch(
    provider: &str,
    text: &str,
    source: &str,
    target: &str,
    timeout: Duration,
) -> Option<Result<String, AppError>> {
    let result = match provider {
        "google" => {
            google_free::translate_google(google_free::HOST_WEB, text, source, target, timeout)
                .await
        }
        "googleapi" => {
            google_free::translate_google(google_free::HOST_API, text, source, target, timeout)
                .await
        }
        "bing" => bing::translate_bing(text, source, target, timeout).await,
        #[cfg(test)]
        WIRING_TEST_PROVIDER => Ok(format!("fork:{text}")),
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::super::{
        translate_text, TranslateTextArgs, COMMERCIAL_PROVIDERS, FREE_PROVIDERS, ZH_RACE_PROVIDERS,
    };
    use super::*;

    #[test]
    fn fork_engines_are_registered_as_free_providers() {
        assert_eq!(FORK_FREE_PROVIDERS, &["googleapi", "google", "bing"]);
        for id in FORK_FREE_PROVIDERS {
            assert!(
                FREE_PROVIDERS.contains(id),
                "{id} missing from FREE_PROVIDERS"
            );
            assert!(!COMMERCIAL_PROVIDERS.contains(id));
            // Google needs a proxy from mainland China and Bing scrapes a web
            // page; neither belongs in the CN-first abstract race.
            assert!(!ZH_RACE_PROVIDERS.contains(id));
        }
    }

    #[tokio::test]
    async fn dispatch_leaves_upstream_ids_alone() {
        for id in ["tencenttransmart", "cnki", "deepl", "agentero", ""] {
            let out = dispatch(id, "hi", "auto", "zh-CN", Duration::from_secs(1)).await;
            assert!(out.is_none(), "{id} should fall through to upstream");
        }
    }

    #[tokio::test]
    async fn translate_text_reaches_the_fork_dispatch() {
        let args = TranslateTextArgs {
            glossary: None,
            dictionary: false,
            dictionary_surrounding: None,
            dictionary_reference: None,
            text: "hello".into(),
            source_lang: "auto".into(),
            target_lang: "zh-CN".into(),
            provider: WIRING_TEST_PROVIDER.into(),
            api_key: None,
            base_url: None,
            region: None,
            model: None,
            extra_request_body: None,
            custom_prompt: None,
            custom_system: None,
            custom_user: None,
            timeout_ms: Some(1_000),
        };
        let out = translate_text(args).await.unwrap();
        assert_eq!(out.text, "fork:hello");
    }

    /// Live check against the real endpoints; run with `-- --ignored`.
    /// Tries every engine before failing so one outage does not hide the rest.
    #[tokio::test]
    #[ignore = "network"]
    async fn live_fork_engines_translate_hello() {
        let mut failed = Vec::new();
        for id in FORK_FREE_PROVIDERS {
            let out = dispatch(id, "hello", "auto", "zh-CN", Duration::from_secs(20))
                .await
                .expect("fork id");
            println!("live {id}: {out:?}");
            if !matches!(&out, Ok(t) if !t.trim().is_empty()) {
                failed.push(*id);
            }
        }
        assert!(failed.is_empty(), "failed: {failed:?}");
    }
}
