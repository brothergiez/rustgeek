# rustgeek-cloud

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["sqs"] }
rustgeek-cloud = "=1.2.2"
```

Use feature `pubsub` or `servicebus` for those queues. The crate pin stays the same.

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Cloud queues for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. SQS can also be the background job queue. Pub/Sub and Service Bus
are message queues.

| Feature | Type | Service |
|---|---|---|
| `sqs` | `Sqs` | Amazon SQS |
| `pubsub` | `PubSub` | Google Cloud Pub/Sub |
| `servicebus` | `ServiceBus` | Azure Service Bus |

```rust,ignore
let queue = Sqs::new("us-east-1", queue_url, access_key, secret_key)?;
queue.send("hello").await?;
if let Some(message) = queue.receive().await? {
    handle(&message.body);
    queue.delete(&message.receipt).await?;
}
```

Background jobs stay on the memory, database and Redis queues.

The facade features are `sqs`, `pubsub` and `servicebus`.
