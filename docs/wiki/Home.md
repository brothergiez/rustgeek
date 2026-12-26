# RustGeek wiki

How to build, secure, test and deploy a REST API with RustGeek. Each page is a
guide you can follow in order; the [README](../../README.md) is the reference,
and `cargo doc --workspace --all-features --no-deps --open` the API
documentation.

## Guides

1. [Design philosophy](Design-Philosophy.md): principles, layers, and the request, error, startup and dependency flows.
2. [Getting started](Getting-Started.md): install Rust, create a project, run it.
3. [Routing](Routing.md): paths, parameters, groups, named routes.
4. [Handlers, extractors and responses](Handlers.md): reading requests, returning JSON.
5. [Errors](Errors.md): `GeekError`, the JSON error format, centralized handling.
6. [Validation](Validation.md): rules, the `Valid` extractor, derived rules.
7. [Middleware](Middleware.md): writing middleware, order, the built-in ones.
8. [Dependency injection and controllers](Controllers.md): services, layers, macros.
9. [Configuration](Configuration.md): `geek.toml`, profiles, environment variables, secrets.
10. [Databases](Databases.md): PostgreSQL, MySQL, SQL Server, SQLite, MongoDB, queries, transactions, migrations.
11. [Authentication and security](Security.md): passwords, tokens, roles, API keys, CORS, rate limits.
12. [Sessions](Sessions.md): cookie sessions in a file, cookie, database, Redis, Memcached or DynamoDB.
13. [OpenAPI](OpenAPI.md): documenting the API and Swagger UI.
14. [Caching](Caching.md): memory and Redis, response caching.
15. [Background jobs and scheduling](Jobs.md): queues, workers, retries, cron, and the production worker.
16. [Kafka](Kafka.md): produce and consume events on one topic partition.
17. [RabbitMQ](RabbitMQ.md): publish to a queue and consume with acknowledgement.
18. [Adapters](Adapters.md): outbound HTTP, email, search, third-party login, cloud queues, push, payments and OTLP export.
19. [Realtime](Realtime.md): server-sent events and WebSockets.
20. [GraphQL](GraphQL.md): queries, mutations and subscriptions for Apollo Client.
21. [Uploads and file storage](Uploads.md): multipart forms, local disks, S3, Azure Blob and Google Cloud Storage.
22. [Testing](Testing.md): the in-process test client.
23. [Logging and observability](Observability.md): logs, metrics, health checks.
24. [Deployment](Deployment.md): containers, proxies, TLS, shutdown, and the queue worker.

## Reference

- [Install each crate](Install.md): the `Cargo.toml` pin for every crate.
- [Command line tool](CLI.md): every `geek` command.
- [Examples](Examples.md): the applications in `examples/`, and the standalone [rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample).
- [FAQ](FAQ.md): short answers to common questions.
- [Deployment](../deployment.md), [stability](../stability.md) and the
  [security policy](../../SECURITY.md) in the repository.
