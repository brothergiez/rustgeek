//! Server-sent events and WebSockets for RustGeek.
//!
//! - [`Sse`]: a response streaming [`Event`]s to the browser's `EventSource`.
//! - [`WebSocketUpgrade`]: an extractor turning a request into a [`WebSocket`].
//!
//! Both end when the server shuts down: event streams are completed, and a
//! WebSocket waiting in [`recv`](WebSocket::recv) is closed with code 1001.
//!
//! ```
//! use rustgeek_core::{IntoResponse, Response};
//! use rustgeek_realtime::{Event, Sse, WebSocketUpgrade, channel};
//!
//! async fn ticks() -> impl IntoResponse {
//!     let (events, stream) = channel(16);
//!     tokio::spawn(async move {
//!         for tick in 0..3 {
//!             // Fails once the client is gone.
//!             if events.send(Event::new().data(tick.to_string())).await.is_err() {
//!                 break;
//!             }
//!         }
//!     });
//!     Sse::new(stream)
//! }
//!
//! async fn echo(upgrade: WebSocketUpgrade) -> Response {
//!     upgrade.on_upgrade(|mut socket| async move {
//!         while let Some(Ok(message)) = socket.recv().await {
//!             if socket.send(message).await.is_err() {
//!                 break;
//!             }
//!         }
//!     })
//! }
//! ```

mod sse;
mod websocket;

pub use sse::{Disconnected, Event, EventSender, EventStream, Sse, channel};
pub use websocket::{Message, WebSocket, WebSocketError, WebSocketUpgrade};
