# rustgeek-multipart

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["multipart"] }
rustgeek-multipart = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Streaming `multipart/form-data` uploads for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework. Use it through
the facade's `multipart` feature.
