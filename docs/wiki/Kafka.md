# Kafka

```toml
[dependencies]
rustgeek = { version = "1", features = ["kafka"] }
```

Use Kafka when another service should read the same events. Background jobs
stay on the memory, database and Redis queues described in
[Background jobs](Jobs.md).

The client is enabled with the `kafka` feature, which is off by default. The
crate is `rustgeek-kafka`; applications use it as `rustgeek::kafka`. The
feature is in the repository and is not part of the published 1.0.1 crates.

## Connect, produce and consume

```rust
use rustgeek::kafka::{Kafka, Outgoing, Start};

let kafka = Kafka::connect(["127.0.0.1:9092"]).await?;
// Several brokers: Kafka::connect_csv("broker-1:9092,broker-2:9092")

let producer = kafka.producer("orders", 0).await?;
producer
    .send(
        Outgoing::json(&order)?
            .key(order.id.to_string())
            .header("content-type", "application/json"),
    )
    .await?;

let mut consumer = kafka.consumer("orders", 0, Start::Earliest).await?;
loop {
    match consumer.next().await? {
        Some(record) => {
            let order: Order = record.json()?;
            handle(order).await?;
            // Persist this if a restart must not reread handled records.
            save_offset(consumer.offset()).await?;
        }
        None => {} // nothing arrived in the last second
    }
}
```

| Start | Reads |
|---|---|
| `Start::Earliest` | the oldest record the broker still keeps |
| `Start::Latest` | records written after the consumer starts |
| `Start::Offset(n)` | from offset `n`, for example one you saved |

`Outgoing::new` sends raw bytes. `Outgoing::json` serializes a value.
`Incoming::json` reads the value back. A record may also have a key and
headers.

## What this client does not do

- It does not join a consumer group. Two processes that open the same
  partition both read the same records.
- It does not commit offsets to Kafka. `Consumer` remembers the next offset
  while it runs. After a restart, open it at `Start::Offset` with the offset
  you saved, or at `Start::Earliest` / `Start::Latest`.
- It talks to one partition at a time. Open a producer or consumer for each
  partition you use.
- It does not compress records.

`Kafka::create_topic(name, partitions)` creates a topic with replication
factor 1. That is enough for one broker. A production cluster usually wants a
higher replication factor; create those topics with the broker's tools.

## Errors

A broker failure becomes `KafkaError`. Converted to `GeekError`, it is a
sanitized `500` (`kafka operation failed`). The broker's message is kept as
the source, for logs, and is not sent to the client.
