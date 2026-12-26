# rustgeek-objects

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["s3"] }
rustgeek-storage = "=1.2.0"
rustgeek-objects = "=1.2.1"
```

Use feature `azure` or `gcs` instead of `s3` for those stores. The crate pins stay the same.

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Object storage for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. Each backend implements [`Storage`](https://docs.rs/rustgeek-storage):

| Feature | Type | Stores |
|---|---|---|
| `s3` | `S3Storage` | Amazon S3, MinIO, DigitalOcean Spaces, Aliyun OSS, and other S3-compatible services |
| `azure` | `AzureStorage` | Azure Blob Storage |
| `gcs` | `GcsStorage` | Google Cloud Storage |

```rust,ignore
let storage = S3Storage::compatible(
    "http://127.0.0.1:9000",
    "uploads",
    "us-east-1",
    "minio",
    "minio-secret",
)?;
storage.put("avatars/42.png", body).await?;
```

The facade features `s3`, `azure` and `gcs` enable the matching backend and
`storage`.

The integration tests run when their variables are set; otherwise they are
skipped. `scripts/object-test-servers.sh` starts MinIO, Azurite and a GCS
emulator and creates the test bucket:

```sh
eval "$(scripts/object-test-servers.sh)"
cargo test -p rustgeek-objects --all-features
scripts/object-test-servers.sh stop
```
