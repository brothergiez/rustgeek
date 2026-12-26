# rustgeek-di

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-di = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

A typed dependency injection container for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework.

```rust,ignore
use std::sync::Arc;
use rustgeek_di::Container;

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

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
