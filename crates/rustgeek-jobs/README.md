# rustgeek-jobs

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["jobs"] }
rustgeek-jobs = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Background jobs for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework: typed jobs, delayed dispatch, retries with backoff, timeouts, failed
job storage, workers and scheduled tasks, on a sync, in-memory, database, Redis
(`rustgeek-redis`) or SQS (`rustgeek-cloud`) queue. Use it through the facade's
`jobs` feature.
