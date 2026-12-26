# Uploads and file storage

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["multipart", "storage"] }
rustgeek-multipart = "=1.2.1"
rustgeek-storage = "=1.2.0"
```

## Receiving an upload

`Multipart` reads a `multipart/form-data` request one field at a time. Files are
streamed, not held in memory.

```rust
use rustgeek::middleware::BodyLimit;
use rustgeek::storage::{LocalStorage, Storage, unique_key};

async fn upload(State(storage): State<LocalStorage>, mut form: Multipart) -> GeekResult<String> {
    while let Some(field) = form.next_field().await? {
        match field.name() {
            Some("avatar") => {
                let name = field.safe_file_name().unwrap_or_default();
                let key = format!("avatars/{}", unique_key(&name));
                storage.put(&key, field.into_body()).await?;
                return Ok(key);
            }
            _ => {
                let value = field.text().await?; // a plain form field
                // …
            }
        }
    }
    Err(GeekError::bad_request("No avatar"))
}

app.state(LocalStorage::new("storage"));
// Larger uploads than the default 2 MiB, for this route only.
app.post("/avatar", upload).middleware(BodyLimit::new(10 * 1024 * 1024));
```

```bash
curl -F avatar=@photo.png http://127.0.0.1:3000/avatar
```

## File names and keys

- **Never build a storage key from the client's file name.** A client can send
  `../../etc/passwd`. `unique_key` makes a random key that keeps the extension.
- `safe_file_name()` returns the file name without directories, or `None` when
  it is not safe to use.
- Keys that would leave the storage (`..`, absolute paths, hidden files) are
  rejected by the storage itself.

## Serving files

`storage.get(key)` returns `None` or a `StoredFile` with its `size` and a
streaming `body`. `StoredFile` can be returned from a handler:

```rust
async fn download(State(storage): State<LocalStorage>, Path(key): Path<String>) -> GeekResult<StoredFile> {
    storage
        .get(&format!("avatars/{key}"))
        .await?
        .ok_or_else(|| GeekError::not_found("No such file"))
}
```

`storage.delete(key)` and `storage.exists(key)` complete the interface.

## Storage backends

| Backend | Use |
|---|---|
| `LocalStorage::new(directory)` | Files on disk; a failed or cancelled upload leaves no partial file |
| `MemoryStorage::new()` | Tests |
| `S3Storage` (`s3` feature) | Amazon S3, MinIO, DigitalOcean Spaces, Aliyun OSS and other S3-compatible stores |
| `AzureStorage` (`azure` feature) | Azure Blob Storage |
| `GcsStorage` (`gcs` feature) | Google Cloud Storage |
| Your own `Storage` implementation | Any other store |

```toml
rustgeek = { version = "=1.2.4", features = ["multipart", "s3"] }
rustgeek-multipart = "=1.2.1"
rustgeek-storage = "=1.2.0"
rustgeek-objects = "=1.2.1"
```

```rust
use rustgeek::storage::{S3Storage, Storage};

// Path-style requests. Use this for MinIO, Spaces and OSS as well as a
// custom S3 endpoint.
let storage = S3Storage::compatible(
    "https://sgp1.digitaloceanspaces.com",
    "uploads",
    "sgp1",
    access_key,
    secret_key,
)?;
app.state(storage);
```

`S3Storage::aws(bucket, region)` uses the AWS credential chain.
`AzureStorage::azure(account, key, container)` and `GcsStorage::gcs(bucket)`
connect to the cloud services. An upload to these stores is buffered before it
is sent; a download streams.

The media example keeps its files outside the shared temporary directory, where
other users of the machine could prepare links. Do the same in production, and
give the process write access only to that directory.

## Large uploads

- Raise the body limit only on the upload routes, with `BodyLimit`.
- Consider a `RateLimit` on upload routes.
- Process uploads in a [background job](Jobs.md) instead of in the request, as
  the [`media-api`](../../examples/media-api) example does.
