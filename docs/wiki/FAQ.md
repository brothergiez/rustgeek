# FAQ

## General

### What is RustGeek?

A REST API framework for Rust with routing, middleware, validation, dependency
injection, databases, authentication, jobs and more, implemented natively. It
uses Tokio for async I/O, Hyper for HTTP and Serde for serialization. The
design rules and the request flow are in
[Design philosophy](Design-Philosophy.md).

### Is it built on Axum, Actix Web or Tower?

No. The routing, request context, handlers, middleware and kernel are
RustGeek's own. Middleware from the Tower ecosystem cannot be used directly;
write middleware as described in [Middleware](Middleware.md).

### Which Rust version do I need?

Rust 1.100.0 or newer (edition 2024). The minimum version may rise in a minor
release; the changelog says so.

### Is the API stable?

Yes, from 1.0. Code written for a `1.x` release keeps compiling and behaving
the same with later `1.x` releases. See [stability](../stability.md). A few
types are `#[non_exhaustive]`: match them with a wildcard arm and build them
with their constructors.

### How is it licensed?

MIT.

### I used ForgeApi before. What changed?

RustGeek is the new name of ForgeApi. The crates are `rustgeek` and
`rustgeek-*`, the types `GeekApp`, `GeekError`, `GeekResult` and `GeekService`,
the command `geek`, the configuration `geek.toml` with the `GEEK_` prefix, and
the default tables `geek_migrations` and `geek_jobs`. The
[changelog](../../CHANGELOG.md) lists the upgrade steps, including renaming the
migrations table before the first start.

## Installation

### How do I add RustGeek to a project?

```toml
[dependencies]
rustgeek = "=1.2.4"
```

