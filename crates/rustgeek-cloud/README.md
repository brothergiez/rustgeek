# rustgeek-cloud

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
