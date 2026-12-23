//! Application lifecycle utilities.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use pin_project_lite::pin_project;
use tokio::sync::watch;

/// The server's side of one connection, found in the request extensions.
///
/// Work that outlives its request, such as an upgraded WebSocket, keeps a clone:
/// it learns when the server is shutting down, the server waits for it to be
/// dropped, and the connection limit counts it until then.
#[derive(Clone)]
pub struct ConnectionHandle {
    shutdown: watch::Receiver<bool>,
    _slot: Option<Arc<dyn Any + Send + Sync>>,
}

impl ConnectionHandle {
    /// A handle of a server that sends `true` on `shutdown` when stopping.
    #[doc(hidden)]
    pub fn new(shutdown: watch::Receiver<bool>) -> Self {
        Self {
            shutdown,
            _slot: None,
        }
    }

    /// Keeps `slot`, such as a connection limit permit, until every clone of the
    /// handle is dropped.
    #[doc(hidden)]
    #[must_use]
    pub fn holding(mut self, slot: impl Any + Send + Sync) -> Self {
        self._slot = Some(Arc::new(slot));
        self
    }

    /// Resolves when the server starts shutting down, or is gone.
    pub async fn shutting_down(&self) {
        let _ = self.shutdown.clone().wait_for(|stopping| *stopping).await;
    }

    /// Whether the server is shutting down.
    pub fn is_shutting_down(&self) -> bool {
        *self.shutdown.borrow()
    }
}

impl fmt::Debug for ConnectionHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionHandle")
            .field("shutting_down", &self.is_shutting_down())
            .finish_non_exhaustive()
    }
}

/// Add this to the extensions of a response whose body never ends by itself,
/// such as an event stream, to have the server end it when shutting down.
#[derive(Debug, Clone, Copy, Default)]
pub struct EndOnShutdown;

/// Resolves when the process receives `Ctrl+C` or, on Unix, `SIGTERM`.
///
/// Used as the default graceful-shutdown trigger of the HTTP server.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => tracing::info!("received Ctrl+C, shutting down"),
        () = terminate => tracing::info!("received SIGTERM, shutting down"),
    }
}

pin_project! {
    /// A future that converts a panic raised while polling the inner future into an
    /// `Err` holding the panic payload. Created by [`catch_unwind_future`].
    #[doc(hidden)]
    pub struct CatchUnwind<F> {
        #[pin]
        inner: F,
    }
}

/// Wraps a future so that a panic inside it is captured instead of unwinding
/// through the caller. The kernel uses this to turn handler panics into
/// `500 Internal Server Error` responses.
#[doc(hidden)]
pub fn catch_unwind_future<F: Future>(future: F) -> CatchUnwind<F> {
    CatchUnwind { inner: future }
}

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, Box<dyn Any + Send>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = self.project().inner;
        match catch_unwind(AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(payload)),
        }
    }
}

/// Extracts a human-readable message from a panic payload.
#[doc(hidden)]
pub fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&'static str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message
    } else {
        "unknown panic payload"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn captures_panics() {
        let result: Result<(), _> = catch_unwind_future(async { panic!("boom") }).await;
        let payload = result.unwrap_err();
        assert_eq!(panic_message(&*payload), "boom");
    }

    #[tokio::test]
    async fn passes_through_output() {
        assert_eq!(catch_unwind_future(async { 7 }).await.unwrap(), 7);
    }
}
