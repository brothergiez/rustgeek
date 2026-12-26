//! Apollo-compatible GraphQL for RustGeek.
//!
//! Build a schema with the re-exported macros, then serve it from
//! [`GraphQl`]. Queries and mutations use `POST` and `GET`. Subscriptions use
//! the same path over WebSocket, with `graphql-transport-ws` and the legacy
//! `graphql-ws` protocol.
//!
//! Resolvers read request data from the GraphQL context:
//!
//! - [`rustgeek_di::Scope`] resolves services, including request-scoped ones.
//! - [`rustgeek_core::HeaderMap`] is the handshake or HTTP headers.
//! - [`ConnectionParams`] is the payload of a subscription `connection_init`.
//!
//! ```
//! use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
//! use rustgeek_graphql::GraphQl;
//!
//! struct Query;
//!
//! #[Object]
//! impl Query {
//!     async fn hello(&self) -> &str {
//!         "hello"
//!     }
//! }
//!
//! let schema = Schema::new(Query, EmptyMutation, EmptySubscription);
//! let _endpoint = GraphQl::new(schema);
//! ```

use std::str::FromStr;

use async_graphql::http::{WebSocket as GraphQlSocket, WebSocketProtocols as Protocols, WsMessage};
use async_graphql::parser::types::{DocumentOperations, OperationType};
use async_graphql::{BatchRequest, BatchResponse, Data, Request};
use futures_util::StreamExt;
use rustgeek_context::RequestContext;
use rustgeek_controller::{FromContext, request_scope};
use rustgeek_core::{
    Body, HeaderMap, HeaderName, HeaderValue, Html, IntoResponse, Method, Response, StatusCode,
    header,
};
use rustgeek_di::Scope;
use rustgeek_realtime::{Message, WebSocket, WebSocketUpgrade};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

pub use async_graphql;
pub use async_graphql::{
    ComplexObject, Context, EmptyMutation, EmptySubscription, Enum, Error, ID, InputObject,
    Interface, Object, ObjectType, Result, Schema, SchemaBuilder, SimpleObject, Subscription,
    SubscriptionType, Union,
};

/// Payload sent by the client in a subscription `connection_init` message.
///
/// Apollo Client puts `connectionParams` here, often an `authorization` header.
#[derive(Debug, Clone)]
pub struct ConnectionParams(pub Value);

/// How a GraphQL endpoint behaves.
#[derive(Clone)]
pub struct GraphQl<Q, M, S> {
    schema: Schema<Q, M, S>,
    playground: bool,
    origins: Origins,
}

#[derive(Clone)]
enum Origins {
    Same,
    Listed(Vec<String>),
    Any,
}

impl<Q, M, S> GraphQl<Q, M, S> {
    /// Serves `schema`. The playground is on, and WebSockets accept the same host.
    pub fn new(schema: Schema<Q, M, S>) -> Self {
        Self {
            schema,
            playground: true,
            origins: Origins::Same,
        }
    }

    /// Serves the HTML playground on `GET` when the client asks for HTML.
    ///
    /// On by default. Turn it off on a public deployment.
    #[must_use]
    pub fn playground(mut self, playground: bool) -> Self {
        self.playground = playground;
        self
    }

    /// Also accepts subscription connections from these page origins.
    #[must_use]
    pub fn allow_origins<I, O>(mut self, origins: I) -> Self
    where
        I: IntoIterator<Item = O>,
        O: Into<String>,
    {
        self.origins = Origins::Listed(origins.into_iter().map(Into::into).collect());
        self
    }

    /// Accepts subscription connections from every origin.
    ///
    /// Use this only when the connection is not authenticated by cookies.
    #[must_use]
    pub fn allow_any_origin(mut self) -> Self {
        self.origins = Origins::Any;
        self
    }

    /// The schema this endpoint serves.
    pub fn schema(&self) -> &Schema<Q, M, S> {
        &self.schema
    }
}

impl<Q, M, S> From<Schema<Q, M, S>> for GraphQl<Q, M, S> {
    fn from(schema: Schema<Q, M, S>) -> Self {
        Self::new(schema)
    }
}

