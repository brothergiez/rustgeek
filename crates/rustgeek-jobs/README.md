# rustgeek-jobs

Background jobs for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework: typed jobs, delayed dispatch, retries with backoff, timeouts, failed
job storage, workers and scheduled tasks, on a sync, in-memory, database, Redis
(`rustgeek-redis`) or SQS (`rustgeek-cloud`) queue. Use it through the facade's
`jobs` feature.
