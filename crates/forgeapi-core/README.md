# forgeapi-core

Core primitives of the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

- `Body`: the request/response body (buffered or streaming).
- `IntoResponse`: conversion of handler return values into HTTP responses.
- `AppState`: typed, immutable, shared application state.
- `Service`: the contract between the HTTP transport and the application kernel.
- `PathParams`: decoded route parameters.
- `ErrorInfo` and `MatchedRoute`: response extensions describing the error and the
  route behind a response.
- Lifecycle utilities such as `shutdown_signal` and panic isolation.

The core does not depend on any optional framework module (database, auth, cache...).
Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
