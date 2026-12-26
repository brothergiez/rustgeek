# rustgeek-kafka

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["kafka"] }
rustgeek-kafka = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Kafka for the [RustGeek](https://github.com/brothergiez/rustgeek) framework: a
producer and a consumer for one topic partition. Use it through the facade's
`kafka` feature.

This client speaks the Kafka protocol in Rust. It does not join consumer groups
and does not store offsets in Kafka. A [`Consumer`] remembers the next offset
while it runs; after a restart, choose [`Start::Earliest`], [`Start::Latest`] or
a saved offset yourself.

Background jobs stay on the memory, database and Redis queues. Kafka is for
events that other services read.

[`Consumer`]: https://docs.rs/rustgeek-kafka/latest/rustgeek_kafka/struct.Consumer.html
[`Start::Earliest`]: https://docs.rs/rustgeek-kafka/latest/rustgeek_kafka/enum.Start.html
[`Start::Latest`]: https://docs.rs/rustgeek-kafka/latest/rustgeek_kafka/enum.Start.html
