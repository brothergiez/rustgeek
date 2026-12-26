# Getting started

## Requirements

- **Rust 1.100.0 or newer**, installed through [rustup](https://rustup.rs). Check
  with `rustc --version`.
- Optionally Docker, to run PostgreSQL, MySQL, MongoDB or Redis locally.

## Install the command line tool

```bash
cargo install rustgeek-cli --version 1.2.5
```

This installs the `geek` command. To update it later, run the same command with
`--force`. Each framework crate has its own version pin in the application
`Cargo.toml`. See [Install each crate](Install.md).

## Create a project

```bash
geek new my-api
cd my-api
geek serve
```

The server listens on <http://127.0.0.1:3000>:

```bash
curl http://127.0.0.1:3000/health     # {"status":"ok"}
```

Open <http://127.0.0.1:3000/docs> for Swagger UI. Stop the server with `Ctrl+C`;
it finishes requests in progress before exiting.

If you work on RustGeek itself, `geek new my-api --path /path/to/rustgeek` makes
the project depend on your local checkout.

## What a new project contains

```text
my-api/
├── Cargo.toml           exact pins for rustgeek, features, and each enabled crate
├── .geek/manifest.toml  template version and hashes of generated files
├── geek.toml            configuration
├── .env.example         copy to .env for local secrets
├── migrations/          SQL migrations
├── tests/api.rs         a test that runs the application in process
└── src/
    ├── main.rs          loads the configuration and runs the application
    ├── lib.rs           the modules
    ├── app.rs           builds the application: middleware, OpenAPI, services, routes
    ├── routes.rs        registers the controllers
    ├── controllers/     HTTP handlers
    ├── services/        business logic, resolved by dependency injection
    ├── repositories/    data access
    ├── models/          domain types
    ├── requests/        request payloads and their validation rules
    ├── middleware/      middleware
    └── config/          typed configuration sections
```

The layers are described in
[Dependency injection and controllers](Controllers.md).

## Cargo.toml

The application `Cargo.toml` declares each crate version. Those versions can
differ: `rustgeek` can be `=1.2.4` while `rustgeek-mysql` is `=1.2.0` and
`rustgeek-graphql` is `=1.2.2`. The feature on `rustgeek` turns the module on.
The crate line pins the version of that feature.

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mysql", "graphql"] }
rustgeek-database = "=1.2.0"
rustgeek-mysql = "=1.2.0"
rustgeek-graphql = "=1.2.2"
async-graphql = { version = "=7.2.1", default-features = false }
```

`geek new` writes the pins for the features it enables. Change a pin in this
file to choose another version. A version that does not match the `rustgeek`
release fails when Cargo resolves dependencies.

## Add a route by hand

The smallest possible application, without the project layout:

```toml
# Cargo.toml
[dependencies]
rustgeek = { version = "=1.2.4" }
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use rustgeek::prelude::*;

#[derive(Serialize)]
struct HelloResponse {
    message: String,
}

async fn hello(Path(name): Path<String>) -> GeekResult<Json<HelloResponse>> {
    Ok(Json(HelloResponse { message: format!("Hello, {name}!") }))
}

#[tokio::main]
async fn main() -> GeekResult<()> {
    let mut app = GeekApp::new();

    app.get("/health", || async { "RustGeek is running" });
    app.get("/hello/:name", hello);

    app.listen("127.0.0.1:3000").await?;
    Ok(())
}
```

`rustgeek::prelude` imports the types most applications need: `GeekApp`,
`GeekError`, `GeekResult`, the extractors, `Json`, `StatusCode`, `Serialize` and
`Deserialize`.

## Add a resource to a generated project

```bash
geek make:model User
geek make:service UserService
geek make:controller UserController
```

Each command creates the file and registers it above the `// geek:...` comments
of `src/controllers/mod.rs`, `src/services/mod.rs`, `src/routes.rs` and so on.
Then:

1. Describe the user in `src/models/user.rs`.
2. Add a request type with validation rules in `src/requests/`.
3. Put the logic in `src/services/user_service.rs`, taking its dependencies as
   fields.
4. Call the service from `src/controllers/user_controller.rs`.

## Everyday commands

| Command | What it does |
|---|---|
| `geek serve` | Runs the application (`cargo run`); restarts it after `geek build` |
| `geek check` | Type checks without producing a binary |
| `geek test` | Runs the tests |
| `geek build --release` | Builds the optimized binary in `target/release` |
| `geek routes` | Lists every route |

All commands are listed in [Command line tool](CLI.md).

## Where to go next

- [Design philosophy](Design-Philosophy.md) for the principles and the request flow.
- [Routing](Routing.md) to add endpoints.
- [Databases](Databases.md) to store data.
- [Authentication and security](Security.md) to protect endpoints.
- [Examples](Examples.md), including the standalone [rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample).
- [FAQ](FAQ.md) when something does not work.
