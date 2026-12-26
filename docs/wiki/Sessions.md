# Sessions

Enable the `session` feature for cookie sessions. Token login stays in
[Authentication](Security.md).

```toml
rustgeek = { version = "=1.2.4", features = ["session"] }
rustgeek-session = "=1.2.1"
```

```rust
use rustgeek::session::{FileSessions, Session, Sessions};

let sessions = Sessions::new(
    FileSessions::new("storage/sessions")?,
    secret, // at least 32 bytes
)?;
app.middleware(sessions);

async fn cart(session: Session) -> String {
    let count = session.get::<u32>("count").unwrap().unwrap_or(0) + 1;
    session.set("count", &count).unwrap();
    count.to_string()
}
```

| Store | How to create it |
|---|---|
| Memory | `MemorySessions::new()` |
| File | `FileSessions::new("storage/sessions")` |
| Cookie | `Sessions::cookie(secret)` |
| Database | `DatabaseSessions::new(db)` after enabling `session` and a SQL driver |
| Redis | `RedisSessions::connect(url)` after enabling `session` and `redis` |
| Memcached | `MemcachedSessions::connect("127.0.0.1:11211")` with `memcached` |
| DynamoDB | `DynamoSessions::new(region, table, key, secret)` with `dynamodb` |

`memcached` and `dynamodb` pin `rustgeek-session = "=1.2.1"` as well.

`DatabaseSessions::install` creates the `geek_sessions` table. The DynamoDB
table needs a string partition key `id`.

The cookie is `geek_session`, `HttpOnly` and `SameSite=Lax`. Call
`.secure(true)` behind HTTPS. `session.regenerate()` issues a new id.
`session.destroy()` clears the session and the cookie.

Cookie sessions keep the payload in the signed cookie, so use them only for
small values. Add `CrossOriginProtection` when browsers send the cookie on
state-changing requests.
