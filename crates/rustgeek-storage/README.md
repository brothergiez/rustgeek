# rustgeek-storage

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["storage"] }
rustgeek-storage = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

A streaming file storage abstraction for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework, with local disk
and in-memory implementations. Use it through the facade's `storage` feature.
S3, Azure Blob Storage and Google Cloud Storage are in
[`rustgeek-objects`](../rustgeek-objects).
