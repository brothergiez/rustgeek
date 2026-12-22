//! Hyper-based HTTP transport for ForgeApi.
//!
//! [`Server`] accepts connections on a [`TcpListener`], serves HTTP/1.1 and HTTP/2
//! with Hyper, and forwards every request to a [`Service`]. It handles graceful
//! shutdown, connection limits and header read timeouts; it knows nothing about
//! routing or handlers.
//!
//! ```no_run
//! use forgeapi_core::{IntoResponse, Request, service_fn};
//! use forgeapi_http::{Server, ServerConfig};
//!
//! # async fn run() -> std::io::Result<()> {
//! let service = service_fn(|_request: Request| async { "pong".into_response() });
//! Server::bind("127.0.0.1:3000", ServerConfig::default())
//!     .await?
//!     .serve(service)
//!     .await
//! # }
//! ```

use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use forgeapi_core::lifecycle::shutdown_signal;
use forgeapi_core::{Body, RemoteAddr, Service};
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::{TcpListener, ToSocketAddrs};
use tokio::sync::Semaphore;

/// Transport-level configuration.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ServerConfig {
    /// How long to wait for in-flight connections to finish after a shutdown
    /// signal. Defaults to 30 seconds.
    pub shutdown_timeout: Duration,
    /// Maximum number of concurrent connections. When the limit is reached, new
    /// connections wait in the OS accept backlog. Defaults to no limit.
    pub max_connections: Option<usize>,
    /// Maximum time a client may take to send request headers. Defaults to
    /// 30 seconds.
    pub header_read_timeout: Option<Duration>,
    /// Whether HTTP/1.1 keep-alive is enabled. Defaults to `true`.
    pub keep_alive: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            shutdown_timeout: Duration::from_secs(30),
            max_connections: None,
            header_read_timeout: Some(Duration::from_secs(30)),
            keep_alive: true,
        }
    }
}

impl ServerConfig {
    /// Sets [`ServerConfig::shutdown_timeout`].
    #[must_use]
    pub fn shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = timeout;
        self
    }

    /// Sets [`ServerConfig::max_connections`].
    #[must_use]
    pub fn max_connections(mut self, limit: usize) -> Self {
        self.max_connections = Some(limit);
        self
    }

    /// Sets [`ServerConfig::header_read_timeout`].
    #[must_use]
    pub fn header_read_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.header_read_timeout = timeout;
        self
    }

    /// Sets [`ServerConfig::keep_alive`].
    #[must_use]
    pub fn keep_alive(mut self, enabled: bool) -> Self {
        self.keep_alive = enabled;
        self
    }
}

/// An HTTP server bound to a TCP listener.
#[derive(Debug)]
pub struct Server {
    listener: TcpListener,
    config: ServerConfig,
}

impl Server {
    /// Binds a listener to `addr`.
    pub async fn bind(addr: impl ToSocketAddrs, config: ServerConfig) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        Ok(Self::from_listener(listener, config))
    }

    /// Uses an existing listener.
    pub fn from_listener(listener: TcpListener, config: ServerConfig) -> Self {
        Self { listener, config }
    }

    /// The local address the server is bound to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Serves `service` until `Ctrl+C` or `SIGTERM` is received.
    pub async fn serve<S: Service>(self, service: S) -> io::Result<()> {
        self.serve_with_shutdown(service, shutdown_signal()).await
    }

    /// Serves `service` until `signal` resolves, then drains in-flight
    /// connections for at most [`ServerConfig::shutdown_timeout`].
    pub async fn serve_with_shutdown<S, F>(self, service: S, signal: F) -> io::Result<()>
    where
        S: Service,
        F: Future<Output = ()> + Send,
    {
        let Self { listener, config } = self;
        let service = Arc::new(service);
        let builder = connection_builder(&config);
        let graceful = GracefulShutdown::new();
        let limiter = config.max_connections.map(|n| Arc::new(Semaphore::new(n)));

        tracing::info!(address = %listener.local_addr()?, "ForgeApi server listening");

        let mut signal = std::pin::pin!(signal);
        loop {
            let permit = match &limiter {
                Some(limiter) => tokio::select! {
                    permit = limiter.clone().acquire_owned() => match permit {
                        Ok(permit) => Some(permit),
                        Err(_) => break,
                    },
                    () = &mut signal => break,
                },
                None => None,
            };

            let (stream, remote) = tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok(accepted) => accepted,
                    Err(err) => {
                        handle_accept_error(err).await;
                        continue;
                    }
                },
                () = &mut signal => break,
            };

            if let Err(err) = stream.set_nodelay(true) {
                tracing::debug!(error = %err, "failed to set TCP_NODELAY");
            }

            let service = service.clone();
            let hyper_service =
                hyper::service::service_fn(move |request: hyper::Request<Incoming>| {
                    let service = service.clone();
                    async move {
                        let mut request = request.map(Body::new);
                        request.extensions_mut().insert(RemoteAddr(remote));
                        Ok::<_, Infallible>(service.call(request).await)
                    }
                });

            let connection = builder
                .serve_connection_with_upgrades(TokioIo::new(stream), hyper_service)
                .into_owned();
            let connection = graceful.watch(connection);

            tokio::spawn(async move {
                if let Err(err) = connection.await {
                    tracing::debug!(error = %err, peer = %remote, "connection closed with error");
                }
                drop(permit);
            });
        }

        drop(listener);
        tracing::info!("shutdown signal received, draining connections");

        tokio::select! {
            () = graceful.shutdown() => tracing::info!("all connections closed"),
            () = tokio::time::sleep(config.shutdown_timeout) => {
                tracing::warn!(
                    timeout = ?config.shutdown_timeout,
                    "shutdown timeout elapsed, closing remaining connections"
                );
            }
        }

        Ok(())
    }
}

fn connection_builder(config: &ServerConfig) -> Builder<TokioExecutor> {
    let mut builder = Builder::new(TokioExecutor::new());
    let mut http1 = builder.http1();
    http1.timer(TokioTimer::new()).keep_alive(config.keep_alive);
    if let Some(timeout) = config.header_read_timeout {
        http1.header_read_timeout(timeout);
    }
    builder.http2().timer(TokioTimer::new());
    builder
}

async fn handle_accept_error(err: io::Error) {
    use io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset};

    if matches!(
        err.kind(),
        ConnectionAborted | ConnectionRefused | ConnectionReset
    ) {
        return;
    }
    // Errors such as EMFILE are not specific to one connection; back off briefly
    // instead of spinning.
    tracing::error!(error = %err, "failed to accept connection");
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgeapi_core::{IntoResponse, Request, service_fn};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;

    async fn raw_request(addr: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn serves_requests_and_shuts_down_gracefully() {
        let server = Server::bind("127.0.0.1:0", ServerConfig::default())
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();

        let service = service_fn(|request: Request| async move {
            let peer = request.extensions().get::<RemoteAddr>().is_some();
            format!("{} {} peer={peer}", request.method(), request.uri().path()).into_response()
        });
        let handle = tokio::spawn(server.serve_with_shutdown(service, async {
            stopped.await.ok();
        }));

        let response = raw_request(
            addr,
            "GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.ends_with("GET /ping peer=true"), "{response}");

        stop.send(()).unwrap();
        handle.await.unwrap().unwrap();
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
