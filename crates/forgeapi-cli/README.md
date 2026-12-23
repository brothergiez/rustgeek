# forgeapi-cli

The `forge` command line tool of [ForgeApi](https://github.com/brothergiez/forge-api).

```bash
cargo install --git https://github.com/brothergiez/forge-api.git forgeapi-cli
forge new my-api
cd my-api
forge serve
```

| Command | What it does |
|---|---|
| `forge new <name>` | Creates a project; `--path <checkout>` depends on a local ForgeApi |
| `forge serve`, `build`, `test`, `check` | Runs the matching cargo command; extra arguments are passed on |
| `forge make:controller <name>` | Creates a controller and registers its routes |
| `forge make:service <name>` | Creates a service and registers it in the container |
| `forge make:model <name>` | Creates a model |
| `forge make:middleware <name>` | Creates a middleware |
| `forge make:migration <name>` | Creates the up and down scripts of a migration |
| `forge migrate` | Applies pending migrations (also `migrate up`) |
| `forge migrate:status` | Shows which migrations are applied (also `migrate status`) |
| `forge migrate:rollback` | Reverts the last migration; `--steps <n>` reverts more |
| `forge routes` | Lists the routes of the application |
| `forge openapi:generate` | Writes `openapi.json`; `--output -` prints it |

The generators add code above the `// forge:...` comments of a project made with
`forge new`; without them they print what to add. Migration commands support
PostgreSQL and MySQL and read `database.url` from `forge.toml`, or `DATABASE_URL`.

`routes` and `openapi:generate` build the application and run it with
`FORGEAPI_INTROSPECT` set, so it reports its routes instead of listening.
