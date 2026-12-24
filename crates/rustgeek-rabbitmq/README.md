# rustgeek-rabbitmq

RabbitMQ for the [RustGeek](https://github.com/brothergiez/rustgeek) framework:
declare a queue, publish a message, and consume it with an acknowledgement.
Use it through the facade's `rabbitmq` feature.

```rust,ignore
let rabbit = Rabbit::connect("amqp://guest:guest@127.0.0.1:5672/%2f").await?;
rabbit.declare_queue("orders").await?;

let publisher = rabbit.publisher().await?;
publisher.publish("orders", Outgoing::new("hello")).await?;

let mut consumer = rabbit.consumer("orders").await?;
if let Some(delivery) = consumer.next().await? {
    handle(delivery.body());
    delivery.ack().await?;
}
```

Background jobs stay on the memory, database and Redis queues. RabbitMQ is for
messages that another process reads from a queue.

The integration tests run when `RUSTGEEK_TEST_RABBITMQ_URL` is set:

```sh
docker run -d --name geek-rabbit -p 55672:5672 rabbitmq:4-alpine
RUSTGEEK_TEST_RABBITMQ_URL=amqp://guest:guest@127.0.0.1:55672/%2f \
    cargo test -p rustgeek-rabbitmq
```
