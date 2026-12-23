//! Hyper-based HTTP transport for ForgeApi.
//!
//! [`Server`] accepts connections on a [`TcpListener`], serves HTTP/1.1 and HTTP/2
//! with Hyper, and forwards every request to a [`Service`]. It handles graceful
//! shutdown, connection limits and the timeouts that stop slow or silent clients
//! from holding connections; it knows nothing about routing or handlers.
//!
//! ```no_run
//! use rustgeek_core::{IntoResponse, Request, service_fn};
//! use rustgeek_http::{Server, ServerConfig};
//!
//! # async fn run() -> std::io::Result<()> {
//! let service = service_fn(|_request: Request| async { "pong".into_response() });
//! Server::bind("127.0.0.1:3000", ServerConfig::default())
//!     .await?
//!     .serve(service)
//!     .await
//! # }
//! ```

mod guard;
#[cfg(feature = "tls")]
mod tls;

use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;
use http_body::Body as _;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use rustgeek_core::lifecycle::{ConnectionHandle, EndOnShutdown, shutdown_signal};
use rustgeek_core::{Body, BoxFuture, Bytes, RemoteAddr, Service};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, ToSocketAddrs};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;

use crate::guard::{InFlight, Tracked, WriteTimeout, idle};
#[cfg(feature = "tls")]
pub use crate::tls::TlsConfig;

/// How long a connection being closed for being idle may take to send what is
/// left.
const CLOSE_GRACE: Duration = Duration::from_secs(30);

