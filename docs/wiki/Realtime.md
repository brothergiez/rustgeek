# Realtime

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["realtime"] }
rustgeek-realtime = "=1.2.1"
```

## Server-sent events

Server-sent events stream updates from the server to the browser over one HTTP
response. The browser reconnects on its own when the connection drops.

```rust
use rustgeek::realtime::{Event, Sse, channel};

async fn progress() -> impl IntoResponse {
    let (events, stream) = channel(16);
    tokio::spawn(async move {
        for percent in [25, 50, 100] {
            let event = Event::new().name("progress").data(percent.to_string());
            if events.send(event).await.is_err() {
                break; // the client disconnected
            }
        }
    });
    Sse::new(stream)
}

app.get("/progress", progress);
```

In the browser:

```js
const source = new EventSource("/progress");
source.addEventListener("progress", (event) => console.log(event.data));
```

`channel(capacity)` buffers that many events; `send` waits when the buffer is
full. For broadcasts to many clients, keep a list of senders in your state and
remove those whose `send` fails.

```bash
curl -N http://127.0.0.1:3000/progress
```

## WebSockets

WebSockets carry messages in both directions.

```rust
use rustgeek::realtime::WebSocketUpgrade;

async fn echo(upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(|mut socket| async move {
        while let Some(Ok(message)) = socket.recv().await {
            if socket.send(message).await.is_err() {
                break;
            }
        }
    })
}

app.get("/ws", echo);
```

`socket.send` accepts a `Message::Text`, a `Message::Binary`, or anything that
converts into one, such as a `String`.

When the client offers subprotocols, read them with `protocols` and echo the
one you accept with `protocol`. Browsers close the connection if the handshake
names a protocol the client did not offer.

## Protections

- **Origins.** Any web page can open a WebSocket with the visitor's cookies, so
  only pages of the same host are accepted by default. Allow others explicitly:

  ```rust
  async fn chat(upgrade: WebSocketUpgrade) -> Response {
      upgrade
          .allow_origins(["https://app.example.com"])
          .on_upgrade(|socket| async move { /* … */ })
  }
  ```

- **Size.** Messages are limited to 1 MiB.
- **Idle clients** are pinged and dropped when they do not answer; event streams
  send keep-alive comments.
- **Shutdown.** On shutdown, event streams end and WebSockets waiting in `recv`
  are closed with code `1001` ("going away"), so a deployment does not hang on
  open connections.
- Open connections count towards `max_connections`.
- WebSockets use HTTP/1.1. A proxy in front must forward the `Upgrade` header.

The [`media-api`](../../examples/media-api) example has both an event stream
(`/events`) and a WebSocket (`/ws`).
