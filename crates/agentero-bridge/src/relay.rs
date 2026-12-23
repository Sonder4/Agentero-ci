use agentero_core::error::AppError;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{header::AUTHORIZATION, HeaderValue, StatusCode};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Error as WebSocketError;
use tokio_tungstenite::{connect_async, MaybeTlsStream};
use url::Url;

/// Re-exported so callers can drive the Bridge loops over any byte stream
/// (tests use an in-memory duplex) without depending on tungstenite directly.
pub use tokio_tungstenite::tungstenite::protocol::Role;
pub use tokio_tungstenite::tungstenite::Message;
pub use tokio_tungstenite::WebSocketStream;

pub type RelaySocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayFrame {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// Error code when the Relay refuses the access key.
pub const RELAY_UNAUTHORIZED: &str = "bridge_relay_unauthorized";

/// Connect to a Paseo-compatible Relay. The caller builds role-specific URLs
/// with [`crate::RelayEndpoint::connection_url`]. Only a Host has an
/// `access_key`; the Relay lets a client in through a Host it already accepted.
pub async fn connect_relay(url: Url, access_key: Option<&str>) -> Result<RelaySocket, AppError> {
    let mut request = url.as_str().into_client_request().map_err(connect_error)?;
    if let Some(key) = access_key {
        let mut value = HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| {
            AppError::domain(
                RELAY_UNAUTHORIZED,
                "The relay access key has characters that cannot be sent",
            )
        })?;
        value.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, value);
    }
    let (socket, response) = connect_async(request).await.map_err(connect_error)?;
    if response.status().as_u16() != 101 {
        return Err(AppError::message(format!(
            "Relay rejected WebSocket upgrade with HTTP {}",
            response.status()
        )));
    }
    Ok(socket)
}

fn connect_error(error: WebSocketError) -> AppError {
    match error {
        WebSocketError::Http(response) if response.status() == StatusCode::UNAUTHORIZED => {
            AppError::domain(
                RELAY_UNAUTHORIZED,
                "The relay did not accept the access key",
            )
        }
        error => AppError::message(format!("Relay connection failed: {error}")),
    }
}

pub async fn send_text<S>(
    socket: &mut WebSocketStream<S>,
    value: impl Into<String>,
) -> Result<(), AppError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    socket
        .send(Message::Text(value.into().into()))
        .await
        .map_err(|error| AppError::message(format!("Relay write failed: {error}")))
}

pub async fn send_binary<S>(socket: &mut WebSocketStream<S>, value: Vec<u8>) -> Result<(), AppError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    socket
        .send(Message::Binary(value.into()))
        .await
        .map_err(|error| AppError::message(format!("Relay write failed: {error}")))
}

/// Reads the next application frame. WebSocket ping/pong is answered here so
/// every Bridge loop gets transport-level keepalive behavior automatically.
pub async fn next_frame<S>(socket: &mut WebSocketStream<S>) -> Result<RelayFrame, AppError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        let Some(message) = socket.next().await else {
            return Ok(RelayFrame::Close);
        };
        let message =
            message.map_err(|error| AppError::message(format!("Relay read failed: {error}")))?;
        match message {
            Message::Text(value) => return Ok(RelayFrame::Text(value.to_string())),
            Message::Binary(value) => return Ok(RelayFrame::Binary(value.to_vec())),
            Message::Ping(payload) => {
                socket
                    .send(Message::Pong(payload))
                    .await
                    .map_err(|error| AppError::message(format!("Relay pong failed: {error}")))?;
            }
            Message::Close(Some(frame)) if frame.code != CloseCode::Normal => {
                return Err(AppError::message(format!(
                    "Relay closed ({}): {}",
                    u16::from(frame.code),
                    frame.reason
                )));
            }
            Message::Close(_) => return Ok(RelayFrame::Close),
            Message::Pong(_) | Message::Frame(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_async, tungstenite::protocol::CloseFrame};

    #[tokio::test]
    async fn relay_close_preserves_rejection_reason_and_normal_shutdown() {
        for code in [CloseCode::Policy, CloseCode::Normal] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = Url::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = accept_async(stream).await.unwrap();
                socket
                    .send(Message::Close(Some(CloseFrame {
                        code,
                        reason: "Invalid handshake key".into(),
                    })))
                    .await
                    .unwrap();
            });
            let mut socket = connect_relay(url, None).await.unwrap();
            let result = next_frame(&mut socket).await;
            if code == CloseCode::Policy {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    "Relay closed (1008): Invalid handshake key"
                );
            } else {
                assert_eq!(result.unwrap(), RelayFrame::Close);
            }
            server.await.unwrap();
        }
    }
}
