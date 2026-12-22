# forgeapi-di

A typed dependency injection container for the
[ForgeApi](https://github.com/brothergiez/forge-api) framework.

```rust,ignore
use std::sync::Arc;
use forgeapi_di::Container;

let mut builder = Container::builder();
builder
    .singleton(|()| Arc::new(PostgresUsers::new()) as Arc<dyn UserRepository>)
    .singleton(|users: Arc<dyn UserRepository>| Arc::new(UserService::new(users)))
    .scoped(|service: Arc<UserService>| Arc::new(AuditLog::new(service)));

let container = builder.build()?; // validates the dependency graph
let users = container.resolve::<UserService>()?;
let audit = container.scope().resolve::<AuditLog>()?;
```

- Singleton, transient and request-scoped lifetimes.
- Constructor injection through factory arguments or the `Injectable` trait.
- Startup validation of missing dependencies, circular dependencies and singletons
  that capture request-scoped services.

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