/// Transport-level configuration.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ServerConfig {
    /// How long to wait for in-flight connections to finish after a shutdown
    /// signal. Defaults to 30 seconds.
    pub shutdown_timeout: Duration,
    /// Maximum number of concurrent connections. When the limit is reached, new
    /// connections wait in the OS accept backlog. Defaults to 10,000; `None`
    /// removes the limit.
    pub max_connections: Option<usize>,
    /// Maximum time a client may take to send request headers. Defaults to
    /// 30 seconds.
    pub header_read_timeout: Option<Duration>,
    /// Whether HTTP/1.1 keep-alive is enabled. Defaults to `true`.
    pub keep_alive: bool,
    /// Closes a connection that has had no request in progress for this long.
    /// A response still being produced, such as an event stream, keeps it open.
    /// Defaults to 60 seconds.
    pub idle_timeout: Option<Duration>,
    /// Closes a connection when the client accepts no data for this long.
    /// Defaults to 30 seconds.
    pub write_timeout: Option<Duration>,
    /// Maximum number of requests in progress on one HTTP/2 connection.
    /// Defaults to 100.
    pub max_concurrent_streams: u32,
    /// Serves HTTPS with this certificate. Requires the `tls` feature.
    #[cfg(feature = "tls")]
    pub tls: Option<TlsConfig>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            shutdown_timeout: Duration::from_secs(30),
            max_connections: Some(10_000),
            header_read_timeout: Some(Duration::from_secs(30)),
            keep_alive: true,
            idle_timeout: Some(Duration::from_secs(60)),
            write_timeout: Some(Duration::from_secs(30)),
            max_concurrent_streams: 100,
            #[cfg(feature = "tls")]
            tls: None,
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

    /// Sets [`ServerConfig::idle_timeout`].
    #[must_use]
    pub fn idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Sets [`ServerConfig::write_timeout`].
    #[must_use]
    pub fn write_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.write_timeout = timeout;
        self
    }

    /// Sets [`ServerConfig::max_concurrent_streams`].
    #[must_use]
    pub fn max_concurrent_streams(mut self, streams: u32) -> Self {
        self.max_concurrent_streams = streams;
        self
    }

    /// Serves HTTPS, and only HTTPS.
    #[cfg(feature = "tls")]
    #[must_use]
    pub fn tls(mut self, tls: TlsConfig) -> Self {
        self.tls = Some(tls);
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
    /// connections for at most [`ServerConfig::shutdown_timeout`] and closes
    /// those that remain. Dropping the future closes them at once.
    ///
    /// Every request carries a [`ConnectionHandle`], and responses marked with
    /// [`EndOnShutdown`] are ended when the server starts shutting down.
    pub async fn serve_with_shutdown<S, F>(self, service: S, signal: F) -> io::Result<()>
    where
        S: Service,
        F: Future<Output = ()> + Send,
    {
        let Self { listener, config } = self;
        let service = Arc::new(service);
        let builder = Arc::new(connection_builder(&config));
        let mut connections = JoinSet::new();
        let (stop, stopped) = watch::channel(false);
        let limiter = config.max_connections.map(|n| Arc::new(Semaphore::new(n)));

        tracing::info!(address = %listener.local_addr()?, "ForgeApi server listening");

        let mut signal = std::pin::pin!(signal);
        loop {
            // Forget the connections that have ended.
            while connections.try_join_next().is_some() {}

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
            let handle = ConnectionHandle::new(stopped.clone()).holding(permit);
            let requests = Arc::new(watch::Sender::new(0));
            let mut in_flight = requests.subscribe();
            let hyper_service =
                hyper::service::service_fn(move |request: hyper::Request<Incoming>| {
                    let service = service.clone();
                    let handle = handle.clone();
                    let request_in_flight = InFlight::start(&requests);
                    async move {
                        let mut request = request.map(Body::new);
                        request.extensions_mut().insert(RemoteAddr(remote));
                        request.extensions_mut().insert(handle.clone());
                        let mut response = service.call(request).await;
                        if response.extensions().get::<EndOnShutdown>().is_some() {
                            response = response.map(|body| until_shutdown(body, handle));
                        }
                        Ok::<_, Infallible>(response.map(|body| Tracked {
                            body,
                            _in_flight: request_in_flight,
                        }))
                    }
                });

            let stream = WriteTimeout::new(stream, config.write_timeout);
            let builder = builder.clone();
            #[cfg_attr(not(feature = "tls"), allow(unused_mut))]
            let mut stopped = stopped.clone();
            let idle_timeout = config.idle_timeout;
            #[cfg(feature = "tls")]
            let tls = config.tls.clone();
            #[cfg(feature = "tls")]
            let handshake_timeout = config
                .header_read_timeout
                .unwrap_or(Duration::from_secs(10));

            let connection = async move {
                #[cfg(feature = "tls")]
                if let Some(tls) = tls {
                    let handshake = tokio::time::timeout(handshake_timeout, tls.accept(stream));
                    let handshake = tokio::select! {
                        handshake = handshake => handshake,
                        () = async { drop(stopped.wait_for(|stop| *stop).await) } => return,
                    };
                    match handshake {
                        Ok(Ok(stream)) => {
                            let close = Close {
                                stopped,
                                in_flight: &mut in_flight,
                                idle_timeout,
                            };
                            drive(&builder, stream, hyper_service, close, remote).await;
                        }
                        Ok(Err(error)) => {
                            tracing::debug!(%error, peer = %remote, "TLS handshake failed");
                        }
                        Err(_) => tracing::debug!(peer = %remote, "TLS handshake timed out"),
                    }
                    return;
                }
                let close = Close {
                    stopped,
                    in_flight: &mut in_flight,
                    idle_timeout,
                };
                drive(&builder, stream, hyper_service, close, remote).await;
            };
            connections.spawn(connection);
        }

        drop(listener);
        tracing::info!("shutdown signal received, draining connections");

        drop(stopped);
        stop.send_replace(true);
        // Every connection holds a receiver, as do upgraded ones through their
        // handle.
        tokio::select! {
            () = stop.closed() => tracing::info!("all connections closed"),
            () = tokio::time::sleep(config.shutdown_timeout) => {
                tracing::warn!(
                    timeout = ?config.shutdown_timeout,
                    "shutdown timeout elapsed, closing remaining connections"
                );
                connections.shutdown().await;
            }
        }

        Ok(())
    }
}

/// When to close a connection the client keeps open.
struct Close<'a> {
    stopped: watch::Receiver<bool>,
    in_flight: &'a mut watch::Receiver<usize>,
    idle_timeout: Option<Duration>,
}

