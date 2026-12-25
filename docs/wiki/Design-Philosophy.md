# Design philosophy

RustGeek is a native REST API framework. The core accepts a request, finds a
route and runs a handler. Databases, authentication, jobs and third-party
adapters stay optional, so an application enables only what it uses.

This page states the rules behind that design and follows a request through the
framework. Every diagram is Mermaid.

## Principles

| Principle | Rule |
|---|---|
| Native | Routing, request context, handlers, middleware and the application kernel are implemented in this repository. Tokio runs async tasks, Hyper speaks HTTP, and Serde encodes JSON. |
| Async first | A request does not block the runtime while it waits on I/O. Handlers are `async` functions. Shutdown stops accepting connections and waits for requests already in flight. |
| Type safety | Path, query, JSON, state and headers are extracted into types. Invalid input becomes a `GeekError` before the handler body runs. |
| Modular | Each concern is a crate. Optional crates are facade features and are absent from a build that does not enable them. |
| Developer friendly | The same `GeekResult` and `?` work in handlers, extractors and services. The `geek` CLI writes the project layout. |
| Extensible | Middleware, extractors, error handling and service lifetimes are application code. |
| Secure by default | A `5xx` response does not include the internal message, details or cause. Those stay in the logs. |
| Observable | Request id, structured logs and Prometheus metrics can wrap every routed request, including `404` and `405`. |
| Explicit ownership | Application state is shared read-only. Services declare whether they are created once, once per request, or on every resolve. |
| Maintainable | Core crates do not depend on optional crates. The crate graph has no cycles. The public API is stable within `1.x`. |

## Layers

The transport knows HTTP. The kernel knows routes and middleware. Handlers know
the application. Optional features are reached from application code.

```mermaid
flowchart TB
    Client[HTTP client]

    subgraph TransportLayer["Transport"]
        Accept[Accept TCP]
        Http[HTTP/1.1 and HTTP/2]
        Limits[Connection limit and header timeout]
    end

    subgraph KernelLayer["Kernel"]
        Canonical[Canonical path]
        Context[RequestContext]
        Global[Global middleware]
        Router[Route lookup]
        RouteMw[Group and route middleware]
    end

    subgraph HandlerLayer["Handler"]
        Extract[Extractors in argument order]
        Logic[Handler or controller]
    end

    subgraph OptionalLayer["Optional, only when enabled"]
        Auth[Authentication]
        Db[(Database)]
        Cache[(Cache)]
        Queue[Job queue]
    end

    Client --> Accept --> Http --> Limits --> Canonical --> Context --> Global --> Router --> RouteMw --> Extract --> Logic
    Logic --> Auth
    Logic --> Db
    Logic --> Cache
    Logic --> Queue
    Logic --> RouteMw
    RouteMw --> Global
    Global --> Http
    Http --> Client
```

| Layer | Crates | Depends on optional features? |
|---|---|---|
| Transport | `rustgeek-http` | No |
| Core | `rustgeek-core`, `rustgeek-error`, `rustgeek-router`, `rustgeek-context` | No |
| Application | `rustgeek-controller`, `rustgeek-middleware`, `rustgeek-di`, `rustgeek-validation` | No |
| Facade | `rustgeek` | Only through opt-in features |
| Optional | database drivers, `rustgeek-auth`, jobs, cache, adapters | Yes, and only where that feature requires it |

A generated project keeps the same split in application code:

```mermaid
flowchart TD
    Controller["Controller: routing, extraction, validation, status codes"]
    Service["Service: business rules and domain errors"]
    Repository["Repository: data access behind a trait"]

    Controller --> Service --> Repository
```

## Startup

`GeekApp::listen` binds the address, then finalizes the application, then
accepts traffic. Finalizing builds the dependency container. A missing
dependency, a cycle, or a singleton that depends on a request-scoped service
fails startup instead of the first request. Singletons are created when the
container is built.

The default listen address is `127.0.0.1:3000`. The default body limit is 2 MiB.
The default request timeout is 30 seconds, and `request_timeout = 0` disables it.

