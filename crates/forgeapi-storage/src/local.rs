use std::io;
use std::path::PathBuf;

use forgeapi_core::{Body, BoxFuture, Bytes};
use futures_util::stream;
use http_body_util::BodyExt;
use tokio::fs::{self, File};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Storage, StorageError, StoredFile, random_name, validate_key};

/// How much of a file is read at a time.
const CHUNK: usize = 64 * 1024;

/// Files in a directory of the local disk.
///
/// The key is the path below that directory. A file appears under its key only
/// once it is completely written. The directory must be writable only by the
/// application: a symbolic link placed inside it is followed.
#[derive(Debug, Clone)]
pub struct LocalStorage {
    root: PathBuf,
}

/// Removes an unfinished file, also when the upload is cancelled.
struct Unfinished(Option<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl LocalStorage {
    /// Stores files below `root`, which is created when first needed.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, key: &str) -> Result<PathBuf, StorageError> {
        validate_key(key)?;
        Ok(self.root.join(key))
    }

    async fn write(&self, key: &str, mut content: Body) -> Result<u64, StorageError> {
        let path = self.path(key)?;
        let directory = path.parent().unwrap_or(&self.root);
        fs::create_dir_all(directory).await?;

        // Keys cannot start with a dot, so this collides with no file.
        let temporary = directory.join(format!(".{}.tmp", random_name()));
        // Armed first, in case the upload is abandoned while the file is created.
        let mut unfinished = Unfinished(Some(temporary.clone()));
        let mut file = File::create_new(&temporary).await?;

        let mut size = 0;
        while let Some(frame) = content.frame().await {
            let Ok(data) = frame.map_err(StorageError::Content)?.into_data() else {
                continue;
            };
            file.write_all(&data).await?;
            size += data.len() as u64;
        }
        file.flush().await?;
        file.sync_data().await?;
        drop(file);

        fs::rename(&temporary, &path).await?;
        unfinished.0 = None;
        Ok(size)
    }

    async fn open(&self, key: &str) -> Result<Option<StoredFile>, StorageError> {
        // Windows refuses to open a directory, so look before opening.
        if !self.is_file(key).await? {
            return Ok(None);
        }
        let file = match File::open(self.path(key)?).await {
            Ok(file) => file,
            Err(error) if is_missing(&error) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let size = file.metadata().await?.len();

        // Never more than the size announced, even if the file grows.
        let chunks = stream::try_unfold(file.take(size), |mut file| async move {
            let mut chunk = vec![0; CHUNK];
            let read = file.read(&mut chunk).await?;
            chunk.truncate(read);
            Ok::<_, io::Error>((read > 0).then(|| (Bytes::from(chunk), file)))
        });
        Ok(Some(StoredFile {
            size,
            body: Body::from_stream(chunks),
        }))
    }

    async fn is_file(&self, key: &str) -> Result<bool, StorageError> {
        match fs::metadata(self.path(key)?).await {
            Ok(metadata) => Ok(metadata.is_file()),
            Err(error) if is_missing(&error) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

/// `a/b` does not exist either when `a` is a file.
fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

impl Storage for LocalStorage {
    fn put<'a>(&'a self, key: &'a str, content: Body) -> BoxFuture<'a, Result<u64, StorageError>> {
        Box::pin(self.write(key, content))
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<StoredFile>, StorageError>> {
        Box::pin(self.open(key))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(async move {
            if !self.is_file(key).await? {
                return Ok(false);
            }
            match fs::remove_file(self.path(key)?).await {
                Ok(()) => Ok(true),
                Err(error) if is_missing(&error) => Ok(false),
                Err(error) => Err(error.into()),
            }
        })
    }

    fn exists<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(self.is_file(key))
    }
}
