# Install each crate

The application `Cargo.toml` is the source of truth. Pin the facade, enable the
feature, and pin the crate behind that feature. Those crate versions can differ:
`rustgeek` can be `=1.2.4` while `rustgeek-mysql` is `=1.2.0` and
`rustgeek-graphql` is `=1.2.2`.

The versions below are the crates.io releases that go with `rustgeek` 1.2.4 and
`rustgeek-cli` 1.2.5.

```bash
cargo add rustgeek@=1.2.4
cargo add rustgeek-mysql@=1.2.0
```

`cargo add` writes the pin into `Cargo.toml`. Enable the matching feature on the
`rustgeek` dependency as well. The feature turns the module on. The crate line
records the version.

`geek` has no command that adds a feature. From the project directory:

```bash
cargo add rustgeek --features mail
cargo add rustgeek-mail@=1.2.0
```

The same shape adds the HTTP client:

```bash
cargo add rustgeek --features http-client
cargo add rustgeek-http-client@=1.2.3
```

The first command adds `mail` to the `rustgeek` features and keeps the existing
pin. The second command writes `rustgeek-mail = "=1.2.0"`. Enabling the feature
alone leaves that crate version out of `Cargo.toml`.

A driver also needs the database crate:

```bash
cargo add rustgeek --features mysql
cargo add rustgeek-database@=1.2.0
cargo add rustgeek-mysql@=1.2.0
```

GraphQL also needs `async-graphql`:

```bash
cargo add rustgeek --features graphql
cargo add rustgeek-graphql@=1.2.2
cargo add async-graphql@=7.2.1 --no-default-features
```

Testing is a dev-dependency:

```bash
cargo add --dev rustgeek@=1.2.4 --features testing
cargo add --dev rustgeek-testing@=1.2.0
```

## Command line

```bash
cargo install rustgeek-cli --version 1.2.5
```

This installs `geek`. Update it later with the same command and `--force`.

## Facade

```toml
[dependencies]
rustgeek = "=1.2.4"
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Default features are `logging`, `macros` and `yaml`. They pull
`rustgeek-macros`, and the application does not list those crates separately.

## Feature crates

| Crate | Version | Feature | Also pin |
|---|---|---|---|
| `rustgeek-openapi` | `1.2.1` | `openapi` | |
| `rustgeek-testing` | `1.2.0` | `testing` | dev-dependency |
| `rustgeek-auth` | `1.2.1` | `auth` | |
| `rustgeek-database` | `1.2.0` | `database` | |
| `rustgeek-postgres` | `1.2.0` | `postgres` | `rustgeek-database` |
| `rustgeek-mysql` | `1.2.0` | `mysql` | `rustgeek-database` |
| `rustgeek-mssql` | `1.2.0` | `mssql` | `rustgeek-database` |
| `rustgeek-sqlite` | `1.2.1` | `sqlite` | `rustgeek-database` |
| `rustgeek-mongodb` | `1.2.0` | `mongodb` | `rustgeek-database` |
| `rustgeek-cache` | `1.2.1` | `cache` | |
| `rustgeek-jobs` | `1.2.1` | `jobs` | |
| `rustgeek-redis` | `1.2.1` | `redis` | `rustgeek-cache`, `rustgeek-jobs` |
| `rustgeek-kafka` | `1.2.0` | `kafka` | |
| `rustgeek-rabbitmq` | `1.2.0` | `rabbitmq` | |
| `rustgeek-realtime` | `1.2.1` | `realtime` | |
| `rustgeek-graphql` | `1.2.2` | `graphql` | `async-graphql` `=7.2.1` |
| `rustgeek-multipart` | `1.2.1` | `multipart` | |
| `rustgeek-storage` | `1.2.0` | `storage` | |
| `rustgeek-objects` | `1.2.1` | `s3`, `azure`, `gcs` | `rustgeek-storage` |
| `rustgeek-mail` | `1.2.0` | `mail` | |
| `rustgeek-search` | `1.2.1` | `meilisearch`, `elasticsearch` | |
| `rustgeek-oauth` | `1.2.0` | `oauth` | |
| `rustgeek-cloud` | `1.2.2` | `sqs`, `pubsub`, `servicebus` | |
| `rustgeek-push` | `1.2.0` | `push` | |
| `rustgeek-pay` | `1.2.1` | `stripe`, `xendit` | |
| `rustgeek-telemetry` | `1.2.0` | `telemetry` | |
| `rustgeek-session` | `1.2.1` | `session`, `memcached`, `dynamodb` | |
| `rustgeek-http-client` | `1.2.3` | `http-client` | |
| `rustgeek-http` | `1.2.0` | `tls` | already pulled in by `rustgeek` |

### MySQL

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mysql"] }
rustgeek-database = "=1.2.0"
rustgeek-mysql = "=1.2.0"
```

PostgreSQL, SQL Server, SQLite and MongoDB use the same shape, with their own
driver crate from the table.

### GraphQL

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["graphql"] }
rustgeek-graphql = "=1.2.2"
async-graphql = { version = "=7.2.1", default-features = false }
```

### Testing

```toml
[dev-dependencies]
rustgeek = { version = "=1.2.4", features = ["testing"] }
rustgeek-testing = "=1.2.0"
```

### Jobs and OpenAPI

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["openapi", "jobs"] }
rustgeek-openapi = "=1.2.1"
rustgeek-jobs = "=1.2.1"
```

### Authentication

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["auth"] }
rustgeek-auth = "=1.2.1"
```

### Redis

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["redis"] }
rustgeek-cache = "=1.2.1"
rustgeek-jobs = "=1.2.1"
rustgeek-redis = "=1.2.1"
```

### Object storage

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["s3"] }
rustgeek-storage = "=1.2.0"
rustgeek-objects = "=1.2.1"
```

Use `azure` or `gcs` instead of `s3` for those stores. The crate pins stay the
same.

### HTTP client

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["http-client"] }
rustgeek-http-client = "=1.2.3"
```

## Crates pulled in by the facade

These crates are dependencies of `rustgeek`. An application does not need to
add them unless it uses the crate directly.

| Crate | Version |
|---|---|
| `rustgeek-core` | `1.2.0` |
| `rustgeek-config` | `1.2.0` |
| `rustgeek-context` | `1.2.0` |
| `rustgeek-controller` | `1.2.1` |
| `rustgeek-di` | `1.2.0` |
| `rustgeek-error` | `1.2.0` |
| `rustgeek-http` | `1.2.0` |
| `rustgeek-macros` | `1.2.0` |
| `rustgeek-middleware` | `1.2.1` |
| `rustgeek-router` | `1.2.0` |
| `rustgeek-serializer` | `1.2.0` |
| `rustgeek-validation` | `1.2.0` |

```toml
[dependencies]
rustgeek-core = "=1.2.0"
```

A direct pin must match the version required by the `rustgeek` release in the
same `Cargo.toml`. Cargo rejects a version that does not match.
