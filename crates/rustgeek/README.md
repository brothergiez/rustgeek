# rustgeek

## Install

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Enable a feature on this dependency, and pin the crate behind that feature.
See [Install each crate](../../docs/wiki/Install.md).

The public facade of the [RustGeek](https://github.com/brothergiez/rustgeek) framework:
a native, modular, async-first REST API framework for Rust.

```rust,no_run
use rustgeek::prelude::*;

async fn hello(Path(name): Path<String>) -> Json<serde_json::Value> {
    Json(json!({ "message": format!("Hello, {name}!") }))
}

#[tokio::main]
async fn main() -> GeekResult<()> {
    let mut app = GeekApp::new();
    app.get("/hello/:name", hello);
    app.listen("127.0.0.1:3000").await
}
```

## Features

| Feature | Default | Enables |
|---|---|---|
| `logging` | yes | `rustgeek::logging`, built on `tracing-subscriber` |
| `yaml` | yes | YAML configuration files |
| `macros` | yes | `#[derive(Validate, Injectable)]`, `#[controller]` and `#[routes]` |
| `openapi` | no | `rustgeek::openapi`: OpenAPI 3.1, `#[derive(ApiSchema)]` and Swagger UI |
| `testing` | no | `rustgeek::testing`: an in-process test client |
| `auth` | no | `rustgeek::auth`: passwords, JWT, refresh tokens, guards, RBAC, API keys |
| `database` | no | `rustgeek::database`: query builder, transactions, migrations |
| `postgres` | no | the PostgreSQL driver (implies `database`) |
| `mysql` | no | the MySQL driver (implies `database`) |
| `mssql` | no | the SQL Server driver (implies `database`) |
| `sqlite` | no | the SQLite driver (implies `database`) |
| `mongodb` | no | the MongoDB adapter (implies `database`) |
| `kafka` | no | `rustgeek::kafka`: a Kafka producer and consumer |
| `rabbitmq` | no | `rustgeek::rabbitmq`: a RabbitMQ publisher and consumer |
| `storage` | no | `rustgeek::storage`: local and in-memory file storage |
| `s3` | no | S3, MinIO, DigitalOcean Spaces and Aliyun OSS (implies `storage`) |
| `azure` | no | Azure Blob Storage (implies `storage`) |
| `gcs` | no | Google Cloud Storage (implies `storage`) |
| `graphql` | no | `rustgeek::graphql`: GraphQL queries, mutations and subscriptions |
| `http-client` | no | `rustgeek::http_client`: outbound HTTP requests |
| `mail` | no | `rustgeek::mail`: SMTP email |
| `meilisearch` | no | `rustgeek::search`: Meilisearch |
| `elasticsearch` | no | `rustgeek::search`: Elasticsearch and OpenSearch |
| `oauth` | no | `rustgeek::oauth`: Google and GitHub login |
| `sqs` | no | `rustgeek::cloud`: Amazon SQS |
| `pubsub` | no | `rustgeek::cloud`: Google Cloud Pub/Sub |
| `servicebus` | no | `rustgeek::cloud`: Azure Service Bus |
| `push` | no | `rustgeek::push`: Firebase Cloud Messaging |
| `stripe` | no | `rustgeek::pay`: Stripe payment intents |
| `xendit` | no | `rustgeek::pay`: Xendit invoices |
| `telemetry` | no | `rustgeek::telemetry`: OTLP metric export |
| `session` | no | `rustgeek::session`: cookie sessions |
| `memcached` | no | Memcached sessions (implies `session`) |
| `dynamodb` | no | DynamoDB sessions (implies `session`) |

Each enabled feature also has its own crate pin in the application `Cargo.toml`.
See [Install each crate](../../docs/wiki/Install.md).

See the [repository README](https://github.com/brothergiez/rustgeek#readme) for the full
documentation.
