//! A file API showing caching, background jobs, scheduling, server-sent events,
//! WebSockets, uploads and file storage.
//!
//! ```text
//! src/
//! ├── library.rs  files, the processing job and cache invalidation
//! ├── routes.rs   HTTP layer
//! └── main.rs     wiring of the server, the worker and the scheduler
//! ```
//!
//! It needs no services: the queue and the cache live in memory, and files in
//! `./media-data`, or `DATA_DIR`. Set `REDIS_URL` to keep the queue and the cache
//! in Redis, and `ADDR` to listen elsewhere than `127.0.0.1:3000`.
//!
//! It has no accounts: anyone reaching it can read and delete every file. Limit
//! it to your machine, or add authentication as the `authentication` example
//! does.
//!
//! ```bash
//! cargo run -p media-api
//!
//! # In another terminal, watch files being processed.
//! curl -N http://127.0.0.1:3000/events
//!
//! curl -F file=@Cargo.toml http://127.0.0.1:3000/files
//! curl -i http://127.0.0.1:3000/files
//! curl http://127.0.0.1:3000/files/1
//! curl -X DELETE http://127.0.0.1:3000/files/1
//! ```

mod library;
mod routes;

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rustgeek::cache::Cache;
use rustgeek::jobs::{Queue, Scheduler, Worker};
use rustgeek::lifecycle::shutdown_signal;
use rustgeek::middleware::{BodyLimit, Logger, RateLimit, RequestIdMiddleware};
use rustgeek::prelude::*;
use rustgeek::redis::Redis;
use rustgeek::storage::{LocalStorage, Storage};

use crate::library::{Library, ProcessFile};

/// The largest upload, above the default body limit of 2 MiB.
const UPLOAD_LIMIT: usize = 20 * 1024 * 1024;

/// The server, the worker and the scheduler sharing one set of services.
struct Application {
    service: ForgeApp,
    queue: Queue,
    library: Arc<Library>,
}

fn build(storage: Arc<dyn Storage>, queue: Queue, cache: Cache) -> Application {
    let library = Arc::new(Library::new(storage, cache));
    let mut app = ForgeApp::new();

    let shared = library.clone();
    app.services()
        .instance(queue.clone())
        .singleton(move |()| shared.clone());

    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new());

    let pages = library.pages.clone();
    app.group("/files", |files| {
        files
            .middleware(pages)
            .middleware(BodyLimit::new(UPLOAD_LIMIT));
        files
            .post("/", routes::upload)
            .middleware(RateLimit::per_minute(30));
        files.get("/", routes::list);
        files.get("/:id", routes::download);
        files.delete("/:id", routes::delete);
    });
    app.get("/events", routes::events);
    app.get("/ws", routes::live);

    Application {
        service: app,
        queue,
        library,
    }
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    rustgeek::logging::init(&Default::default())?;

    let (queue, cache) = match std::env::var("REDIS_URL") {
        Ok(url) => {
            let redis = Redis::connect(&url)
                .await
                .map_err(|error| ForgeError::internal("cannot reach Redis").with_source(error))?;
            (redis.queue(), redis.cache())
        }
        Err(_) => (Queue::memory(), Cache::memory()),
    };
    // Not the shared temporary directory, where others could prepare it.
    let directory = std::env::var_os("DATA_DIR").unwrap_or_else(|| "media-data".into());
    let storage = Arc::new(LocalStorage::new(directory));
    let Application {
        service,
        queue,
        library,
    } = build(storage, queue, cache.clone());

    let service = service.try_into_service()?;
    let worker = Worker::new(queue)
        .services(service.container())
        .register::<ProcessFile>();
    // With Redis, only one of several instances runs each occurrence.
    let scheduler = Scheduler::new().single_instance(cache).every(
        "expire-files",
        Duration::from_secs(60 * 60),
        move || {
            let library = library.clone();
            async move {
                let removed = library.expire(SystemTime::now()).await?;
                tracing::info!(removed, "expired files");
                Ok(())
            }
        },
    );

    let address = std::env::var("ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let server = rustgeek::server::Server::bind(address, Default::default())
        .await
        .map_err(|error| ForgeError::internal("cannot listen").with_source(error))?;
    let (served, (), ()) = tokio::join!(
        server.serve(service),
        worker.run(shutdown_signal()),
        scheduler.run(shutdown_signal()),
    );
    served.map_err(|error| ForgeError::internal("server failed").with_source(error))
}

#[cfg(test)]
mod tests {
    use rustgeek::serde_json::Value;
    use rustgeek::storage::MemoryStorage;

    use super::*;

    const BOUNDARY: &str = "boundary";

    fn upload(name: &str, content: &str) -> Request {
        let body = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
             filename=\"{name}\"\r\n\r\n{content}\r\n--{BOUNDARY}--\r\n"
        );
        Request::builder()
            .method(Method::POST)
            .uri("/files")
            .header(
                "content-type",
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))
            .unwrap()
    }

    fn request(method: Method, uri: &str) -> Request {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    }

    async fn json(response: Response) -> Value {
        let body = response.into_body().collect().await.unwrap();
        rustgeek::serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn uploads_processes_and_serves_files() {
        let application = build(
            Arc::new(MemoryStorage::new()),
            Queue::memory(),
            Cache::memory(),
        );
        let library = application.library.clone();
        let mut updates = library.updates.subscribe();
        let service = application.service.into_service();
        let worker = Worker::new(application.queue)
            .services(service.container())
            .register::<ProcessFile>();

        let response = service.handle(upload("../notes.txt", "hello")).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let uploaded = json(response).await;
        assert_eq!(uploaded[0]["name"], "notes.txt");
        assert_eq!(uploaded[0]["size"], 5);

        let before = json(service.handle(request(Method::GET, "/files")).await).await;
        assert_eq!(before[0]["checksum"], Value::Null);
        assert_eq!(worker.run_until_empty().await.unwrap(), 1);
        // The job invalidated the cached list.
        let after = json(service.handle(request(Method::GET, "/files")).await).await;
        assert_eq!(after[0]["checksum"], "a430d84680aabd0b");
        assert!(updates.try_recv().unwrap().checksum.is_some());

        let response = service.handle(request(Method::GET, "/files/1")).await;
        assert_eq!(response.headers()["content-disposition"], "attachment");
        assert_eq!(response.into_body().collect().await.unwrap(), "hello");

        let tomorrow = SystemTime::now() + Duration::from_secs(25 * 60 * 60);
        assert_eq!(library.expire(tomorrow).await.unwrap(), 1);
        let response = service.handle(request(Method::GET, "/files/1")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
