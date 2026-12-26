# RabbitMQ

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["rabbitmq"] }
rustgeek-rabbitmq = "=1.2.0"
```

Use RabbitMQ when another process should read messages from a queue.
Background jobs stay on the memory, database and Redis queues described in
[Background jobs](Jobs.md).

The client is enabled with the `rabbitmq` feature, which is off by default.
The crate is `rustgeek-rabbitmq`; applications use it as `rustgeek::rabbitmq`.

## Connect, publish and consume

```rust
use rustgeek::rabbitmq::{Outgoing, Rabbit};

let rabbit = Rabbit::connect("amqp://guest:guest@127.0.0.1:5672/%2f").await?;
rabbit.declare_queue("orders").await?;

let publisher = rabbit.publisher().await?;
publisher
    .publish("orders", Outgoing::json(&order)?)
    .await?;

let mut consumer = rabbit.consumer("orders").await?;
while let Some(delivery) = consumer.next().await? {
    let order: Order = delivery.json()?;
    handle(order).await?;
    delivery.ack().await?;
}
```

`declare_queue` creates a durable queue. Publishing uses the default exchange
and the queue name as the routing key, and waits until the broker confirms the
message. `Outgoing::new` sends raw bytes. `Outgoing::json` serializes a value.
`Incoming::json` reads the body back.

A delivery stays on the queue until `ack`. `nack(true)` puts it back;
`nack(false)` discards it, or dead-letters it when the queue is configured
that way. Closing the consumer without an acknowledgement lets the broker
redeliver the message.

## What this client does not do

- It does not declare exchanges or bindings. The default exchange is enough
  to send a message to a named queue.
- It is not the job queue. Retries, the scheduler and failed-job storage stay
  on the memory, database and Redis queues.
- It does not open a channel per request for you. Keep one `Rabbit` and open
  publishers and consumers from it.

## Errors

A broker failure becomes `RabbitError`. Converted to `GeekError`, it is a
sanitized `500` (`rabbitmq operation failed`). The broker's message is kept as
the source, for logs, and is not sent to the client.
