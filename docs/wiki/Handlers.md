# Handlers, extractors and responses

## Handlers

A handler is an `async fn` (or a closure returning a future) whose arguments are
extractors and whose return value can become a response. A handler can take up
to twelve extractors.

```rust
async fn health() -> &'static str {
    "OK"
}

async fn greet(Path(name): Path<String>, Query(options): Query<Options>) -> String {
    format!("Hello, {name}")
}
```

Extractors run in the order of the arguments. Extractors that read the body
(`Json`, `String`, `Bytes`, `Body`, `Multipart`) consume it, so a handler uses at
most one of them and places it last.

## Extractors

| Extractor | Gives you | Fails with |
|---|---|---|
| `Path<T>` | Path parameters as a scalar, tuple or struct | `400 INVALID_PATH_PARAMETER` |
| `Query<T>` | The query string, deserialized into `T` | `400 INVALID_QUERY` |
| `Json<T>` | A JSON body deserialized into `T` | `415`, `413`, `400`, `422` |
| `Valid<E>` | `Json`, `Query` or `Path`, then runs its validation rules | `422 VALIDATION_ERROR` |
| `State<T>` | Application state registered with `app.state(..)` | `500` when not registered |
| `Inject<T>` | A service from the container | `500 DEPENDENCY_ERROR` |
| `Extension<T>` | A value that middleware stored for this request | `500` when missing |
| `String`, `Bytes`, `Body` | The raw body | `413`, `400` |
| `Multipart` | A streaming multipart form (`multipart` feature) | `400`, `413`, `415` |
| `HeaderMap`, `Method`, `Uri`, `Version`, `PathParams` | Request metadata | never |
| `RequestId` | The id set by `RequestIdMiddleware` | `500` when the middleware is missing |
| `Identity` | The authenticated user (`auth` feature) | `401` when not authenticated |
| `Option<T>` | Any extractor, `None` when it fails | never |
| `Result<T, GeekError>` | Any extractor, with its error | never |

```rust
#[derive(Deserialize)]
struct Paging {
    page: Option<u32>,
}

async fn list_posts(
    State(db): State<Database>,
    Path(user_id): Path<u64>,
    Query(paging): Query<Paging>,
) -> GeekResult<Json<Vec<Post>>> {
    db.posts_of(user_id, paging.page.unwrap_or(1)).await.map(Json)
}

// Several path parameters: /orgs/:org/users/:id
async fn member(Path((org, id)): Path<(String, u64)>) -> String {
    format!("{org}/{id}")
}
```

`Json` requires a JSON content type (`application/json` or a `+json` type) and
rejects bodies over the limit before parsing them.

## Custom extractors

Implement `FromContext` for your own type:

```rust
struct ApiKey(String);

impl FromContext for ApiKey {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.header("x-api-key")
            .map(|key| ApiKey(key.to_owned()))
            .ok_or_else(|| GeekError::unauthorized("Missing API key"))
    }
}

async fn report(ApiKey(key): ApiKey) -> String {
    format!("key of {} characters", key.len())
}
```

## Responses

| Return type | Response |
|---|---|
| `&'static str`, `String` | `200`, `text/plain; charset=utf-8` |
| `Html<T>` | `200`, `text/html; charset=utf-8` |
| `Json<T>` | `200`, `application/json` |
| `Bytes`, `Vec<u8>` | `200`, `application/octet-stream` |
| `Body::from_stream(..)` | Streamed with chunked encoding |
| `StatusCode` | That status, empty body |
| `(StatusCode, R)` | `R` with another status |
| `(HeaderMap, R)`, `(StatusCode, HeaderMap, R)` | `R` with extra headers |
| `Result<T, E>` | `T` or `E`, both converted to responses |
| `GeekError` | The JSON error document, see [Errors](Errors.md) |
| `Response` | Used as it is |

```rust
async fn create_user(Valid(Json(input)): Valid<Json<NewUser>>) -> GeekResult<(StatusCode, Json<User>)> {
    let user = users::create(input).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn download() -> (HeaderMap, Vec<u8>) {
    let mut headers = HeaderMap::new();
    headers.insert("content-disposition", "attachment; filename=\"report.csv\"".parse().unwrap());
    (headers, b"a,b\n1,2\n".to_vec())
}
```

## Application state

State registered with `app.state(..)` is shared by every request and read with
`State<T>`. It is read-only; for data that changes, use interior mutability such
as atomics, a lock, or a connection pool.

```rust
struct AppConfig {
    greeting: String,
}

app.state(AppConfig { greeting: "Hi".into() });

app.get("/greet", |State(config): State<AppConfig>| async move {
    config.greeting.clone()
});
```

State is identified by its type, so each type can be registered once. Services
that need construction or lifetimes belong in the
[container](Controllers.md) instead.

## Request context

Inside middleware and custom extractors, `RequestContext` gives access to the
request: `ctx.header(name)`, the method, URI and path parameters, and
`ctx.extensions_mut()` to store values for later middleware and handlers, which
read them with `Extension<T>`.