/// Serves one connection until either side closes it.
async fn drive<I, S>(
    builder: &Builder<TokioExecutor>,
    stream: I,
    service: S,
    close: Close<'_>,
    remote: SocketAddr,
) where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    S: hyper::service::Service<
            hyper::Request<Incoming>,
            Response = hyper::Response<Tracked>,
            Error = Infallible,
        >,
    S::Future: Send + 'static,
{
    let Close {
        mut stopped,
        in_flight,
        idle_timeout,
    } = close;
    let connection = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
    let mut connection = std::pin::pin!(connection);
    let result = tokio::select! {
        result = connection.as_mut() => result,
        () = async { drop(stopped.wait_for(|stop| *stop).await) } => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
        () = idle(in_flight, idle_timeout) => {
            connection.as_mut().graceful_shutdown();
            tokio::select! {
                result = connection => result,
                () = idle(in_flight, Some(CLOSE_GRACE)) => return,
            }
        }
    };
    if let Err(err) = result {
        tracing::debug!(error = %err, peer = %remote, "connection closed with error");
    }
}

/// The data of `body` until the server shuts down.
struct UntilShutdown {
    body: Body,
    shutdown: Option<BoxFuture<'static, ()>>,
}

fn until_shutdown(body: Body, handle: ConnectionHandle) -> Body {
    Body::from_stream(UntilShutdown {
        body,
        shutdown: Some(Box::pin(async move { handle.shutting_down().await })),
    })
}

impl Stream for UntilShutdown {
    type Item = Result<Bytes, rustgeek_core::BoxError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(shutdown) = &mut self.shutdown else {
            return Poll::Ready(None);
        };
        if shutdown.as_mut().poll(cx).is_ready() {
            self.shutdown = None;
            return Poll::Ready(None);
        }
        loop {
            match Pin::new(&mut self.body).poll_frame(cx) {
                Poll::Ready(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        return Poll::Ready(Some(Ok(data)));
                    }
                }
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Some(Err(error))),
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

fn connection_builder(config: &ServerConfig) -> Builder<TokioExecutor> {
    let mut builder = Builder::new(TokioExecutor::new());
    let mut http1 = builder.http1();
    http1.timer(TokioTimer::new()).keep_alive(config.keep_alive);
    if let Some(timeout) = config.header_read_timeout {
        http1.header_read_timeout(timeout);
    }
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(config.max_concurrent_streams)
        // Notices peers that vanished without closing the connection.
        .keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(20));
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
    use rustgeek_core::{IntoResponse, Request, service_fn};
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

    /// A body producing one chunk and then nothing, forever.
    struct Endless(bool);

