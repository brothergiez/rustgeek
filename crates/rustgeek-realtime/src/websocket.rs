use std::fmt;
use std::future::Future;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::lifecycle::ConnectionHandle;
use rustgeek_core::{
    Body, BoxError, Bytes, GeekError, GeekResult, HeaderMap, HeaderValue, IntoResponse, Method,
    Response, StatusCode, Version, header,
};
use serde::Serialize;
use tokio::time::{Interval, MissedTickBehavior};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Error as Protocol;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};

/// The largest message accepted from a client unless another limit is set.
const MAX_MESSAGE_SIZE: usize = 1024 * 1024;
/// How often a quiet connection is pinged.
const PING_INTERVAL: Duration = Duration::from_secs(30);
/// How long a client may take to accept a message.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long to wait for the client to answer a close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// A message of a [`WebSocket`]. Pings and pongs are handled for you.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// A text message.
    Text(String),
    /// A binary message.
    Binary(Bytes),
}

impl From<String> for Message {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<Vec<u8>> for Message {
    fn from(data: Vec<u8>) -> Self {
        Self::Binary(data.into())
    }
}

impl From<Bytes> for Message {
    fn from(data: Bytes) -> Self {
        Self::Binary(data)
    }
}

/// Why a WebSocket operation failed.
#[derive(Debug)]
pub struct WebSocketError(BoxError);

impl fmt::Display for WebSocketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "websocket error: {}", self.0)
    }
}

impl std::error::Error for WebSocketError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.0)
    }
}

/// Which pages may connect.
#[derive(Debug, Clone)]
enum Origins {
    /// Only pages of the host that was asked, plus these.
    SameAnd(Vec<String>),
    Any,
}

/// Extracts a WebSocket handshake. Finish it with
/// [`on_upgrade`](Self::on_upgrade).
///
/// Browsers let any page open a WebSocket, sending the user's cookies with it,
/// so by default only pages from the same host are accepted. Clients that are
/// not browsers send no `Origin` and are not affected. Allow other front ends
/// with [`allow_origins`](Self::allow_origins), also needed behind a proxy that
/// rewrites `Host`.
///
/// Fails with `426 Upgrade Required` for other requests.
#[derive(Debug)]
pub struct WebSocketUpgrade {
    upgrade: OnUpgrade,
    accept: String,
    origin: Option<HeaderValue>,
    host: Option<HeaderValue>,
    protocols: Vec<String>,
    protocol: Option<String>,
    connection: Option<ConnectionHandle>,
    origins: Origins,
    max_message_size: usize,
    ping_interval: Duration,
}

/// Whether the comma separated header `name` lists `token`.
fn lists(headers: &HeaderMap, name: header::HeaderName, token: &str) -> bool {
    headers.get_all(name).iter().any(|value| {
        value.to_str().is_ok_and(|value| {
            value
                .split(',')
                .any(|item| item.trim().eq_ignore_ascii_case(token))
        })
    })
}

fn upgrade_required() -> GeekError {
    GeekError::new(
        StatusCode::UPGRADE_REQUIRED,
        "UPGRADE_REQUIRED",
        "This endpoint expects a WebSocket handshake (HTTP/1.1, version 13)",
    )
}

impl FromContext for WebSocketUpgrade {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        let headers = ctx.headers();
        if ctx.method() != Method::GET
            || ctx.version() != Version::HTTP_11
            || !lists(headers, header::CONNECTION, "upgrade")
            || !lists(headers, header::UPGRADE, "websocket")
            || headers
                .get(header::SEC_WEBSOCKET_VERSION)
                .is_none_or(|version| version != "13")
        {
            return Err(upgrade_required());
        }
        let key = headers
            .get(header::SEC_WEBSOCKET_KEY)
            .ok_or_else(|| GeekError::bad_request("Missing Sec-WebSocket-Key header"))?;
        let accept = derive_accept_key(key.as_bytes());
        let origin = headers.get(header::ORIGIN).cloned();
        let host = headers.get(header::HOST).cloned();
        let protocols = headers
            .get_all(header::SEC_WEBSOCKET_PROTOCOL)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect();
        let connection = ctx.extensions().get::<ConnectionHandle>().cloned();
        // Present when the server can hand over the connection.
        let upgrade = ctx
            .extensions_mut()
            .remove::<OnUpgrade>()
            .ok_or_else(upgrade_required)?;

