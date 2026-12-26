# Command line tool

`geek` creates projects and works on them. Install it with
`cargo install rustgeek-cli --version 1.2.5`.

Run commands from the project directory, where `Cargo.toml` is.

## Projects

### `geek new <name>`

Creates a project in a new directory. Names follow Cargo's rules: letters,
digits, `-` and `_`.

| Option | Effect |
|---|---|
| `--path <checkout>` | Depends on the `rustgeek` crate of a local checkout instead of crates.io |

`geek new` also writes `.geek/manifest.toml`. It records the template version
and a hash of every file the generator wrote. Commit that file. `geek make:*`
adds the files it creates, and updates a hash only when the file had not been
edited.

### `geek upgrade`

Brings a project up to the scaffold of this CLI. A file is rewritten only when
its hash still matches the manifest. An edited file is left as it is, and the
command stops so you can update that file yourself.

| Option | Effect |
|---|---|
| `--dry-run` | Shows the changes and writes nothing |
| `--adopt` | Records a manifest for a project created before `geek` wrote one |

`--adopt` is for an older project. It does not rewrite source files. A scaffold
file that no longer matches stays untouched, and `geek upgrade` reports it.

### `geek serve`, `geek build`, `geek test`, `geek check`

Run `cargo run`, `cargo build`, `cargo test` and `cargo check`. Extra arguments
are passed to Cargo:

```bash
geek build --release
geek test -- --nocapture
geek serve -- --some-argument-for-your-app
```

## Generators

| Command | Creates | Registers in |
|---|---|---|
| `geek make:controller <Name>` | `src/controllers/<name>.rs` | `src/controllers/mod.rs`, `src/routes.rs` |
| `geek make:service <Name>` | `src/services/<name>.rs` | `src/services/mod.rs` (as a singleton) |
| `geek make:model <Name>` | `src/models/<name>.rs` | `src/models/mod.rs` |
| `geek make:middleware <Name>` | `src/middleware/<name>.rs` | `src/middleware/mod.rs` |
| `geek make:migration <name>` | `migrations/<timestamp>_<name>.up.sql` and `.down.sql` | |
| `geek make:seed <name>` | `seeds/<name>.sql` | |
| `geek make:job <Name>` | `src/jobs/<name>.rs` | `src/jobs/mod.rs` |

`UserController`, `user_controller` and `user-controller` all produce
`UserController`. Names must be valid Rust identifiers once converted, and a path
such as `../escape` is refused.

The generators insert their lines above the `// geek:modules`,
`// geek:controllers` and `// geek:services` comments. In a project that does not
have these comments, the files are still created and the command prints the
lines to add yourself.

## Migrations

| Command | What it does |
|---|---|
| `geek migrate` or `geek migrate up` | Applies every pending migration |
| `geek migrate:status` or `geek migrate status` | Shows which migrations are applied and which are pending |
| `geek migrate:rollback` or `geek migrate rollback` | Reverts the latest migration |
| `geek migrate:rollback --steps <n>` | Reverts the latest `n` migrations |

These commands work with PostgreSQL, MySQL, SQL Server and SQLite. The connection comes from
`database.url` in `geek.toml`, or from `DATABASE_URL` when that is empty:

```bash
DATABASE_URL=postgres://app:secret@localhost/app geek migrate
```

`geek migrate` also reads `.env`, like the application. See
[Databases](Databases.md#migrations) for the migration files.

## Seeds

| Command | What it does |
|---|---|
| `geek make:seed <name>` | Creates `seeds/<name>.sql` |
| `geek seed` | Runs every seed in file-name order |
| `geek seed <name>` | Runs one seed |

Seed commands use the same database URL as migrations. See
[Databases](Databases.md#seeds).

## Queues

| Command | What it does |
|---|---|
| `geek make:job <name>` | Creates a job and registers it with the worker |
| `geek queue:work` | Runs the application worker |
| `geek queue:failed` | Lists failed jobs |
| `geek queue:retry` | Retries every failed job; pass an id to retry one |
| `geek queue:forget` | Deletes every failed job; pass an id to delete one |

These commands read `[queue]` from `geek.toml`. `sync` runs jobs during
dispatch, so `queue:work` exits at once. `database` uses the same URL as
migrations. `redis` uses `queue.url` or `REDIS_URL`. `sqs` uses `queue.region`,
`queue.queue_url`, `queue.access_key` and `queue.secret_key`. Failed SQS jobs
are listed from the database, so set `DATABASE_URL` as well.

`geek queue:work` runs `cargo run` with `RUSTGEEK_QUEUE_WORK=1`. Use it while
developing. In production, start the release binary with that variable instead.
See [Running the worker in production](Jobs.md#running-the-worker-in-production).

## Inspection

### `geek routes`

Lists every route with its methods, path, name and whether it requires
authentication.

### `geek openapi:generate`

Writes the OpenAPI document to `openapi.json`. `--output <file>` chooses another
file, and `--output -` prints it.

Both commands build the application and run it with the `RUSTGEEK_INTROSPECT`
environment variable, so the application reports its routes and exits instead of
listening.
