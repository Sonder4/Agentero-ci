use super::{network_error, AppError};
use futures_util::{Stream, StreamExt, TryStreamExt};
use reqwest::{header::HeaderMap, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use std::future::Future;

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Read,
    Create,
}

pub(super) struct Reply<T> {
    pub body: T,
    pub has_next: bool,
}

struct ResponseHead {
    status: StatusCode,
    headers: HeaderMap,
    content_length: Option<u64>,
}

pub(super) fn write_client() -> Result<reqwest::Client, AppError> {
    crate::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| AppError::domain("forge_network", "HTTP client could not be created"))
}

pub(super) async fn json<T: DeserializeOwned>(
    request: RequestBuilder,
    operation: Operation,
    max_bytes: usize,
) -> Result<Reply<T>, AppError> {
    execute(
        || async {
            let response = request.send().await.map_err(|error| {
                if matches!(operation, Operation::Create)
                    && !error.is_connect()
                    && !error.is_builder()
                {
                    write_unknown()
                } else {
                    network_error(&error)
                }
            })?;
            let head = ResponseHead {
                status: response.status(),
                headers: response.headers().clone(),
                content_length: response.content_length(),
            };
            let chunks = response
                .bytes_stream()
                .map_err(move |error| match operation {
                    Operation::Read => network_error(&error),
                    Operation::Create => write_unknown(),
                });
            Ok((head, chunks))
        },
        operation,
        max_bytes,
    )
    .await
}

// FnOnce makes dispatch a single attempt; the response stream is bounded below.
async fn execute<T, F, Fut, S, B>(
    send: F,
    operation: Operation,
    max_bytes: usize,
) -> Result<Reply<T>, AppError>
where
    T: DeserializeOwned,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(ResponseHead, S), AppError>>,
    S: Stream<Item = Result<B, AppError>>,
    B: AsRef<[u8]>,
{
    let (head, chunks) = send().await?;
    let expected = match operation {
        Operation::Read => StatusCode::OK,
        Operation::Create => StatusCode::CREATED,
    };
    if head.status != expected {
        if matches!(operation, Operation::Create)
            && (head.status.is_server_error()
                || head.status.is_success()
                || head.status.is_redirection())
        {
            return Err(write_unknown());
        }
        let rate_limited = head
            .headers
            .get("x-ratelimit-remaining")
            .is_some_and(|value| value == "0")
            || head.headers.contains_key("retry-after");
        return Err(match head.status.as_u16() {
            401 => AppError::domain("forge_auth", "Access token was rejected"),
            403 if rate_limited => {
                AppError::domain("forge_rate_limit", "Git hosting API rate limit reached")
            }
            403 => AppError::domain("forge_forbidden", "Git hosting service denied access"),
            404 => AppError::domain("forge_not_found", "Repository or resource was not found"),
            409 => AppError::domain(
                "forge_conflict",
                "Git hosting request conflicts with the current state",
            ),
            422 => AppError::domain("forge_invalid_request", "Git hosting request was rejected"),
            429 => AppError::domain("forge_rate_limit", "Git hosting API rate limit reached"),
            _ => invalid_response(),
        });
    }
    let invalid = || match operation {
        Operation::Read => invalid_response(),
        Operation::Create => write_unknown(),
    };
    if head
        .content_length
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(invalid());
    }
    // Consume only the relation; never follow a server-provided URL with credentials.
    let has_next = head
        .headers
        .get(reqwest::header::LINK)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|link| link.trim().ends_with("rel=\"next\""))
        });
    let mut body = Vec::new();
    futures_util::pin_mut!(chunks);
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        let bytes = chunk.as_ref();
        if bytes.len() > max_bytes - body.len() {
            return Err(invalid());
        }
        body.extend_from_slice(bytes);
    }
    let body = serde_json::from_slice(&body).map_err(|_| invalid())?;
    Ok(Reply { body, has_next })
}

pub(super) fn invalid_response() -> AppError {
    AppError::domain(
        "forge_response",
        "Git hosting service returned an invalid response",
    )
}

pub(super) fn write_unknown() -> AppError {
    AppError::domain(
        "forge_write_unknown",
        "The request may have completed. Check the repository before submitting again",
    )
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