        Ok(Self {
            upgrade,
            accept,
            origin,
            host,
            protocols,
            protocol: None,
            connection,
            origins: Origins::SameAnd(Vec::new()),
            max_message_size: MAX_MESSAGE_SIZE,
            ping_interval: PING_INTERVAL,
        })
    }
}

impl WebSocketUpgrade {
    /// Also accepts pages of these origins, such as `https://app.example.com`.
    #[must_use]
    pub fn allow_origins<I, S>(mut self, origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Origins::SameAnd(allowed) = &mut self.origins {
            allowed.extend(origins.into_iter().map(Into::into));
        }
        self
    }

    /// Accepts pages of every origin. Only safe when connections are not
    /// authenticated by cookies.
    #[must_use]
    pub fn allow_any_origin(mut self) -> Self {
        self.origins = Origins::Any;
        self
    }

    /// Subprotocols the client offered, in the order it sent them.
    pub fn protocols(&self) -> &[String] {
        &self.protocols
    }

    /// Selects the subprotocol echoed on the handshake.
    ///
    /// Call this when the client offered protocols. The value must be one the
    /// client listed; browsers fail the connection otherwise.
    #[must_use]
    pub fn protocol(mut self, protocol: impl Into<String>) -> Self {
        self.protocol = Some(protocol.into());
        self
    }

    /// The largest message accepted from the client. Defaults to 1 MiB.
    #[must_use]
    pub fn max_message_size(mut self, bytes: usize) -> Self {
        self.max_message_size = bytes;
        self
    }

    /// How often the client is pinged while [`recv`](WebSocket::recv) waits. A
    /// client that does not answer before the next ping is disconnected.
    /// Defaults to 30 seconds.
    ///
    /// # Panics
    ///
    /// Panics when the interval is zero.
    #[must_use]
    pub fn ping_interval(mut self, interval: Duration) -> Self {
        assert!(!interval.is_zero(), "the ping interval is zero");
        self.ping_interval = interval;
        self
    }

    fn allows_origin(&self) -> bool {
        let Origins::SameAnd(allowed) = &self.origins else {
            return true;
        };
        let Some(origin) = &self.origin else {
            return true;
        };
        let Ok(origin) = origin.to_str() else {
            return false;
        };
        if allowed.iter().any(|item| item.eq_ignore_ascii_case(origin)) {
            return true;
        }
        let authority = origin.split_once("://").map(|(_, authority)| authority);
        let host = self.host.as_ref().and_then(|host| host.to_str().ok());
        matches!((authority, host), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
    }

    /// Accepts the handshake and runs `callback` with the connection, in a task
    /// of its own. Return the response from the handler.
    ///
    /// The response is `403 Forbidden` when the origin is not allowed.
    pub fn on_upgrade<F, Fut>(self, callback: F) -> Response
    where
        F: FnOnce(WebSocket) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        if !self.allows_origin() {
            return GeekError::forbidden("WebSocket connections from this origin are not allowed")
                .into_response();
        }

        let Self {
            upgrade,
            accept,
            protocol,
            connection,
            max_message_size,
            ping_interval,
            ..
        } = self;
        tokio::spawn(async move {
            let upgraded = match upgrade.await {
                Ok(upgraded) => upgraded,
                Err(error) => {
                    tracing::debug!(%error, "websocket upgrade failed");
                    return;
                }
            };
            let config = WebSocketConfig::default()
                .max_message_size(Some(max_message_size))
                .max_frame_size(Some(max_message_size));
            let inner = WebSocketStream::from_raw_socket(
                TokioIo::new(upgraded),
                Role::Server,
                Some(config),
            )
            .await;
            let mut ping = tokio::time::interval(ping_interval);
            ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
            // The first tick is immediate.
            ping.tick().await;
            callback(WebSocket {
                inner,
                connection,
                ping,
                awaiting_pong: false,
                closed: false,
            })
            .await;
        });

        let mut response = Body::empty().into_response();
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        let headers = response.headers_mut();
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        if let Ok(accept) = HeaderValue::from_str(&accept) {
            headers.insert(header::SEC_WEBSOCKET_ACCEPT, accept);
        }
        if let Some(protocol) = protocol
            && let Ok(protocol) = HeaderValue::from_str(&protocol)
        {
            headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocol);
        }
        response
    }
}

