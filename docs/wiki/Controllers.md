# Dependency injection and controllers

## The container

Services are registered on the application's container. A factory takes the
services it needs as arguments, and the container creates them in the right
order:

```rust
use std::sync::Arc;

app.services()
    .instance_arc::<dyn UserRepository>(Arc::new(PostgresUsers::new(db.clone())))
    .singleton(|users: Arc<dyn UserRepository>| Arc::new(UserService::new(users)))
    .scoped(|()| Arc::new(RequestClock::now()))
    .transient(|clock: Arc<RequestClock>| Arc::new(AuditEntry::new(clock)));
```

| Registration | Lifetime |
|---|---|
| `instance`, `instance_arc` | An existing value, shared by the whole application |
| `singleton` | Created once, at startup |
| `scoped` | One per request, shared within that request |
| `transient` | A new one every time it is resolved |

A singleton cannot depend on a scoped service, because it outlives every
request; the container reports this at startup.

## Resolving services

Handlers ask for a service with `Inject`:

```rust
app.get("/users/:id", |users: Inject<UserService>, Path(id): Path<u64>| async move {
    users.find(id).map(Json)
});
```

Services are shared as `Arc<T>`, so `Inject<UserService>` dereferences to
`UserService`. Background jobs resolve services from the same container with
`ctx.resolve::<T>()`.

## Services that describe their dependencies

Instead of a factory, a type can declare its dependencies with `Injectable`:

```rust
struct UserService {
    users: Arc<dyn UserRepository>,
    mailer: Arc<Mailer>,
}

impl Injectable for UserService {
    type Dependencies = (Arc<dyn UserRepository>, Arc<Mailer>);

    fn inject((users, mailer): Self::Dependencies) -> Self {
        Self { users, mailer }
    }
}

app.services().add::<UserService>(Lifetime::Singleton);
```

`#[derive(Injectable)]` writes this implementation, resolving every field from
the container. Fields marked `#[inject(default)]` use `Default` instead.

```rust
#[derive(Injectable)]
struct UserService {
    users: Arc<dyn UserRepository>,
    mailer: Arc<Mailer>,
}
```

Use `Option<Arc<T>>` for an optional dependency, and `try_register` when
creating a service can fail.

## Startup checks

When the application starts, the container checks that every dependency is
registered, that nothing depends on itself (the full cycle is reported) and that
lifetimes are compatible. A missing service stops the application at startup
rather than failing on the first request.

With `GeekApp::from_config`, the `Config` is registered too, so settings can be
injected.

## Controllers

A controller is a group of routes whose handlers are methods. The container
creates it for each request, so its fields are its services. A concrete
service derived with `Injectable` is registered when the controller is
registered, if nothing has registered it yet. Trait objects, and services a
handler asks for directly, are still registered by hand.

```rust
#[controller("/api/v1/users")]
struct UserController {
    users: Arc<UserService>,
}

#[routes]
impl UserController {
    #[get]
    async fn index(&self) -> Json<Vec<User>> {
        Json(self.users.list())
    }

    #[get("/:id<uint>", name = "users.show")]
    async fn show(&self, Path(id): Path<u64>) -> GeekResult<Json<User>> {
        Ok(Json(self.users.get(id)?))
    }

    #[post(middleware = require_api_key())]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> GeekResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(self.users.create(input)?)))
    }

    #[delete("/:id<uint>")]
    async fn destroy(&self, Path(id): Path<u64>) -> GeekResult<StatusCode> {
        self.users.delete(id)?;
        Ok(StatusCode::NO_CONTENT)
    }
}

app.controller::<UserController>();
```

- A method without a path, such as `#[get]`, is mounted at the controller's
  prefix; a path is appended to it.
- Methods take `&self`, or `self: Arc<Self>` when they need to move the
  controller into the future.
- `#[controller(.., middleware = expr)]` adds middleware to every route.
- Route attributes accept `name = ".."` and `middleware = expr`.
- Parameters after `&self` are the same extractors as in any handler.

Without the macros, implement `Injectable` and the `Controller` trait by hand;
the [README](../../README.md#controllers) shows the same controller both ways.

## Layers

A generated project separates responsibilities:

```mermaid
flowchart TD
    Controller["Controller: HTTP, extraction, validation, status codes"]
    Service["Service: business rules and domain errors"]
    Repository["Repository: data access behind a trait"]

    Controller --> Service --> Repository
```

Controllers stay thin: they validate, call one service method and choose the
status code. Services hold the rules and return domain errors that convert into
`GeekError`. Repositories are traits, which lets tests replace the database with
an in-memory implementation. The [`layered-api`](../../examples/layered-api)
example is built this way.