impl<Q, M, S> GraphQl<Q, M, S>
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    /// Handles one GraphQL request, including a WebSocket upgrade.
    pub async fn handle(&self, mut ctx: RequestContext) -> Response {
        if is_websocket(&ctx) {
            return self.upgrade(&mut ctx).await;
        }
        match *ctx.method() {
            Method::GET => self.get(ctx).await,
            Method::POST => self.post(ctx).await,
            _ => graphql_error(
                StatusCode::METHOD_NOT_ALLOWED,
                "GraphQL accepts GET and POST",
            ),
        }
    }

    async fn upgrade(&self, ctx: &mut RequestContext) -> Response {
        let upgrade = match WebSocketUpgrade::from_context(ctx).await {
            Ok(upgrade) => upgrade,
            Err(error) => return error.into_response(),
        };
        let Some((protocol_name, protocol)) = choose_protocol(upgrade.protocols()) else {
            return graphql_error(
                StatusCode::BAD_REQUEST,
                "The WebSocket subprotocol is not a GraphQL subscription protocol",
            );
        };
        let mut upgrade = match &self.origins {
            Origins::Same => upgrade,
            Origins::Listed(origins) => upgrade.allow_origins(origins.iter().cloned()),
            Origins::Any => upgrade.allow_any_origin(),
        };
        if !upgrade.protocols().is_empty() {
            upgrade = upgrade.protocol(protocol_name);
        }
        let schema = self.schema.clone();
        let headers = ctx.headers().clone();
        let scope = request_scope(ctx).ok();
        upgrade.on_upgrade(move |socket| serve_socket(schema, socket, protocol, headers, scope))
    }

    async fn get(&self, mut ctx: RequestContext) -> Response {
        let params = match parse_get(ctx.query_string().unwrap_or_default()) {
            Ok(params) => params,
            Err(message) => return graphql_error(StatusCode::BAD_REQUEST, &message),
        };
        if params.query.is_none() {
            if params.sdl.is_some() {
                return sdl_response(&self.schema);
            }
            if self.playground && wants_html(ctx.headers()) {
                return playground_response();
            }
            return graphql_error(StatusCode::BAD_REQUEST, "Missing GraphQL query");
        }
        let mut request = match params.into_request() {
            Ok(request) => request,
            Err(message) => return graphql_error(StatusCode::BAD_REQUEST, &message),
        };
        match operation_kind(&mut request) {
            Some(OperationType::Mutation) => {
                return graphql_error(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "Mutations are not accepted on GET",
                );
            }
            Some(OperationType::Subscription) => {
                return graphql_error(StatusCode::BAD_REQUEST, "Subscriptions require a WebSocket");
            }
            Some(OperationType::Query) | None => {}
        }
        attach(&mut request, &mut ctx);
        let response = self.schema.execute(request).await;
        let cache = response.cache_control;
        let headers = response.http_headers.clone();
        json_response(
            StatusCode::OK,
            &BatchResponse::Single(response),
            cache,
            headers,
        )
    }

    async fn post(&self, mut ctx: RequestContext) -> Response {
        if !csrf_allowed(ctx.headers()) {
            return graphql_error(
                StatusCode::BAD_REQUEST,
                "This request needs a JSON content type or an Apollo preflight header",
            );
        }
        let content_type = ctx
            .header(header::CONTENT_TYPE.as_str())
            .unwrap_or("application/json")
            .to_owned();
        let bytes = match ctx.body_bytes().await {
            Ok(bytes) => bytes,
            Err(error) => return error.into_response(),
        };
        let mut batch = match parse_post(&content_type, &bytes) {
            Ok(batch) => batch,
            Err(message) => return graphql_error(StatusCode::BAD_REQUEST, &message),
        };
        for request in batch.iter_mut() {
            attach(request, &mut ctx);
        }
        let response = self.schema.execute_batch(batch).await;
        let cache = response.cache_control();
        let headers = match &response {
            BatchResponse::Single(response) => response.http_headers.clone(),
            BatchResponse::Batch(_) => HeaderMap::new(),
        };
        json_response(StatusCode::OK, &response, cache, headers)
    }
}

