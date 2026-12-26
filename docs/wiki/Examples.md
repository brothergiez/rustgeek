# Examples

The repository contains complete applications in [`examples/`](../../examples).
Run them from the repository root.

| Example | Shows | Run |
|---|---|---|
| [`hello-world`](../../examples/hello-world) | The smallest API | `cargo run -p hello-world` |
| [`crud-api`](../../examples/crud-api) | Users CRUD with route groups, built-in and custom middleware, validation, `geek.toml`, profiles and an API key | `cargo run -p crud-api` |
| [`layered-api`](../../examples/layered-api) | A library catalog in layers: repositories behind traits, services, controllers with macros, dependency injection, derived validation, domain errors and OpenAPI | `cargo run -p layered-api` |
| [`tasks-api`](../../examples/tasks-api) | PostgreSQL: migrations, the query builder and raw SQL, a transaction, constraint errors as `404`/`409`, a health check | `docker compose -f examples/tasks-api/docker-compose.yml up -d && cargo run -p tasks-api` |
| [`media-api`](../../examples/media-api) | Uploads, a background job, a scheduled cleanup, response caching, server-sent events and a WebSocket; Redis optional with `REDIS_URL` | `cargo run -p media-api` |
| [`authentication`](../../examples/authentication) | Registration, login, refresh token rotation, roles and permissions, ownership checks, API keys, CORS and rate limiting | `ADMIN_EMAIL=admin@example.com ADMIN_PASSWORD=change-me-please cargo run -p authentication` |

Each example listens on <http://127.0.0.1:3000>, and its module documentation
lists the `curl` commands to try.

## Which example to read

- Starting a project: `crud-api` for routing and validation, then `layered-api`
  for the structure that a generated project uses.
- Adding a database: `tasks-api`.
- Adding accounts: `authentication`.
- Uploads, jobs or realtime: `media-api`.

## Standalone application

[rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample) is a
separate project that depends on the published `rustgeek` crate. It follows the
layout written by `geek new`: controllers, services, repositories, requests and
models. It uses MySQL, migrations, seeds, registration, login, refresh tokens,
`/health`, `/health/live`, `/health/ready`, OpenAPI and in-process tests.

```bash
git clone https://github.com/brothergiez/rustgeek-api-sample.git
cd rustgeek-api-sample
# set DATABASE_URL and JWT_SECRET in .env
geek migrate
geek seed
geek serve
```

The sample README lists the `curl` commands for register, login, the current
user and the admin user list.
