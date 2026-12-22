# forgeapi-controller

Handler abstraction and typed extractors for the
[ForgeApi](https://github.com/brothergiez/forge-api) framework.

Any `async fn` whose arguments implement `FromContext` and whose return type implements
`IntoResponse` is a handler:

```rust,ignore
async fn show(Path(id): Path<u64>, State(db): State<Database>) -> ForgeResult<Json<User>> {
    db.find(id).await.map(Json)
}
```

Built-in extractors: `Path`, `Query`, `Json`, `State`, `Extension`, `HeaderMap`,
`Method`, `Uri`, `Version`, `PathParams`, `Bytes`, `String`, `Body`, plus `Option<T>`
and `Result<T, ForgeError>` wrappers.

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
    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<User>> {
        Ok(Json(self.users.find(id)?))
    }

    async fn store(self: Arc<Self>, Valid(Json(input)): Valid<Json<NewUser>>) -> ForgeResult<Json<User>> {
        Ok(Json(self.users.create(input)?))
    }
}
```

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