/// Allows the playground's own style and script, and the query it posts back.
///
/// `SecurityHeaders` leaves a policy that is already set, the same way the
/// documentation page keeps the policy it needs.
const PLAYGROUND_CSP: &str = "default-src 'none'; \
script-src 'sha256-i0rVNQZOIpCUt9an3f9F/cnnEZJYmdf3QzVnPVPdPE8='; \
style-src 'sha256-ZBgd6xbC2DUKzjuv64owrdpB5xQj/QxDc4nZ5OYMm88='; \
connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// A browser playground that posts queries to the same path.
const PLAYGROUND: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>GraphQL</title>
<style>
body { font-family: sans-serif; margin: 2rem; max-width: 52rem; color: #18181b; }
textarea { width: 100%; height: 12rem; font-family: ui-monospace, monospace; }
pre { background: #f4f4f5; padding: 1rem; overflow: auto; }
</style>
</head>
<body>
<h1>GraphQL</h1>
<p>Queries and mutations use this path. Subscriptions use it over WebSocket.</p>
<textarea id="query">{ __typename }</textarea>
<p><button id="run" type="button">Run</button></p>
<pre id="out"></pre>
<script>
document.getElementById("run").onclick = async () => {
  const response = await fetch(location.pathname, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ query: document.getElementById("query").value })
  });
  document.getElementById("out").textContent = JSON.stringify(await response.json(), null, 2);
};
</script>
</body>
</html>
"#;

fn playground_response() -> Response {
    let mut response = Html(PLAYGROUND).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(PLAYGROUND_CSP),
    );
    response
}

#[derive(Debug, Default, Deserialize)]
struct GetParams {
    query: Option<String>,
    #[serde(alias = "operationName")]
    operation_name: Option<String>,
    variables: Option<String>,
    extensions: Option<String>,
    #[serde(default)]
    sdl: Option<String>,
}

impl GetParams {
    fn into_request(self) -> Result<Request, String> {
        let query = self.query.unwrap_or_default();
        let mut request = Request::new(query);
        if let Some(name) = self.operation_name.filter(|name| !name.is_empty()) {
            request = request.operation_name(name);
        }
        if let Some(variables) = self.variables.filter(|value| !value.is_empty()) {
            let variables = serde_json::from_str(&variables)
                .map_err(|error| format!("Invalid variables: {error}"))?;
            request = request.variables(variables);
        }
        if let Some(extensions) = self.extensions.filter(|value| !value.is_empty()) {
            request.extensions = serde_json::from_str(&extensions)
                .map_err(|error| format!("Invalid extensions: {error}"))?;
        }
        Ok(request)
    }
}

fn parse_get(query: &str) -> Result<GetParams, String> {
    let mut params: GetParams = serde_urlencoded::from_str(query)
        .map_err(|error| format!("Invalid query string: {error}"))?;
    // `?sdl` has no value. serde_urlencoded then leaves the field empty, and a
    // bare flag is easier to spot on the raw string.
    if params.sdl.is_none()
        && query
            .split('&')
            .any(|pair| pair == "sdl" || pair.starts_with("sdl="))
    {
        params.sdl = Some(String::new());
    }
    Ok(params)
}

fn parse_post(content_type: &str, bytes: &[u8]) -> Result<BatchRequest, String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or(content_type)
        .trim();
    if mime.eq_ignore_ascii_case("application/graphql") {
        let query = std::str::from_utf8(bytes)
            .map_err(|_| "The GraphQL body is not valid UTF-8".to_owned())?;
        return Ok(BatchRequest::Single(Request::new(query)));
    }
    serde_json::from_slice(bytes).map_err(|error| format!("Invalid GraphQL request: {error}"))
}

fn operation_kind(request: &mut Request) -> Option<OperationType> {
    let wanted = request.operation_name.clone();
    let document = request.parsed_query().ok()?;
    match &document.operations {
        DocumentOperations::Single(operation) => Some(operation.node.ty),
        DocumentOperations::Multiple(operations) => {
            if let Some(name) = wanted {
                operations
                    .iter()
                    .find(|(candidate, _)| candidate.as_str() == name)
                    .map(|(_, operation)| operation.node.ty)
            } else if operations.len() == 1 {
                operations
                    .values()
                    .next()
                    .map(|operation| operation.node.ty)
            } else {
                None
            }
        }
    }
}

fn attach(request: &mut Request, ctx: &mut RequestContext) {
    if let Ok(scope) = request_scope(ctx) {
        request.data.insert(scope);
    }
    request.data.insert(ctx.headers().clone());
}

