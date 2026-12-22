use std::borrow::Cow;
use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::{Bytes, BytesMut};
use forgeapi_error::{BoxError, ForgeError};
use futures_core::Stream;
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;
use http_body_util::combinators::UnsyncBoxBody;
use pin_project_lite::pin_project;
use sync_wrapper::SyncWrapper;

/// The body of a ForgeApi request or response.
///
/// A body is either empty, a single buffered chunk, or a boxed streaming body.
/// Buffered bodies report an exact size so the transport can emit a
/// `Content-Length` header; streaming bodies are sent with chunked encoding.
pub struct Body {
    kind: Kind,
}

enum Kind {
    Empty,
    Full(Option<Bytes>),
    Streaming {
        inner: SyncWrapper<UnsyncBoxBody<Bytes, BoxError>>,
        hint: SizeHint,
    },
}

impl Body {
    /// Creates an empty body.
    pub const fn empty() -> Self {
        Self { kind: Kind::Empty }
    }

    /// Creates a body from a single buffered chunk.
    pub fn full(data: impl Into<Bytes>) -> Self {
        let data = data.into();
        if data.is_empty() {
            Self::empty()
        } else {
            Self {
                kind: Kind::Full(Some(data)),
            }
        }
    }

    /// Wraps any [`http_body::Body`] producing [`Bytes`].
    pub fn new<B>(body: B) -> Self
    where
        B: http_body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<BoxError>,
    {
        let hint = body.size_hint();
        Self {
            kind: Kind::Streaming {
                inner: SyncWrapper::new(body.map_err(Into::into).boxed_unsync()),
                hint,
            },
        }
    }

    /// Creates a streaming body from a stream of chunks.
    ///
    /// ```
    /// use forgeapi_core::{Body, Bytes};
    /// # struct Chunks(Vec<Bytes>);
    /// # impl futures_core::Stream for Chunks {
    /// #     type Item = Result<Bytes, std::io::Error>;
    /// #     fn poll_next(
    /// #         mut self: std::pin::Pin<&mut Self>,
    /// #         _: &mut std::task::Context<'_>,
    /// #     ) -> std::task::Poll<Option<Self::Item>> {
    /// #         std::task::Poll::Ready(self.0.pop().map(Ok))
    /// #     }
    /// # }
    /// let body = Body::from_stream(Chunks(vec![Bytes::from("hello")]));
    /// ```
    pub fn from_stream<S, D, E>(stream: S) -> Self
    where
        S: Stream<Item = Result<D, E>> + Send + 'static,
        D: Into<Bytes>,
        E: Into<BoxError>,
    {
        Self::new(StreamBody { stream })
    }

    /// Returns the exact length of the body when it is known up front.
    pub fn exact_len(&self) -> Option<u64> {
        http_body::Body::size_hint(self).exact()
    }

    /// Buffers the whole body into memory.
    pub async fn collect(self) -> Result<Bytes, BoxError> {
        match self.kind {
            Kind::Empty => Ok(Bytes::new()),
            Kind::Full(data) => Ok(data.unwrap_or_default()),
            Kind::Streaming { inner, .. } => read_frames(inner.into_inner(), usize::MAX)
                .await
                .map_err(|err| match err {
                    ReadError::Body(err) => err,
                    ReadError::TooLarge => "body exceeds the maximum buffer size".into(),
                }),
        }
    }

    /// Buffers the whole body into memory, rejecting bodies larger than `limit` bytes.
    ///
    /// Returns `413 Payload Too Large` when the limit is exceeded and
    /// `400 Bad Request` when the body cannot be read.
    pub async fn collect_limited(self, limit: usize) -> Result<Bytes, ForgeError> {
        let too_large = || {
            ForgeError::payload_too_large(format!(
                "Request body exceeds the limit of {limit} bytes"
            ))
        };

        if let Some(len) = self.exact_len() {
            if len > limit as u64 {
                return Err(too_large());
            }
        }

        match self.kind {
            Kind::Empty => Ok(Bytes::new()),
            Kind::Full(data) => Ok(data.unwrap_or_default()),
            Kind::Streaming { inner, .. } => match read_frames(inner.into_inner(), limit).await {
                Ok(bytes) => Ok(bytes),
                Err(ReadError::TooLarge) => Err(too_large()),
                Err(ReadError::Body(err)) => {
                    Err(ForgeError::bad_request("Failed to read request body").with_source(err))
                }
            },
        }
    }
}

enum ReadError {
    TooLarge,
    Body(BoxError),
}

/// Reads every data frame of `body`, failing once more than `limit` bytes arrive.
///
/// Implemented by hand rather than with `http_body_util::Limited` so the returned
/// future stays provably `Send` inside `async fn` extractors.
async fn read_frames(
    mut body: UnsyncBoxBody<Bytes, BoxError>,
    limit: usize,
) -> Result<Bytes, ReadError> {
    let mut first: Option<Bytes> = None;
    let mut buffer = BytesMut::new();
    let mut total = 0usize;

    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(ReadError::Body)?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        total = total.saturating_add(data.len());
        if total > limit {
            return Err(ReadError::TooLarge);
        }
        match first.take() {
            None if buffer.is_empty() => first = Some(data),
            previous => {
                if let Some(previous) = previous {
                    buffer.extend_from_slice(&previous);
                }
                buffer.extend_from_slice(&data);
            }
        }
    }

    Ok(first.unwrap_or_else(|| buffer.freeze()))
}

