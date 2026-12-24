# RustGeek wiki

How to build, secure, test and deploy a REST API with RustGeek. Each page is a
guide you can follow in order; the [README](../../README.md) is the reference,
and `cargo doc --workspace --all-features --no-deps --open` the API
documentation.

## Guides

1. [Getting started](Getting-Started.md): install Rust, create a project, run it.
2. [Routing](Routing.md): paths, parameters, groups, named routes.
3. [Handlers, extractors and responses](Handlers.md): reading requests, returning JSON.
4. [Errors](Errors.md): `GeekError`, the JSON error format, centralized handling.
5. [Validation](Validation.md): rules, the `Valid` extractor, derived rules.
6. [Middleware](Middleware.md): writing middleware, order, the built-in ones.
7. [Dependency injection and controllers](Controllers.md): services, layers, macros.
8. [Configuration](Configuration.md): `geek.toml`, profiles, environment variables, secrets.
9. [Databases](Databases.md): PostgreSQL, MySQL, SQL Server, SQLite, MongoDB, queries, transactions, migrations.
10. [Authentication and security](Security.md): passwords, tokens, roles, API keys, CORS, rate limits.
11. [OpenAPI](OpenAPI.md): documenting the API and Swagger UI.
12. [Caching](Caching.md): memory and Redis, response caching.
13. [Background jobs and scheduling](Jobs.md): queues, workers, retries, cron.
14. [Kafka](Kafka.md): produce and consume events on one topic partition.
15. [RabbitMQ](RabbitMQ.md): publish to a queue and consume with acknowledgement.
16. [Adapters](Adapters.md): email, search, third-party login, cloud queues, push, payments and OTLP export.
17. [Realtime](Realtime.md): server-sent events and WebSockets.
18. [Uploads and file storage](Uploads.md): multipart forms, local disks, S3, Azure Blob and Google Cloud Storage.
19. [Testing](Testing.md): the in-process test client.
20. [Logging and observability](Observability.md): logs, metrics, health checks.
21. [Deployment](Deployment.md): containers, proxies, TLS, shutdown.

## Reference

- [Command line tool](CLI.md): every `geek` command.
- [Examples](Examples.md): the applications in `examples/`.
- [FAQ](FAQ.md): short answers to common questions.
- [Deployment](../deployment.md), [stability](../stability.md) and the
  [security policy](../../SECURITY.md) in the repository.
