# GraphQL

Apollo Client uses this endpoint for queries, mutations and subscriptions.

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["graphql"] }
rustgeek-graphql = "=1.2.2"
async-graphql = { version = "=7.2.1", default-features = false }
```

The application `Cargo.toml` declares each of those versions. The schema comes
from `async-graphql` 7.2.1.

```rust
use std::sync::Arc;

use async_graphql::{Context, EmptySubscription, Object, Schema};
use rustgeek::prelude::*;

struct Query;

#[Object]
impl Query {
    async fn hello(&self) -> &str {
        "hello"
    }

    async fn greeting(&self, ctx: &Context<'_>) -> async_graphql::Result<String> {
        let scope = ctx.data::<rustgeek::di::Scope>()?;
        let greeter = scope.resolve::<Greeter>().map_err(|error| error.to_string())?;
        Ok(greeter.text().to_owned())
    }
}

struct Greeter;

impl Greeter {
    fn text(&self) -> &'static str {
        "hello"
    }
}

let schema = Schema::new(Query, async_graphql::EmptyMutation, EmptySubscription);
let mut app = GeekApp::new();
app.services().singleton(|()| Arc::new(Greeter));
app.graphql("/graphql", schema);
```

## HTTP

`POST /graphql` takes a JSON body:

```json
{ "query": "{ hello }", "variables": {}, "operationName": null }
```

A JSON array runs a batch. `application/graphql` sends the query as the body.

`GET /graphql?query={hello}` runs a query. Mutations on `GET` return `405`.
`GET /graphql?sdl` returns the schema.

A successful operation returns HTTP 200 even when the body contains `errors`.
A body that is not GraphQL returns 400.

Cross-site posts need `content-type: application/json`, or the header
`apollo-require-preflight` or `x-apollo-operation-name`.

A browser that opens the path and asks for HTML gets a small playground.
The page sets a content security policy for its own style, script, and
same-origin request, so `SecurityHeaders` leaves that page usable.
Turn it off on a public server:

```rust
app.graphql("/graphql", rustgeek::graphql::GraphQl::new(schema).playground(false));
```

## Subscriptions

The same path accepts a WebSocket. Apollo Client uses
`graphql-transport-ws`. Older clients use `graphql-ws`.

```rust
use async_graphql::{Subscription, futures_util::Stream};

struct SubscriptionRoot;

#[Subscription]
impl SubscriptionRoot {
    async fn ticks(&self) -> impl Stream<Item = i32> {
        async_graphql::futures_util::stream::iter(1..=3)
    }
}
```

The handshake headers are in the GraphQL context as `HeaderMap`. The
`connection_init` payload is `rustgeek::graphql::ConnectionParams`.

By default a browser may connect only from the same host. Allow another front
end with `GraphQl::allow_origins`.

## Context

Each request gets a `rustgeek::di::Scope`, so resolvers can use request-scoped
services. A subscription keeps one scope for the life of the connection.