impl Default for Body {
    fn default() -> Self {
        Self::empty()
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            Kind::Empty => f.write_str("Body::Empty"),
            Kind::Full(data) => f
                .debug_struct("Body::Full")
                .field("len", &data.as_ref().map_or(0, Bytes::len))
                .finish(),
            Kind::Streaming { .. } => f.write_str("Body::Streaming"),
        }
    }
}

impl http_body::Body for Body {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        match &mut self.get_mut().kind {
            Kind::Empty => Poll::Ready(None),
            Kind::Full(data) => Poll::Ready(data.take().map(|d| Ok(Frame::data(d)))),
            Kind::Streaming { inner, .. } => Pin::new(inner.get_mut()).poll_frame(cx),
        }
    }

    fn is_end_stream(&self) -> bool {
        match &self.kind {
            Kind::Empty => true,
            Kind::Full(data) => data.is_none(),
            Kind::Streaming { .. } => false,
        }
    }

    fn size_hint(&self) -> SizeHint {
        match &self.kind {
            Kind::Empty => SizeHint::with_exact(0),
            Kind::Full(data) => SizeHint::with_exact(data.as_ref().map_or(0, |d| d.len() as u64)),
            Kind::Streaming { hint, .. } => *hint,
        }
    }
}

macro_rules! body_from {
    ($($ty:ty),* $(,)?) => {
        $(
            impl From<$ty> for Body {
                fn from(value: $ty) -> Self {
                    Self::full(value)
                }
            }
        )*
    };
}

body_from!(Bytes, String, Vec<u8>, &'static str, &'static [u8]);

impl From<()> for Body {
    fn from(_: ()) -> Self {
        Self::empty()
    }
}

impl From<Cow<'static, str>> for Body {
    fn from(value: Cow<'static, str>) -> Self {
        match value {
            Cow::Borrowed(s) => Self::full(s),
            Cow::Owned(s) => Self::full(s),
        }
    }
}

impl From<Cow<'static, [u8]>> for Body {
    fn from(value: Cow<'static, [u8]>) -> Self {
        match value {
            Cow::Borrowed(s) => Self::full(s),
            Cow::Owned(s) => Self::full(s),
        }
    }
}

pin_project! {
    struct StreamBody<S> {
        #[pin]
        stream: S,
    }
}

impl<S, D, E> http_body::Body for StreamBody<S>
where
    S: Stream<Item = Result<D, E>>,
    D: Into<Bytes>,
    E: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        match self.project().stream.poll_next(cx) {
            Poll::Ready(Some(Ok(data))) => Poll::Ready(Some(Ok(Frame::data(data.into())))),
            Poll::Ready(Some(Err(err))) => Poll::Ready(Some(Err(err.into()))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn body_is_send_and_sync() {
        assert_send_sync::<Body>();
    }

    #[tokio::test]
    async fn collects_buffered_body() {
        let body = Body::from("hello");
        assert_eq!(body.exact_len(), Some(5));
        assert_eq!(body.collect().await.unwrap(), "hello");
    }

    #[tokio::test]
    async fn collect_limited_rejects_large_bodies() {
        let err = Body::from("0123456789")
            .collect_limited(4)
            .await
            .unwrap_err();
        assert_eq!(err.status(), http::StatusCode::PAYLOAD_TOO_LARGE);

        let streaming = Body::new(Full::new(Bytes::from_static(b"0123456789")));
        let err = streaming.collect_limited(4).await.unwrap_err();
        assert_eq!(err.status(), http::StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn collect_limited_accepts_bodies_within_limit() {
        let body = Body::new(Full::new(Bytes::from_static(b"abc")));
        assert_eq!(body.collect_limited(3).await.unwrap(), "abc");
    }

    struct Chunks(Vec<&'static str>);

    impl Stream for Chunks {
        type Item = Result<&'static str, std::io::Error>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(if self.0.is_empty() {
                None
            } else {
                Some(Ok(self.0.remove(0)))
            })
        }
    }

    #[tokio::test]
    async fn concatenates_streamed_chunks() {
        let body = Body::from_stream(Chunks(vec!["ab", "cd", "ef"]));
        assert_eq!(body.collect_limited(6).await.unwrap(), "abcdef");

        let body = Body::from_stream(Chunks(vec!["ab", "cd", "ef"]));
        let err = body.collect_limited(5).await.unwrap_err();
        assert_eq!(err.status(), http::StatusCode::PAYLOAD_TOO_LARGE);

        let body = Body::from_stream(Chunks(vec!["only"]));
        assert_eq!(body.collect().await.unwrap(), "only");
    }

    #[test]
    fn empty_chunk_becomes_empty_body() {
        assert!(http_body::Body::is_end_stream(&Body::from("")));
    }
}