```mermaid
flowchart TD
    Start[GeekApp::new] --> Register[Register state, services, middleware and routes]
    Register --> Listen[listen or run]
    Listen --> Bind[Bind the listen address]
    Bind --> Finalize[try_into_service]
    Finalize --> Graph{Dependency graph valid?}
    Graph -->|No| Fail[Startup error]
    Graph -->|Yes| Singletons[Create singleton services]
    Singletons --> Serve[Accept connections]
    Serve --> Shutdown[Shutdown signal]
    Shutdown --> Drain[Stop accepting and finish in-flight requests]
```

## Request flow

The transport turns bytes into a `Request` and records the peer address. The
kernel owns everything after that. The default connection limit is 10,000, and
the default header read timeout is 30 seconds.

```mermaid
sequenceDiagram
    participant Client
    participant Transport as rustgeek-http
    participant Kernel as GeekService
    participant Global as Global middleware
    participant Router
    participant Route as Group and route middleware
    participant Handler
    participant Scope as Request scope

    Client->>Transport: HTTP request
    Transport->>Kernel: Request and RemoteAddr
    Kernel->>Kernel: Canonicalize the path
    alt Path contains ., .. or bad encoding
        Kernel->>Kernel: 400 INVALID_PATH
    else Path is usable
        Kernel->>Kernel: RequestContext, body limit and deadline
        Kernel->>Global: Outer pipeline, timeout plus 1s grace, panic isolation
        Global->>Router: lookup(method, path)
        alt No route
            Router-->>Global: 404, or the fallback handler
        else Path matches, method does not
            Router-->>Global: 405 and Allow, or automatic OPTIONS
        else Route matches
            Router->>Route: Path params and matched route
            Route->>Handler: RequestContext
            Handler->>Handler: Extractors run in argument order
            Handler->>Scope: Create the scope on the first Inject
            Handler->>Handler: Valid runs validation rules
            Handler-->>Route: IntoResponse
            Route-->>Global: Response
        end
        Global-->>Kernel: Response
    end
    Kernel->>Kernel: Error handler, if the response carries ErrorInfo
    Kernel-->>Transport: Response
    Transport-->>Client: HTTP response
```

### What each step does

1. **Transport.** `rustgeek-http` accepts the connection, applies the connection
   limit and the header read timeout, and calls the kernel. It does not route.
2. **Canonical path.** Empty segments and a trailing slash are removed, and
   needless percent-encoding is decoded. `.` and `..` segments, and broken
   percent-encoding, become `400 INVALID_PATH`. That response does not enter
   global middleware.
3. **Context.** The kernel creates a `RequestContext` with the request, shared
   state, the body limit and, when configured, the request deadline.
4. **Global middleware.** The outer pipeline runs for every request with a
   usable path, including requests that match no route. The route itself is held
   to the request deadline. Global middleware may take one extra second, so it
   still sees a timeout response. A panic or a missed deadline becomes `500` or
   `408`.
5. **Routing.** The trie returns a route, `405` with the allowed methods, an
   automatic `OPTIONS` response of `204`, a fallback, or `404`.
6. **Route middleware.** Group middleware runs from the outermost group inward,
   then route middleware, each in registration order.
7. **Extractors.** Handler arguments run in order. `Valid` deserializes the
   body and runs the validation rules. Body extractors consume the body, so a
   handler uses at most one of them and places it last.
8. **Services.** The first `Inject` creates the request scope. Later resolves in
   that request share the same scoped instances. The scope is dropped with the
   request.
9. **Handler.** The handler returns any type that implements `IntoResponse`, or
   a `GeekError`.
10. **Error handler.** After middleware has finished, every response that
    carries `ErrorInfo` passes through the centralized error handler once. That
    includes handler errors, `404`, `405`, timeouts, panics and `INVALID_PATH`.
    The error handler runs outside the panic boundary.
11. **Response.** Middleware unwinds in reverse order. The transport writes the
    status, headers and body.

```mermaid
flowchart LR
    Request --> Metrics --> RequestId --> Logger --> Group[Group middleware] --> Route[Route middleware] --> Handler
    Handler --> Route
    Route --> Group
    Group --> Logger
    Logger --> RequestId
    RequestId --> Metrics
    Metrics --> Response
```

A path rejected as `INVALID_PATH` skips this middleware chain and goes straight
to the error handler.

## Error flow

Every failure becomes one `GeekError`. The client receives a stable `code`.
Clients should branch on that code, not on `message`.

