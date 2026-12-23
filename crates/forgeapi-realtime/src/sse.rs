use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use forgeapi_core::lifecycle::EndOnShutdown;
use forgeapi_core::{Body, Bytes, HeaderValue, IntoResponse, Response, header};
use futures_core::Stream;
use serde::Serialize;
use tokio::sync::mpsc;
use tokio::time::{Instant, Sleep};

/// How often an idle stream sends a comment, so that proxies keep it open and a
/// gone client is noticed.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// One server-sent event.
///
/// ```
/// use std::time::Duration;
///
/// use forgeapi_realtime::Event;
///
/// let event = Event::new()
///     .name("price")
///     .id("42")
///     .retry(Duration::from_secs(5))
///     .data("19.90");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Event {
    name: Option<String>,
    data: Option<String>,
    id: Option<String>,
    retry: Option<Duration>,
    comment: Option<String>,
}

/// Line breaks would end a field, so single-line fields drop them.
fn single_line(value: impl Into<String>) -> String {
    let mut value = value.into();
    value.retain(|c| !matches!(c, '\r' | '\n' | '\0'));
    value
}

impl Event {
    /// An empty event. `EventSource` only reports events that have data.
    pub fn new() -> Self {
        Self::default()
    }

    /// The payload. It may span several lines.
    #[must_use]
    pub fn data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());
        self
    }

    /// Uses `value` serialized as JSON as the payload.
    pub fn json<T: Serialize + ?Sized>(self, value: &T) -> Result<Self, serde_json::Error> {
        Ok(self.data(serde_json::to_string(value)?))
    }

    /// The event type, which the client listens for with `addEventListener`.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(single_line(name));
        self
    }

    /// The identifier, which a reconnecting client sends back in the
    /// `Last-Event-ID` header.
    #[must_use]
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(single_line(id));
        self
    }

    /// How long the client waits before reconnecting.
    #[must_use]
    pub fn retry(mut self, delay: Duration) -> Self {
        self.retry = Some(delay);
        self
    }

    /// A line the client ignores.
    #[must_use]
    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    fn encode(&self) -> Bytes {
        let mut out = String::new();
        let mut field = |name: &str, value: &str| {
            // Every kind of line break the client recognizes.
            let value = value.replace("\r\n", "\n").replace('\r', "\n");
            for line in value.split('\n') {
                out.push_str(name);
                out.push_str(": ");
                out.push_str(line);
                out.push('\n');
            }
        };
        if let Some(comment) = &self.comment {
            field("", comment);
        }
        if let Some(name) = &self.name {
            field("event", name);
        }
        if let Some(id) = &self.id {
            field("id", id);
        }
        if let Some(retry) = self.retry {
            field("retry", &retry.as_millis().to_string());
        }
        if let Some(data) = &self.data {
            field("data", data);
        }
        out.push('\n');
        out.into()
    }
}

/// A `text/event-stream` response of the events of a stream.
///
/// The response ends when the stream does, or when the server shuts down; the
/// client then reconnects.
pub struct Sse<S> {
    stream: S,
    keep_alive: Option<Duration>,
}

impl<S> Sse<S>
where
    S: Stream<Item = Event> + Send + 'static,
{
    /// Streams the events of `stream`. [`channel`] creates one fed by a sender.
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            keep_alive: Some(KEEP_ALIVE),
        }
    }

    /// How long the stream may be silent before a comment is sent, or `None` to
    /// send none. Defaults to 15 seconds.
    #[must_use]
    pub fn keep_alive(mut self, interval: Option<Duration>) -> Self {
        self.keep_alive = interval;
        self
    }
}

impl<S> fmt::Debug for Sse<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sse")
            .field("keep_alive", &self.keep_alive)
            .finish_non_exhaustive()
    }
}

struct EventBody<S> {
    stream: Pin<Box<S>>,
    keep_alive: Option<(Duration, Pin<Box<Sleep>>)>,
}

