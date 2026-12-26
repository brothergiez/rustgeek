# rustgeek-graphql

GraphQL for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.
Apollo Client talks to the same endpoint: queries and mutations over HTTP,
subscriptions over WebSocket.

Schema macros expand to `async-graphql` 7.2.1. Depend on that crate with
default features off.

```rust,ignore
use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use rustgeek_graphql::GraphQl;

struct Query;

#[Object]
impl Query {
    async fn hello(&self) -> &str {
        "hello"
    }
}

let schema = Schema::new(Query, EmptyMutation, EmptySubscription);
let endpoint = GraphQl::new(schema);
```

`POST` accepts a JSON body, including a batch. `GET` accepts `query`,
`variables` and `operationName`. `GET ?sdl` returns the schema. A browser that
asks for HTML gets a small playground. That page sets its own content security
policy.

Subscriptions speak `graphql-transport-ws` and the legacy `graphql-ws`
protocol. Resolvers read services from the request scope and headers from the
GraphQL context.

The facade feature is `graphql`.
