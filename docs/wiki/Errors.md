# Errors

## One error type

Every failure, whether it comes from the framework, an extractor, a database or
your code, is a `GeekError`. Handlers return `GeekResult<T>`, which is
`Result<T, GeekError>`, so `?` works everywhere. How an error moves from the
handler to the client is in [Design philosophy](Design-Philosophy.md).

```rust
GeekError::bad_request("The amount must be positive");
GeekError::unauthorized("Log in first");
GeekError::forbidden("You cannot delete this post");
GeekError::not_found("User 42 does not exist");
GeekError::conflict("The email is already registered");
GeekError::validation("Request validation failed").with_details(field_errors);
GeekError::internal("cache poisoned");          // 500
GeekError::from_error(io_error);                // 500 that keeps the cause for the logs
GeekError::new(StatusCode::IM_A_TEAPOT, "TEAPOT", "Short and stout");
```

## The JSON format

```json
{
  "status": 422,
  "code": "VALIDATION_ERROR",
  "message": "Request validation failed",
  "errors": {
    "email": ["Invalid email format"],
    "password": ["Must contain at least 8 characters"]
  }
}
```

`errors` is present only when the error has details, such as validation
failures. Clients should branch on `code`, which is stable, rather than on
`message`.

**Server errors are sanitized.** For any `5xx` status, the client only receives
the generic status text; the real message, details and cause are written to the
logs. A handler panic is caught and becomes `500 Internal Server Error`.

## Errors the framework returns

| Situation | Status | Code |
|---|---|---|
| Malformed JSON | `400` | `INVALID_JSON` |
| Path parameter that does not parse | `400` | `INVALID_PATH_PARAMETER` |
| Invalid query string | `400` | `INVALID_QUERY` |
| Path with `.`, `..` or broken encoding | `400` | `INVALID_PATH` |
| Unknown route | `404` | `NOT_FOUND` |
| Wrong method | `405` | `METHOD_NOT_ALLOWED` |
| Handler took longer than `request_timeout` | `408` | `REQUEST_TIMEOUT` |
| Body over the limit | `413` | `PAYLOAD_TOO_LARGE` |
| JSON body without a JSON content type | `415` | `UNSUPPORTED_MEDIA_TYPE` |
| JSON with the wrong shape | `422` | `VALIDATION_ERROR` |
| Validation rules failed | `422` | `VALIDATION_ERROR` |
| Missing or invalid credentials | `401` | `UNAUTHORIZED`, `INVALID_TOKEN`, `TOKEN_EXPIRED`, `TOKEN_REVOKED`, `INVALID_API_KEY` |
| Missing role or permission | `403` | `FORBIDDEN` |
| Too many requests | `429` | `TOO_MANY_REQUESTS` |
| Row not found | `404` | `NOT_FOUND` |
| Unique or foreign key violation | `409` | `CONFLICT` |
| Database pool timed out or closed | `503` | `DATABASE_UNAVAILABLE` |
| Other database failures | `500` | `DATABASE_ERROR` |
| Service not registered or failing | `500` | `DEPENDENCY_ERROR` |
| Panic or internal failure | `500` | `INTERNAL_SERVER_ERROR` |

## Your own error types

Implement `From<YourError> for GeekError`, and `?` converts them:

```rust
enum OrderError {
    NotFound(u64),
    AlreadyPaid,
}

impl From<OrderError> for GeekError {
    fn from(error: OrderError) -> Self {
        match error {
            OrderError::NotFound(id) => GeekError::not_found(format!("Order {id} not found")),
            OrderError::AlreadyPaid => GeekError::conflict("The order is already paid"),
        }
    }
}

async fn pay(Path(id): Path<u64>, Inject(orders): Inject<OrderService>) -> GeekResult<Json<Order>> {
    Ok(Json(orders.pay(id).await?)) // OrderError becomes the right status
}
```

Keep internal details out of `4xx` messages too: they are sent to the client.

## Centralized error handling

`app.error_handler` runs for every error response, after all middleware: errors
from handlers, extractors and middleware, and the `404`, `405`, timeout and panic
responses. Use it to report errors or to change the error format:

```rust
app.error_handler(|error: ErrorResponse| {
    let body = json!({
        "status": error.status().as_u16(),
        "code": error.code(),
        "message": error.message(), // already sanitized for 5xx
        "errors": error.details(),
        "path": error.path(),
        "request_id": error.request_id(),
    });
    error.render(Json(body)) // keeps the status and headers
});
```

The handler can also return the `ErrorResponse` unchanged after inspecting it,
for example to send `5xx` errors to a monitoring service.

Middleware can see the error behind a response in the `ErrorInfo` extension of
the response.
