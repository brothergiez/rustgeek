//! The files of the application and what happens to them in the background.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use rustgeek::cache::{Cache, CacheResponses};
use rustgeek::jobs::{BoxError, Job, JobContext};
use rustgeek::prelude::*;
use rustgeek::storage::Storage;
use tokio::sync::broadcast;

/// How long uploaded files are kept.
const RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

/// The most files kept at once, which bounds the disk used.
const MAX_FILES: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub struct FileInfo {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// Filled in by the background job.
    pub checksum: Option<String>,
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    pub uploaded: SystemTime,
}

pub struct Library {
    pub storage: Arc<dyn Storage>,
    /// Cached responses, forgotten when a file changes.
    pub pages: CacheResponses,
    /// Changes, for the live endpoints.
    pub updates: broadcast::Sender<FileInfo>,
    files: Mutex<BTreeMap<u64, FileInfo>>,
    ids: AtomicU64,
}

impl Library {
    pub fn new(storage: Arc<dyn Storage>, cache: Cache) -> Self {
        Self {
            storage,
            pages: CacheResponses::new(cache, Duration::from_secs(30)),
            updates: broadcast::channel(64).0,
            files: Mutex::default(),
            ids: AtomicU64::new(1),
        }
    }

    fn files(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, FileInfo>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_full(&self) -> bool {
        self.files().len() >= MAX_FILES
    }

    pub fn list(&self) -> Vec<FileInfo> {
        self.files().values().cloned().collect()
    }

    pub fn find(&self, id: u64) -> ForgeResult<FileInfo> {
        self.files()
            .get(&id)
            .cloned()
            .ok_or_else(|| ForgeError::not_found(format!("File {id} not found")))
    }

    /// Records a stored file.
    pub async fn add(&self, name: String, key: String, size: u64) -> FileInfo {
        let file = FileInfo {
            id: self.ids.fetch_add(1, Ordering::SeqCst),
            name,
            size,
            checksum: None,
            key,
            uploaded: SystemTime::now(),
        };
        self.files().insert(file.id, file.clone());
        self.changed().await;
        file
    }

    pub async fn remove(&self, id: u64) -> ForgeResult<()> {
        let file = self.find(id)?;
        self.storage.delete(&file.key).await?;
        self.files().remove(&id);
        self.changed().await;
        Ok(())
    }

    /// Removes the files older than [`RETENTION`].
    pub async fn expire(&self, now: SystemTime) -> ForgeResult<usize> {
        let expired: Vec<u64> = self
            .list()
            .into_iter()
            .filter(|file| {
                now.duration_since(file.uploaded)
                    .is_ok_and(|age| age > RETENTION)
            })
            .map(|file| file.id)
            .collect();
        for id in &expired {
            self.remove(*id).await?;
        }
        Ok(expired.len())
    }

    async fn changed(&self) {
        if let Err(error) = self.pages.invalidate("/files").await {
            tracing::warn!(%error, "cannot invalidate cached responses");
        }
    }
}

/// Reads an uploaded file and records its checksum.
#[derive(Serialize, Deserialize)]
pub struct ProcessFile {
    pub id: u64,
}

impl Job for ProcessFile {
    const NAME: &'static str = "process_file";

    async fn handle(self, ctx: JobContext) -> Result<(), BoxError> {
        let library = ctx.resolve::<Library>()?;
        // Deleted before its turn came.
        let Ok(mut file) = library.find(self.id) else {
            return Ok(());
        };
        let Some(stored) = library.storage.get(&file.key).await? else {
            return Ok(());
        };
        let content = stored.body.collect().await?;
        // FNV-1a: enough to show that two uploads are the same.
        let hash = content
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
            });
        file.checksum = Some(format!("{hash:016x}"));

        library.files().entry(self.id).and_modify(|entry| {
            entry.checksum.clone_from(&file.checksum);
        });
        library.changed().await;
        // Nobody may be listening.
        let _ = library.updates.send(file);
        Ok(())
    }
}
