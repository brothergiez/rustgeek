# Configuration

## Loading

```rust
let config = Config::load()?;
```

`Config::load()` merges these sources, lowest precedence first:

1. `geek.toml`, `geek.yaml`, `geek.yml` or `geek.json` in the working directory,
2. the overlay of the active profile, such as `geek.production.toml`,
3. environment variables starting with `GEEK_`, where `__` separates levels:
   `GEEK_SERVER__PORT=8080` sets `server.port`.

The profile comes from `GEEK_PROFILE` and defaults to `development`. A `.env`
file is read as well, without changing the process environment; variables that
are already set win.

```toml
# geek.toml
[server]
host = "127.0.0.1"
port = 3000
request_timeout = 30      # seconds, 0 disables the timeout
body_limit = 2097152      # bytes

[database]
url = "${DATABASE_URL}"             # required; startup fails when it is missing
max_connections = "${DB_POOL:-20}"  # with a default

[logging]
level = "info"
format = "pretty"
```

```toml
# geek.production.toml: only the keys that differ
[logging]
format = "json"
```

## Reading values

Read a section into your own type:

```rust
#[derive(Debug, Deserialize)]
struct DatabaseSettings {
    url: Secret<String>,
    max_connections: u32,
}

let database: DatabaseSettings = config.get("database")?;
```

- `get` fails when the key is missing; `get_or_default` uses `Default`.
- Values from the environment are strings, so they are converted on read:
  `"8080"` becomes a `u16`, `"true"` a `bool`, and `"a,b"` a `Vec<String>`.
- Handlers can read the whole configuration with `State<Config>`.

## Secrets

`${DATABASE_URL}` inserts an environment variable, and `${DB_POOL:-20}` provides
a default. Wrap secret fields in `Secret<T>`: they print as `[REDACTED]`, and
`expose()` returns the value where it is needed. Configuration errors name the
file, line, key or variable at fault, never the value, and the `Debug` output of
`Config` lists keys only.

## Building an application from the configuration

```rust
#[tokio::main]
async fn main() -> GeekResult<()> {
    let config = Config::load()?;
    rustgeek::logging::init_from_config(&config)?;

    let mut app = GeekApp::from_config(config)?; // applies [server] and [server.tls]
    app.get("/health", || async { "OK" });
    app.run().await                              // binds server.host:server.port
}
```

`GEEK_` variables apply to applications built with `GeekApp::from_config`.

## Server settings

| Key | Default | Meaning |
|---|---|---|
| `server.host` | `127.0.0.1` | Address to bind; use `0.0.0.0` in a container |
| `server.port` | `3000` | Port to bind |
| `server.request_timeout` | `30` | Seconds a handler may take, then `408` |
| `server.body_limit` | `2097152` | Largest request body in bytes |
| `server.shutdown_timeout` | `30` | Seconds to wait for requests in progress on shutdown |
| `server.idle_timeout` | `60` | Seconds an idle connection is kept, 0 disables |
| `server.max_connections` | `10000` | Connections served at once; further connections wait |
| `server.write_timeout` | `30` | Seconds a client may stop reading a response, 0 disables |
| `server.tls.cert`, `server.tls.key` | none | PEM files for HTTPS, with the `tls` feature |

The same settings can be changed in code:

```rust
use std::time::Duration;
use rustgeek::server::ServerConfig;

app.body_limit(10 * 1024 * 1024)
    .request_timeout(Some(Duration::from_secs(10)))
    .server_config(
        ServerConfig::default()
            .max_connections(50_000)                          // default 10,000
            .idle_timeout(Some(Duration::from_secs(30)))
            .write_timeout(Some(Duration::from_secs(10)))     // default 30
            .max_concurrent_streams(50)                       // default 100, HTTP/2
            .shutdown_timeout(Duration::from_secs(15))
            .header_read_timeout(Some(Duration::from_secs(5))),
    );
```

## Full control

`Config::builder()` chooses the sources, defaults, overrides and checks:

```rust
use rustgeek::config::{Config, ConfigError};

let config = Config::builder()
    .defaults(AppSettings::default())
    .file("config/app.toml")
    .optional_file("config/app.{profile}.yaml")
    .env_file(".env")
    .env_prefix("APP")
    .set("server.port", 8080)
    .require("database.url")
    .validate(|config| match config.get::<u32>("database.max_connections")? {
        0 => Err(ConfigError::validation("database.max_connections must be positive")),
        _ => Ok(()),
    })
    .build()?;
```

A prefix other than `GEEK` means the application's own variables, for example
`APP_SERVER__PORT`.

## Other sections

Framework components have their own sections: `[database]`
([Databases](Databases.md)), `[auth]` and `[cors]` ([Security](Security.md)) and
`[logging]` ([Observability](Observability.md)). Your application can add any
section of its own, as the `layered-api` example does with `[catalog]`.