impl<S: Stream<Item = Event>> Stream for EventBody<S> {
    type Item = Result<Bytes, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let next = self.stream.as_mut().poll_next(cx);
        let chunk = match next {
            Poll::Ready(None) => return Poll::Ready(None),
            Poll::Ready(Some(event)) => event.encode(),
            Poll::Pending => {
                let Some((_, sleep)) = &mut self.keep_alive else {
                    return Poll::Pending;
                };
                if sleep.as_mut().poll(cx).is_pending() {
                    return Poll::Pending;
                }
                Bytes::from_static(b":\n\n")
            }
        };
        if let Some((interval, sleep)) = &mut self.keep_alive {
            sleep.as_mut().reset(Instant::now() + *interval);
        }
        Poll::Ready(Some(Ok(chunk)))
    }
}

impl<S> IntoResponse for Sse<S>
where
    S: Stream<Item = Event> + Send + 'static,
{
    fn into_response(self) -> Response {
        let body = Body::from_stream(EventBody {
            stream: Box::pin(self.stream),
            keep_alive: self
                .keep_alive
                .map(|interval| (interval, Box::pin(tokio::time::sleep(interval)))),
        });
        let mut response = body.into_response();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        // Stops nginx from buffering the stream.
        headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
        response.extensions_mut().insert(EndOnShutdown);
        response
    }
}

/// The client of an event stream is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disconnected;

impl fmt::Display for Disconnected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the event stream is closed")
    }
}

impl std::error::Error for Disconnected {}

/// Sends events to an [`EventStream`]. Cloning is cheap.
#[derive(Debug, Clone)]
pub struct EventSender(mpsc::Sender<Event>);

impl EventSender {
    /// Queues an event, waiting while the client is behind.
    pub async fn send(&self, event: Event) -> Result<(), Disconnected> {
        self.0.send(event).await.map_err(|_| Disconnected)
    }

    /// Resolves when the client is gone or the server is shutting down.
    pub async fn closed(&self) {
        self.0.closed().await;
    }

    /// Whether [`closed`](Self::closed) would resolve at once.
    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

/// The events sent to an [`EventSender`]. It ends when every sender is dropped.
#[derive(Debug)]
pub struct EventStream(mpsc::Receiver<Event>);

impl Stream for EventStream {
    type Item = Event;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Event>> {
        self.0.poll_recv(cx)
    }
}

/// A sender and the stream of what it sends, holding up to `capacity` events.
///
/// # Panics
///
/// Panics when `capacity` is zero.
pub fn channel(capacity: usize) -> (EventSender, EventStream) {
    let (sender, receiver) = mpsc::channel(capacity);
    (EventSender(sender), EventStream(receiver))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(event: Event) -> String {
        String::from_utf8(event.encode().to_vec()).unwrap()
    }

    #[test]
    fn encodes_fields() {
        let event = Event::new()
            .name("price")
            .id("42")
            .retry(Duration::from_secs(5))
            .data("19.90");
        assert_eq!(
            encoded(event),
            "event: price\nid: 42\nretry: 5000\ndata: 19.90\n\n"
        );
        assert_eq!(encoded(Event::new().comment("hi")), ": hi\n\n");
    }

    #[test]
    fn line_breaks_cannot_add_fields() {
        let event = Event::new().name("a\ndata: forged").data("1\r\n2\r3\n");
        assert_eq!(
            encoded(event),
            "event: adata: forged\ndata: 1\ndata: 2\ndata: 3\ndata: \n\n"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn sends_events_and_keep_alive_comments() {
        let (sender, stream) = channel(4);
        let response = Sse::new(stream).into_response();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        assert!(response.extensions().get::<EndOnShutdown>().is_some());

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            sender.send(Event::new().data("late")).await.unwrap();
        });
        let body = response.into_body().collect().await.unwrap();
        assert_eq!(body, ":\n\ndata: late\n\n");
    }
}
