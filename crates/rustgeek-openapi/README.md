# rustgeek-openapi

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["openapi"] }
rustgeek-openapi = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

OpenAPI 3.1 generation for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework: JSON Schema from Rust types, per-route documentation and a Swagger UI
page. Use it through the facade's `openapi` feature.