```mermaid
flowchart TD
    Failure[Framework, extractor, database or handler failure] --> GeekError[GeekError]
    GeekError --> Kind{Status}
    Kind -->|4xx| ClientError[JSON with status, code and message]
    Kind -->|422 with field errors| Validation[JSON plus errors by field]
    Kind -->|5xx| Sanitize[Generic message only]
    Sanitize --> Log[Real message, details and cause go to the logs]
    ClientError --> MiddlewareOut[Middleware sees the response]
    Validation --> MiddlewareOut
    Log --> MiddlewareOut
    MiddlewareOut --> HandlerHook{Error handler registered?}
    HandlerHook -->|Yes| Custom[Application shapes the response]
    HandlerHook -->|No| Response[Default JSON error response]
    Custom --> Response
```

| Failure | Status | Code |
|---|---|---|
| Bad path | `400` | `INVALID_PATH` |
| Path parameter that does not parse | `400` | `INVALID_PATH_PARAMETER` |
| Invalid query string | `400` | `INVALID_QUERY` |
| Malformed JSON | `400` | `INVALID_JSON` |
| Missing or invalid credentials | `401` | `UNAUTHORIZED`, `INVALID_TOKEN`, `TOKEN_EXPIRED`, `TOKEN_REVOKED`, `INVALID_API_KEY` |
| Authenticated but not allowed | `403` | `FORBIDDEN` |
| No route or missing row | `404` | `NOT_FOUND` |
| Wrong method | `405` | `METHOD_NOT_ALLOWED` |
| Handler exceeded `request_timeout` | `408` | `REQUEST_TIMEOUT` |
| Body over the limit | `413` | `PAYLOAD_TOO_LARGE` |
| JSON without a JSON content type | `415` | `UNSUPPORTED_MEDIA_TYPE` |
| JSON with the wrong shape, or validation rules failed | `422` | `VALIDATION_ERROR` |
| Unique or foreign key conflict | `409` | `CONFLICT` |
| Too many requests | `429` | `TOO_MANY_REQUESTS` |
| Database pool timed out or closed | `503` | `DATABASE_UNAVAILABLE` |
| Other database failures | `500` | `DATABASE_ERROR` |
| Service not registered or failing | `500` | `DEPENDENCY_ERROR` |
| Panic or other internal failure | `500` | `INTERNAL_SERVER_ERROR` |

## Dependency flow

A controller asks for services. The container already knows the graph. The
request scope owns services whose lifetime is the request.

```mermaid
flowchart TD
    Controller[Controller or handler] --> Inject[Inject service]
    Inject --> ScopeReady{Request scope exists?}
    ScopeReady -->|No| CreateScope[Create the scope from the container]
    ScopeReady -->|Yes| Known
    CreateScope --> Known{Already created in this scope?}
    Known -->|Yes| Reuse[Return the same instance]
    Known -->|No| Lifetime{Lifetime}
    Lifetime -->|Instance or singleton| App[Application container]
    Lifetime -->|Scoped| Scope[Create once for this request]
    Lifetime -->|Transient| Fresh[Create a new instance]
    App --> Deps[Resolve constructor arguments first]
    Scope --> Deps
    Fresh --> Deps
    Deps --> Missing{Dependency registered?}
    Missing -->|No| Error[500 DEPENDENCY_ERROR]
    Missing -->|Yes| Ready[Service ready for the handler]
```

| Lifetime | Created | Shared |
|---|---|---|
| Instance | By the application, before the container is built | Whole process |
| Singleton | Once, when the container is built at startup | Whole process |
| Scoped | Once per request, on first resolve | That request |
| Transient | Every resolve | Not shared |

A singleton cannot depend on a scoped service. The container rejects that graph
at startup.

## What stays outside the core

- A database driver is not linked unless its feature is enabled.
- Authentication is middleware and extractors. The transport does not keep a
  session.
- Outbound calls to another server are application code or an optional adapter.
- The test client calls the kernel in process. It does not open a TCP socket.

Enabling `mysql` does not pull in mail, search or a job queue.

[rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample) is a
standalone application that follows this split: controllers, services and
repositories, with MySQL, authentication and OpenAPI enabled as features.
