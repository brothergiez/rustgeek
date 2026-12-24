# rustgeek-push

Push notifications for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. Sends one notification to a device token through Firebase Cloud
Messaging HTTP v1.

```rust,ignore
let push = Fcm::new("my-project", access_token)?;
push
    .send(&Notification::new(device_token, "Order shipped", "Your order is on the way."))
    .await?;
```

`access_token` is a Google OAuth access token with the
`https://www.googleapis.com/auth/firebase.messaging` scope. `MemoryPush`
records notifications and sends nothing.

The facade feature is `push`.
