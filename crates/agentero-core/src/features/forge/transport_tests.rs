use super::*;
use futures_util::stream;
use serde_json::Value;
use std::cell::Cell;

#[tokio::test]
async fn ambiguous_creates_are_dispatched_once_without_echoing_server_content() {
    for (status, body, expected) in [
        (500, "test-private-server-body", "forge_write_unknown"),
        (201, "not-json-private", "forge_write_unknown"),
        (401, "test-private-server-body", "forge_auth"),
        (422, "test-private-server-body", "forge_invalid_request"),
    ] {
        let calls = Cell::new(0);
        let result = execute::<Value, _, _, _, _>(
            || async {
                calls.set(calls.get() + 1);
                Ok((
                    ResponseHead {
                        status: StatusCode::from_u16(status).unwrap(),
                        headers: HeaderMap::new(),
                        content_length: None,
                    },
                    stream::iter([Ok::<_, AppError>(body.as_bytes())]),
                ))
            },
            Operation::Create,
            1024,
        )
        .await;
        let error = result.err().unwrap();
        assert_eq!(error.code(), expected);
        assert!(!error.to_string().contains("private"));
        assert_eq!(calls.get(), 1);
    }
}

#[tokio::test]
async fn redirects_and_bounded_stream_failures_do_not_turn_into_success() {
    let calls = Cell::new(0);
    let redirected = execute::<Value, _, _, _, _>(
        || async {
            calls.set(calls.get() + 1);
            let mut headers = HeaderMap::new();
            headers.insert(
                reqwest::header::LOCATION,
                reqwest::header::HeaderValue::from_static("https://untrusted.example/receive"),
            );
            Ok((
                ResponseHead {
                    status: StatusCode::FOUND,
                    headers,
                    content_length: Some(0),
                },
                stream::iter([Ok::<_, AppError>(Vec::<u8>::new())]),
            ))
        },
        Operation::Create,
        1024,
    )
    .await;
    assert_eq!(redirected.err().unwrap().code(), "forge_write_unknown");
    assert_eq!(calls.get(), 1);
    for operation in [Operation::Read, Operation::Create] {
        let expected = match operation {
            Operation::Read => "forge_response",
            Operation::Create => "forge_write_unknown",
        };
        for content_length in [None, Some(33)] {
            let too_large = execute::<Value, _, _, _, _>(
                || async {
                    Ok((
                        ResponseHead {
                            status: match operation {
                                Operation::Read => StatusCode::OK,
                                Operation::Create => StatusCode::CREATED,
                            },
                            headers: HeaderMap::new(),
                            content_length,
                        },
                        stream::iter([Ok::<_, AppError>(vec![b'x'; 16]), Ok(vec![b'x'; 17])]),
                    ))
                },
                operation,
                32,
            )
            .await;
            assert_eq!(too_large.err().unwrap().code(), expected);
        }
    }
    let broken = execute::<Value, _, _, _, _>(
        || async {
            Ok((
                ResponseHead {
                    status: StatusCode::CREATED,
                    headers: HeaderMap::new(),
                    content_length: None,
                },
                stream::iter([Ok(b"{\"number\":".to_vec()), Err(write_unknown())]),
            ))
        },
        Operation::Create,
        1024,
    )
    .await;
    assert_eq!(broken.err().unwrap().code(), "forge_write_unknown");
    let success = execute::<Value, _, _, _, _>(
        || async {
            Ok((
                ResponseHead {
                    status: StatusCode::CREATED,
                    headers: HeaderMap::new(),
                    content_length: None,
                },
                stream::iter([Ok::<_, AppError>(b"{\"number\":7}".as_slice())]),
            ))
        },
        Operation::Create,
        1024,
    )
    .await
    .unwrap();
    assert_eq!(success.body["number"], 7);
}
