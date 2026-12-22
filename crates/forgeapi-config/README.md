# forgeapi-config

Layered configuration management for the [ForgeApi](https://github.com/brothergiez/forge-api)
framework.

```rust,ignore
use forgeapi_config::{Config, Secret};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Database {
    url: Secret<String>,
    max_connections: u32,
}

let config = Config::load()?;
let port: u16 = config.get("server.port")?;
let database: Database = config.get("database")?;
```

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
