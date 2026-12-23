//! The HTTP layer.

use forgeapi::jobs::Queue;
use forgeapi::prelude::*;
use forgeapi::realtime::{Event, channel};
use forgeapi::storage::unique_key;

use crate::library::{FileInfo, Library, ProcessFile};

/// Stores every `file` part, and queues it for processing.
pub async fn upload(
    Inject(library): Inject<Library>,
    Inject(queue): Inject<Queue>,
    mut form: Multipart,
) -> ForgeResult<(StatusCode, Json<Vec<FileInfo>>)> {
    let mut uploaded = Vec::new();
    while let Some(field) = form.next_field().await? {
        if field.name() != Some("file") {
            continue;
        }
        if library.is_full() {
            return Err(ForgeError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                "STORAGE_FULL",
                "No room for more files; delete some first",
            ));
        }
        let name = field
            .safe_file_name()
            .ok_or_else(|| ForgeError::bad_request("The file has no usable name"))?;
        // Stored under a random key, never under the client's name.
        let key = unique_key(&name);
        let size = library.storage.put(&key, field.into_body()).await?;
        let file = library.add(name, key, size).await;
        queue.dispatch(&ProcessFile { id: file.id }).await?;
        uploaded.push(file);
    }
    if uploaded.is_empty() {
        return Err(ForgeError::bad_request("Send at least one `file` part"));
    }
    Ok((StatusCode::ACCEPTED, Json(uploaded)))
}

pub async fn list(Inject(library): Inject<Library>) -> Json<Vec<FileInfo>> {
    Json(library.list())
}

pub async fn download(
    Inject(library): Inject<Library>,
    Path(id): Path<u64>,
) -> ForgeResult<Response> {
    let file = library.find(id)?;
    let stored = library
        .storage
        .get(&file.key)
        .await?
        .ok_or_else(|| ForgeError::not_found(format!("File {id} has no content")))?;
    Ok(stored.into_response())
}

pub async fn delete(
    Inject(library): Inject<Library>,
    Path(id): Path<u64>,
) -> ForgeResult<StatusCode> {
    library.remove(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Processed files as server-sent events.
pub async fn events(Inject(library): Inject<Library>) -> impl IntoResponse {
    let mut updates = library.updates.subscribe();
    let (sender, stream) = channel(16);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = sender.closed() => break,
                update = updates.recv() => {
                    // A client too far behind is cut off, and reconnects.
                    let Ok(file) = update else { break };
                    let Ok(event) = Event::new().name("processed").json(&file) else {
                        break;
                    };
                    if sender.send(event).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    Sse::new(stream)
}

/// The same updates over a WebSocket.
pub async fn live(Inject(library): Inject<Library>, upgrade: WebSocketUpgrade) -> Response {
    let mut updates = library.updates.subscribe();
    upgrade.on_upgrade(|mut socket| async move {
        loop {
            tokio::select! {
                // Waiting here also answers pings and notices a shutdown.
                message = socket.recv() => {
                    if !matches!(message, Some(Ok(_))) {
                        break;
                    }
                }
                update = updates.recv() => {
                    let Ok(file) = update else { break };
                    if socket.send_json(&file).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = socket.close().await;
    })
}
