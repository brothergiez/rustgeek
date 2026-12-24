# rustgeek-session

Cookie sessions for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework.

```rust,ignore
let sessions = Sessions::new(
    FileSessions::new("storage/sessions")?,
    secret,
)?;
app.middleware(sessions);

async fn cart(session: Session) -> GeekResult<Json<u32>> {
    let count = session.get::<u32>("count")?.unwrap_or(0) + 1;
    session.set("count", &count)?;
    Ok(Json(count))
}
```

| Store | Type |
|---|---|
| Memory | `MemorySessions` |
| File | `FileSessions` |
| Cookie | `Sessions::cookie` |
| Database | `DatabaseSessions` (`database` feature) |
| Redis | `RedisSessions` (`redis` feature) |
| Memcached | `MemcachedSessions` (`memcached` feature) |
| DynamoDB | `DynamoSessions` (`dynamodb` feature) |

The cookie is `HttpOnly` and `SameSite=Lax`. Call `.secure(true)` behind HTTPS.
The secret must be at least 32 bytes. Cookie sessions keep the payload in the
cookie, so they suit small amounts of data.

The facade feature is `session`.