/// An open connection with a client.
///
/// Call [`close`](Self::close) when you are done; dropping the value cuts the
/// connection without telling the client why.
///
/// To also send what other tasks produce, select on [`recv`](Self::recv), which
/// is safe to cancel, and on your own source. Waiting in `recv` is also what
/// notices a server shutting down or a silent client.
pub struct WebSocket {
    inner: WebSocketStream<TokioIo<Upgraded>>,
    connection: Option<ConnectionHandle>,
    ping: Interval,
    awaiting_pong: bool,
    closed: bool,
}

async fn shutting_down(connection: &Option<ConnectionHandle>) {
    match connection {
        Some(connection) => connection.shutting_down().await,
        None => std::future::pending().await,
    }
}

impl WebSocket {
    /// The next message, or `None` once the connection is over.
    pub async fn recv(&mut self) -> Option<Result<Message, WebSocketError>> {
        loop {
            if self.closed {
                return None;
            }
            tokio::select! {
                biased;
                () = shutting_down(&self.connection) => {
                    let _ = self.close_with(CloseCode::Away, "server is shutting down").await;
                    return None;
                }
                frame = self.inner.next() => {
                    self.awaiting_pong = false;
                    match frame {
                        Some(Ok(Frame::Text(text))) => {
                            return Some(Ok(Message::Text(text.as_str().to_owned())));
                        }
                        Some(Ok(Frame::Binary(data))) => return Some(Ok(Message::Binary(data))),
                        // Pings are answered and closes acknowledged by reading on.
                        Some(Ok(_)) => {}
                        None | Some(Err(Protocol::ConnectionClosed | Protocol::AlreadyClosed)) => {
                            self.closed = true;
                        }
                        Some(Err(error)) => {
                            self.closed = true;
                            return Some(Err(WebSocketError(error.into())));
                        }
                    }
                }
                _ = self.ping.tick() => {
                    if self.awaiting_pong || self.write(Frame::Ping(Bytes::new())).await.is_err() {
                        self.closed = true;
                    }
                    self.awaiting_pong = true;
                }
            }
        }
    }

    /// Sends a message.
    pub async fn send(&mut self, message: impl Into<Message>) -> Result<(), WebSocketError> {
        let frame = match message.into() {
            Message::Text(text) => Frame::text(text),
            Message::Binary(data) => Frame::Binary(data),
        };
        self.write(frame).await
    }

    /// Sends `value` as a JSON text message.
    pub async fn send_json<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> Result<(), WebSocketError> {
        let text = serde_json::to_string(value).map_err(|error| WebSocketError(error.into()))?;
        self.send(text).await
    }

    /// Closes the connection normally.
    pub async fn close(&mut self) -> Result<(), WebSocketError> {
        self.close_with(CloseCode::Normal, "").await
    }

    /// Closes the connection with `code` and `reason`.
    pub async fn close_with_code(&mut self, code: u16, reason: &str) -> Result<(), WebSocketError> {
        self.close_with(CloseCode::from(code), reason).await
    }

    async fn write(&mut self, frame: Frame) -> Result<(), WebSocketError> {
        match tokio::time::timeout(SEND_TIMEOUT, self.inner.send(frame)).await {
            Ok(result) => result.map_err(|error| WebSocketError(error.into())),
            Err(_) => {
                self.closed = true;
                Err(WebSocketError("the client is not reading".into()))
            }
        }
    }

    async fn close_with(&mut self, code: CloseCode, reason: &str) -> Result<(), WebSocketError> {
        if self.closed {
            return Ok(());
        }
        let frame = CloseFrame {
            code,
            reason: reason.into(),
        };
        self.write(Frame::Close(Some(frame))).await?;
        self.closed = true;
        // Read until the client answers, so that it receives the close.
        let answer = async { while let Some(Ok(_)) = self.inner.next().await {} };
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, answer).await;
        Ok(())
    }
}

impl fmt::Debug for WebSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocket")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}