fn csrf_allowed(headers: &HeaderMap) -> bool {
    if headers.contains_key("apollo-require-preflight")
        || headers.contains_key("x-apollo-operation-name")
    {
        return true;
    }
    let Some(content_type) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or(content_type)
        .trim();
    mime.eq_ignore_ascii_case("application/json")
        || mime.eq_ignore_ascii_case("application/graphql")
        || mime.eq_ignore_ascii_case("application/graphql+json")
}

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| {
            accept
                .split(',')
                .any(|item| item.trim().starts_with("text/html"))
        })
}

fn is_websocket(ctx: &RequestContext) -> bool {
    ctx.method() == Method::GET
        && ctx.headers().get(header::UPGRADE).is_some_and(|value| {
            value
                .to_str()
                .is_ok_and(|value| value.eq_ignore_ascii_case("websocket"))
        })
}

fn choose_protocol(offered: &[String]) -> Option<(&'static str, Protocols)> {
    if offered.is_empty() {
        // Older clients speak the legacy protocol and send no subprotocol.
        return Some(("graphql-ws", Protocols::SubscriptionsTransportWS));
    }
    offered.iter().find_map(|item| {
        let protocol = Protocols::from_str(item).ok()?;
        Some((protocol.sec_websocket_protocol(), protocol))
    })
}

async fn serve_socket<Q, M, S>(
    schema: Schema<Q, M, S>,
    mut socket: WebSocket,
    protocol: Protocols,
    headers: HeaderMap,
    scope: Option<Scope>,
) where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let (incoming, receiver) = mpsc::channel::<Vec<u8>>(32);
    let mut incoming = Some(incoming);
    let input = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|bytes| (bytes, receiver))
    });
    let mut data = Data::default();
    data.insert(headers);
    if let Some(scope) = scope {
        data.insert(scope);
    }
    let mut stream = Box::pin(
        GraphQlSocket::new(schema, input, protocol)
            .connection_data(data)
            .on_connection_init(|payload| async move {
                let mut data = Data::default();
                data.insert(ConnectionParams(payload));
                Ok(data)
            }),
    );

    let mut reading = true;
    loop {
        tokio::select! {
            outgoing = stream.next() => {
                match outgoing {
                    Some(WsMessage::Text(text)) => {
                        if socket.send(text).await.is_err() {
                            break;
                        }
                    }
                    Some(WsMessage::Close(code, reason)) => {
                        let _ = socket.close_with_code(code, clip_reason(&reason)).await;
                        break;
                    }
                    None => break,
                }
            }
            message = socket.recv(), if reading => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        let failed = match &incoming {
                            Some(incoming) => incoming.send(text.into_bytes()).await.is_err(),
                            None => true,
                        };
                        if failed {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        let failed = match &incoming {
                            Some(incoming) => incoming.send(bytes.to_vec()).await.is_err(),
                            None => true,
                        };
                        if failed {
                            break;
                        }
                    }
                    Some(Err(_)) | None => {
                        reading = false;
                        incoming = None;
                    }
                }
            }
        }
    }
}

fn clip_reason(reason: &str) -> &str {
    if reason.len() <= 123 {
        return reason;
    }
    let mut end = 123;
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

fn sdl_response<Q, M, S>(schema: &Schema<Q, M, S>) -> Response
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let mut response = Body::from(schema.sdl()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn json_response(
    status: StatusCode,
    body: &BatchResponse,
    cache: async_graphql::CacheControl,
    extra: HeaderMap,
) -> Response {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| {
        br#"{"errors":[{"message":"Failed to encode the GraphQL response"}]}"#.to_vec()
    });
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Some(value) = cache_control_value(cache)
        && let Ok(value) = HeaderValue::from_str(&value)
    {
        headers.insert(header::CACHE_CONTROL, value);
    }
    for (name, value) in extra.iter() {
        headers.insert(name, value.clone());
    }
    response
}

fn cache_control_value(cache: async_graphql::CacheControl) -> Option<String> {
    if cache.max_age < 0 {
        Some("no-cache".to_owned())
    } else if cache.max_age > 0 {
        let scope = if cache.public { "public" } else { "private" };
        Some(format!("{scope}, max-age={}", cache.max_age))
    } else {
        None
    }
}

fn graphql_error(status: StatusCode, message: &str) -> Response {
    let body = json!({ "errors": [{ "message": message }] });
    let mut response = Response::new(Body::from(body.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
