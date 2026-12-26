# rustgeek-controller

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-controller = "=1.2.1"
```

See [Install each crate](../../docs/wiki/Install.md).

Handler abstraction and typed extractors for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework.

Any `async fn` whose arguments implement `FromContext` and whose return type implements
`IntoResponse` is a handler:

```rust,ignore
async fn show(Path(id): Path<u64>, State(db): State<Database>) -> GeekResult<Json<User>> {
    db.find(id).await.map(Json)
}
```

Built-in extractors: `Path`, `Query`, `Json`, `State`, `Extension`, `HeaderMap`,
`Method`, `Uri`, `Version`, `PathParams`, `Bytes`, `String`, `Body`, plus `Option<T>`
and `Result<T, GeekError>` wrappers.

Application-layer extractors:

- `Valid<E>` runs `Json`, `Query` or `Path` extraction, then the payload's
  `Validate` rules, answering `422` with per-field errors.
- `Inject<T>` resolves a service from the dependency injection container, sharing
  request-scoped services across the request.

Controllers group routes under a prefix and are constructed per request by the
container:

```rust,ignore
impl Controller for UserController {
    const PREFIX: &'static str = "/users";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.get("/:id", Self::show).name("users.show");
        routes.post("/", Self::store).middleware(require_api_key());
    }
}

impl UserController {
    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> GeekResult<Json<User>> {
        Ok(Json(self.users.find(id)?))
    }

    async fn store(self: Arc<Self>, Valid(Json(input)): Valid<Json<NewUser>>) -> GeekResult<Json<User>> {
        Ok(Json(self.users.create(input)?))
    }
}
```

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
