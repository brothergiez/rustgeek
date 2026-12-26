# rustgeek-macros

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-macros = "=1.2.0"
```

The default `macros` feature pulls this crate in. The macros expand to `::rustgeek`, so use them through the facade.

See [Install each crate](../../docs/wiki/Install.md).

Procedural macros for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. They generate code that refers to `::rustgeek`, so use them through
the facade crate (feature `macros`, on by default).

- `#[derive(Validate)]`: request validation rules as field attributes.
- `#[derive(Injectable)]`: constructor injection for services.
- `#[derive(ApiSchema)]`: JSON Schema for OpenAPI documents (feature `openapi`).
- `#[controller]` and `#[routes]`: controllers with `#[get]`, `#[post]` and the
  other method attributes.