    impl Stream for Endless {
        type Item = Result<&'static str, std::io::Error>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            if std::mem::replace(&mut self.0, true) {
                Poll::Pending
            } else {
                Poll::Ready(Some(Ok("first")))
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ends_marked_bodies_on_shutdown() {
        let config = ServerConfig::default().shutdown_timeout(Duration::from_secs(20));
        let server = Server::bind("127.0.0.1:0", config).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let service = service_fn(|_: Request| async {
            let mut response = Body::from_stream(Endless(false)).into_response();
            response.extensions_mut().insert(EndOnShutdown);
            response
        });
        let handle = tokio::spawn(server.serve_with_shutdown(service, async {
            stopped.await.ok();
        }));

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut received = Vec::new();
        while !String::from_utf8_lossy(&received).contains("first") {
            assert!(stream.read_buf(&mut received).await.unwrap() > 0);
        }
        stop.send(()).unwrap();

        let finished = async {
            stream.read_to_end(&mut received).await.unwrap();
            handle.await.unwrap().unwrap();
        };
        tokio::time::timeout(Duration::from_secs(5), finished)
            .await
            .expect("the endless body delayed shutdown");
        // The chunked body was completed, not cut off.
        assert!(received.ends_with(b"0\r\n\r\n"), "{received:?}");
    }

    #[cfg(feature = "tls")]
    #[tokio::test(flavor = "multi_thread")]
    async fn serves_https() {
        use tokio_rustls::TlsConnector;
        use tokio_rustls::rustls::pki_types::ServerName;
        use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs};

        let signed = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let tls = TlsConfig::from_pem(
            signed.cert.pem().as_bytes(),
            signed.signing_key.serialize_pem().as_bytes(),
        )
        .unwrap();
        let service = service_fn(|request: Request| async move {
            format!("{:?}", request.version()).into_response()
        });
        let (addr, _server) = serve(ServerConfig::default().tls(tls), service).await;

        let mut roots = RootCertStore::empty();
        roots.add(signed.cert.der().clone()).unwrap();
        let mut client =
            ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
        client.alpn_protocols = vec![b"http/1.1".to_vec()];
        let stream = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let mut stream = TlsConnector::from(Arc::new(client))
            .connect(name, stream)
            .await
            .unwrap();
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"http/1.1"[..]));
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");

        // Plain HTTP gets no answer.
        let response = raw_request(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(!response.contains("HTTP/1.1 200"), "{response}");
    }

    #[cfg(feature = "tls")]
    #[test]
    fn rejects_unusable_certificates() {
        assert!(TlsConfig::from_pem(b"", b"").is_err());
        let error = TlsConfig::from_pem_files("missing.pem", "missing.key").unwrap_err();
        assert!(error.to_string().contains("missing.pem"), "{error}");
    }

    async fn serve<S: Service>(config: ServerConfig, service: S) -> (SocketAddr, TestServer) {
        let server = Server::bind("127.0.0.1:0", config).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(server.serve_with_shutdown(service, async {
            stopped.await.ok();
        }));
        (addr, TestServer { stop, task })
    }

    struct TestServer {
        stop: oneshot::Sender<()>,
        task: tokio::task::JoinHandle<io::Result<()>>,
    }

    /// Everything the server sends before closing the connection.
    async fn until_closed(stream: &mut TcpStream) -> String {
        let mut received = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut received))
            .await
            .expect("the connection stayed open")
            .ok();
        String::from_utf8_lossy(&received).into_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closes_idle_connections() {
        let config = ServerConfig::default().idle_timeout(Some(Duration::from_millis(200)));
        let service = service_fn(|_: Request| async {
            // Longer than the idle timeout: a request in progress is not idle.
            tokio::time::sleep(Duration::from_millis(500)).await;
            "done".into_response()
        });
        let (addr, _server) = serve(config, service).await;

        // Never sends a byte.
        let mut silent = TcpStream::connect(addr).await.unwrap();
        assert_eq!(until_closed(&mut silent).await, "");

        // Kept alive after its response.
        let mut kept = TcpStream::connect(addr).await.unwrap();
        kept.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        assert!(until_closed(&mut kept).await.ends_with("done"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closes_remaining_connections_after_the_shutdown_timeout() {
        let config = ServerConfig::default().shutdown_timeout(Duration::from_millis(200));
        let (started, mut starting) = tokio::sync::mpsc::unbounded_channel();
        let service = service_fn(move |_: Request| {
            started.send(()).unwrap();
            std::future::pending::<rustgeek_core::Response>()
        });
        let (addr, server) = serve(config, service).await;
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        starting.recv().await.unwrap();

        server.stop.send(()).unwrap();
        server.task.await.unwrap().unwrap();
        assert_eq!(until_closed(&mut stream).await, "");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn waits_for_work_holding_a_connection_handle() {
        let server = Server::bind("127.0.0.1:0", ServerConfig::default())
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let (done, mut finished) = tokio::sync::mpsc::unbounded_channel();
        let service = service_fn(move |request: Request| {
            let connection = request.extensions().get::<ConnectionHandle>().cloned();
            let done = done.clone();
            async move {
                tokio::spawn(async move {
                    let connection = connection.unwrap();
                    connection.shutting_down().await;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    done.send(()).unwrap();
                });
                "ok".into_response()
            }
        });
        let handle = tokio::spawn(server.serve_with_shutdown(service, async {
            stopped.await.ok();
        }));
        raw_request(
            addr,
            "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;

        stop.send(()).unwrap();
        handle.await.unwrap().unwrap();
        finished.try_recv().expect("the server did not wait");
    }
}
