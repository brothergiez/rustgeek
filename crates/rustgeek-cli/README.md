# rustgeek-cli

The `geek` command line tool of [RustGeek](https://github.com/brothergiez/rustgeek).

## Install

```bash
cargo install rustgeek-cli --version 1.2.5
```

`rustgeek-cli` is the command line tool. An application depends on `rustgeek`
and the feature crates. See [Install each crate](../../docs/wiki/Install.md).

```bash
geek new my-api
cd my-api
geek serve
```

| Command | What it does |
|---|---|
| `geek new <name>` | Creates a project; `--path <checkout>` depends on a local RustGeek |
| `geek upgrade` | Updates untouched generated files; `--dry-run` shows the plan, `--adopt` records an older project |
| `geek serve`, `build`, `test`, `check` | Runs the matching cargo command; extra arguments are passed on |
| `geek make:controller <name>` | Creates a controller and registers its routes |
| `geek make:service <name>` | Creates a service and registers it in the container |
| `geek make:model <name>` | Creates a model |
| `geek make:middleware <name>` | Creates a middleware |
| `geek make:migration <name>` | Creates the up and down scripts of a migration |
| `geek make:seed <name>` | Creates `seeds/<name>.sql` |
| `geek seed` | Runs every seed; `geek seed <name>` runs one seed |
| `geek make:job <name>` | Creates a job and registers it with the worker |
| `geek queue:work` | Runs the application worker |
| `geek queue:failed` | Lists failed jobs |
| `geek queue:retry` | Retries failed jobs |
| `geek queue:forget` | Deletes failed jobs |
| `geek migrate` | Applies pending migrations (also `migrate up`) |
| `geek migrate:status` | Shows which migrations are applied (also `migrate status`) |
| `geek migrate:rollback` | Reverts the last migration; `--steps <n>` reverts more |
| `geek routes` | Lists the routes of the application |
| `geek openapi:generate` | Writes `openapi.json`; `--output -` prints it |

`geek new` writes `.geek/manifest.toml` with the template version and a hash of
each generated file. The generators add code above the `// geek:...` comments of
a project made with `geek new`; without them they print what to add. Migration
commands support PostgreSQL, MySQL, SQL Server and SQLite and read `database.url` from `geek.toml`,
or `DATABASE_URL`.

`routes` and `openapi:generate` build the application and run it with
`RUSTGEEK_INTROSPECT` set, so it reports its routes instead of listening.