The crates are on [crates.io](https://crates.io/crates/rustgeek). `geek new`
writes an exact pin for `rustgeek` and for each feature crate it enables.
Those crate versions can differ. See [Install each crate](Install.md).

### Can Kafka or RabbitMQ replace the job queue?

No. Jobs, retries and the scheduler use the sync, memory, database, Redis or
SQS queue.
The `kafka` feature is a producer and consumer for events. See [Kafka](Kafka.md).
The `rabbitmq` feature publishes to a queue and consumes with acknowledgement.
See [RabbitMQ](RabbitMQ.md). SQS can carry jobs when `[queue] connection` is
`sqs`.

### How do I call another HTTP server?

Enable the `http-client` feature and use `rustgeek::http_client::HttpClient`.
See [Adapters](Adapters.md#http-client). `rustgeek-http` is the server
transport, not the client.

### Can I send email, search documents or take payments?

Yes. Enable `mail`, `meilisearch` or `elasticsearch`, `oauth`, `sqs`,
`pubsub`, `servicebus`, `push`, `stripe`, `xendit` or `telemetry`. See
[Adapters](Adapters.md). SQS can be the job queue. Pub/Sub and Service Bus
stay message clients.

### Can I store uploads in S3, Azure or Google Cloud?

Yes. Enable `s3`, `azure` or `gcs`. Those types implement the same `Storage`
trait as `LocalStorage`. The S3 client also talks to MinIO, DigitalOcean Spaces
and Aliyun OSS. See [Uploads](Uploads.md).

### Which features should I enable?

Only what you use. Enable the feature on `rustgeek`, and pin the crate behind
that feature in the same `Cargo.toml`. Those crate versions can differ, for
example `rustgeek-mysql = "=1.2.0"` and `rustgeek-graphql = "=1.2.2"`. The
defaults are `logging`, `macros` and `yaml`. Common choices: `postgres`,
`mysql`, `mssql` or `sqlite` for SQL, `auth` for accounts, `openapi` for
documentation, `testing` in dev-dependencies. The feature list is in
[`crates/rustgeek/Cargo.toml`](../../crates/rustgeek/Cargo.toml).

## Routing and handlers

### My route returns 404 although I registered it

- Parameters are written `:id`, not `{id}`: `/users/:id`.
- Check the full path with `geek routes`, including group and controller
  prefixes.
- A constrained parameter such as `:id<uint>` does not match `abc`; that gives
  `404`.

### A JSON request fails with 415

The request needs `Content-Type: application/json`:

```bash
curl -H 'content-type: application/json' -d '{"name":"Ana"}' http://127.0.0.1:3000/users
```

### Valid JSON is rejected with 422

The JSON parses but does not match the type, for example a missing field or a
string where a number is expected. The `message` names the field. To accept a
missing field, make it `Option<T>` or give it `#[serde(default)]`.

### The compiler says my handler does not implement `Handler`

- Every argument must be an extractor from the [extractors table](Handlers.md#extractors).
  Plain types such as `u64` or your own structs are not extractors; wrap them,
  for example `Path<u64>`.
- Only one argument may read the body, and it must be the last one.
- The return type must be convertible into a response.
- A handler takes at most twelve arguments.
- Read the **first** compiler error; later ones are often consequences.

### Why does `State<T>` return 500?

The state was not registered with `app.state(..)` before the server started, or
it was registered with a different type, for example `Database` instead of
`Arc<Database>`. `State` matches the exact type.

### How do I share data between requests?

Register it as state or as a singleton service. For mutable data, use a lock or
atomics inside it (`Arc<Mutex<T>>`), or keep it in a database, cache or Redis
when several instances run.

## Errors and validation

### Why does the client see "Internal Server Error" instead of my message?

Responses with a `5xx` status are sanitized so internal details never leak. The
full message and cause are in the log, with the request id. Use a `4xx` error
when the client should see the reason.

### How do I return my own error format?

Use [`app.error_handler`](Errors.md#centralized-error-handling), which shapes
every error response.

### Validation rules do nothing for an optional field that is absent

That is intended: rules on an absent `Option` are skipped, which makes partial
updates possible. Add `required` to reject an absent field.

### When should I use `Valid` and when manual checks?

`Valid` checks the shape of the input. Checks that need the database or the
current user, such as "email already registered" or "may edit this post", belong
in the service or handler.

## Configuration

### My environment variable is ignored

- Variables need the `GEEK_` prefix and `__` between levels:
  `GEEK_SERVER__PORT=8080`.
- The application must be built with `GeekApp::from_config`; `GeekApp::new()`
  does not read `[server]`.
- A profile overlay or another variable may override it; values are merged in
  the order described in [Configuration](Configuration.md#loading).

### Where does the application read `.env`?

`Config::load()` reads `.env` from the working directory. Variables already set
in the environment win. `geek migrate` reads it too.

### How do I run with production settings?

Set `GEEK_PROFILE=production`; `geek.production.toml` is then merged over
`geek.toml`.

### How do I run the queue worker in production?

Build the release binary and start it with `RUSTGEEK_QUEUE_WORK=1`. That is the
same process `geek queue:work` starts during development. The queue connection
must be `database`, `redis` or `sqs`. Unit files and shutdown timing are in
[Running the worker in production](Jobs.md#running-the-worker-in-production).

### Startup fails with a configuration error

The message names the file, line, key or variable at fault. Often a required
`${VAR}` is missing, or a value has the wrong type. Values themselves are never
printed.

## Databases

### PostgreSQL or MySQL placeholders?

PostgreSQL uses `$1`, `$2`; MySQL uses `?`. The query builder writes the right
ones for you.

### `fetch_one` returns 404. Is that right?

`DbError::NotFound` converts to `404 NOT_FOUND`, which is convenient for
"show this record" endpoints. When a missing row means something else in your
logic, use `fetch_optional` and decide yourself.

### Migrations fail with a checksum error

A migration that already ran was edited or deleted. Restore the original file;
change the schema with a new migration instead.

### A migration with `CREATE INDEX CONCURRENTLY` fails on PostgreSQL

It cannot run inside a transaction. Add a line `-- geek:no-transaction` to that
migration file.

### The connection pool times out under load

Requests then receive `503`. Increase `database.max_connections`, but keep the
total across all instances below the database's connection limit.

## Security

### Tokens stop working after a restart

The default token service signs with the configured secret, but keeps sessions
in memory. Configure a fixed `auth.secret` and implement `TokenStore` in your
database to keep sessions across restarts.

### Why does login not say whether the email or the password was wrong?

Saying so would let attackers find which accounts exist. Return one message for
both, and verify with `passwords.verify(password, user.map(|u| u.hash()))`,
which takes the same time for unknown accounts.

### The browser reports a CORS error

Add the front end's origin to CORS, and register CORS as **global** middleware:
preflight requests are `OPTIONS` requests that match none of your routes.
Credentials cannot be combined with `*`.

### Every user hits the rate limit at once behind my proxy

All requests appear to come from the proxy. Identify clients with `key_by` and
a header the proxy sets; see [Rate limiting](Security.md#rate-limiting).

### Does RustGeek support cookie sessions?

Yes. Enable `session` and register `Sessions` middleware. Stores are file,
cookie, memory, database, Redis, Memcached and DynamoDB. See [Sessions](Sessions.md).
Browser requests that change state should also use `CrossOriginProtection`.
Token authentication still uses the `Authorization` or `x-api-key` header.

## OpenAPI and tooling

### `/docs` is empty or does not load

Swagger UI loads its files from a CDN, so the browser needs internet access.
The document itself is always available at `/openapi.json`. In networks without
internet access, serve only the document with `without_docs()`.

### A route is missing details in the OpenAPI document

Routes registered with `#[routes]` are described from their types. Other routes
need `.doc(OperationDoc::new()…)`.

### The generators say they cannot find the marker comments

The files are still created. Add the printed lines yourself, or keep the
`// geek:modules`, `// geek:controllers` and `// geek:services` comments from
`geek new`.

### How do I update a project after the scaffold changes?

Commit `.geek/manifest.toml`, then run `geek upgrade`. Files you have not edited
are updated. Files you have edited are left alone and listed, so you can apply
the change yourself. `geek upgrade --dry-run` shows the plan first. A project
created before the manifest existed needs `geek upgrade --adopt` once.

## Performance and operations

### How fast is it?

In the [load comparison](../../benchmarks/README.md), RustGeek was in the same
range as Axum, Actix Web and ASP.NET Core. Results depend on hardware and
workload; run the comparison yourself.

### The server is not reachable from another machine or container

It listens on `127.0.0.1` by default. Set `server.host = "0.0.0.0"` or
`GEEK_SERVER__HOST=0.0.0.0`.

### Clients get 502 errors through the proxy now and then

The server probably closes idle connections sooner than the proxy. Make
`server.idle_timeout` longer than the proxy's upstream idle timeout.

### Requests fail with 408

The handler took longer than `server.request_timeout` (30 seconds by default).
Move slow work to a [background job](Jobs.md), or raise the timeout.

### Uploads fail with 413

The body is larger than the limit of 2 MiB. Raise it for that route with
`BodyLimit`, see [Uploads](Uploads.md).

### Does it run on Windows?

CI builds and tests on Windows as well as Linux and macOS. Paths in
configuration files use `/` on every system.

## Contributing

### How do I report a bug or propose a change?

Open an issue or a pull request on
[GitHub](https://github.com/brothergiez/rustgeek), following
[CONTRIBUTING.md](../../CONTRIBUTING.md).

### How do I report a security problem?

Privately, as described in the [security policy](../../SECURITY.md), not in a
public issue.
