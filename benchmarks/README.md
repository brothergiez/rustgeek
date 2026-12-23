# Benchmarks

Two kinds of measurement:

- **Request path** (Criterion, `crates/forgeapi/benches`): the time ForgeApi
  itself spends on a request, in process and without sockets.
- **Load comparison** (`benchmarks/run.sh`): throughput and latency over HTTP
  of equivalent servers built with ForgeApi, Axum, Actix Web, Fastify and
  ASP.NET Core.

Numbers depend on the machine, and these come from a developer laptop-class
desktop that was not dedicated to benchmarking. Run them on your own hardware
before drawing conclusions.

## Environment

| | |
|---|---|
| Date | 2026-12-23 |
| CPU | Intel Core i5-9500, 6 cores at 3.0 GHz |
| Memory | 16 GB |
| OS | macOS 15.3.1 |
| Rust | 1.100.1, release profile with thin LTO and one codegen unit |
| Versions | hyper 1.13.1, tokio 1.55.0, Axum 0.8.9, Actix Web 4.24.2, Fastify 5.12.10 on Node.js 24.22.1, ASP.NET Core 9.0.8 |
| Load generator | oha 1.17.0, on the same machine as the servers |
| Also running | an IDE and several idle Docker containers |

## Request path

```console
$ FORGEAPI_BENCH_POSTGRES_URL=postgres://user:password@localhost:5432/db \
    cargo bench -p forgeapi --features auth,postgres
```

The times include building the request and reading the response body.

| Benchmark | Time |
|---|---|
| Static response, one route | 2.0 µs |
| Static route among 200 | 2.5 µs |
| Route with two typed parameters | 3.2 µs |
| Four built-in middleware (metrics, request ID, logger without a subscriber, security headers) | 5.6 µs |
| JWT (HS256) verification and a role guard | 9.1 µs |
| Serializing 100 items to JSON | 12.9 µs |
| Deserializing 1,000 items from JSON | 710 µs |
| 1 MiB response body (not copied) | 2.3 µs |
| 1 MiB request body (buffered, not copied) | 3.1 µs |
| 1,000 concurrent requests on 6 cores | 1.8 ms, about 550,000 requests per second |
| PostgreSQL query per request, database in a local container | 690 µs |

Deserialization is dominated by allocating the 4,000 strings and vectors of the
result, which is slow with the macOS allocator.

## Load comparison

```console
$ cargo install oha
$ benchmarks/run.sh > results.tsv
```

Every server answers the same four requests, over 128 keep-alive connections,
with logging off:

- `plaintext`: `GET` returning `Hello, World!`
- `json`: `GET` returning `{"message":"Hello, World!"}`
- `path`: `GET /users/{id}` with a numeric path parameter
- `post-json`: `POST` of 20 objects, parsed and returned

Each scenario runs for 15 seconds after a 5 second warm-up, three times, with
the servers taking turns. The table shows the median of the three runs. The
ForgeApi server keeps its default safeguards: request timeout, panic isolation,
body limit, connection limit and read, write and idle timeouts. Node.js runs one
worker per core; the other servers use all cores by themselves.

Requests per second (lowest to highest run):

| Scenario | ForgeApi | Axum | Actix Web | ASP.NET Core | Fastify |
|---|---|---|---|---|---|
| plaintext | 95,500 (89–124k) | 133,100 (101–139k) | 105,100 (78–150k) | 107,500 (78–126k) | 49,800 (38–62k) |
| json | 112,400 (89–118k) | 118,600 (89–128k) | 107,200 (72–132k) | 99,100 (71–124k) | 49,600 (39–59k) |
| path | 106,600 (90–112k) | 118,300 (87–131k) | 108,500 (90–130k) | 105,500 (77–126k) | 47,600 (42–55k) |
| post-json | 70,100 (57–76k) | 40,000 (37–57k) | 67,700 (61–87k) | 59,300 (58–67k) | 31,700 (29–39k) |

Latency in milliseconds, median (p50) and 99th percentile (p99):

| Scenario | ForgeApi | Axum | Actix Web | ASP.NET Core | Fastify |
|---|---|---|---|---|---|
| plaintext | 0.56 / 15.5 | 0.44 / 13.5 | 0.25 / 12.7 | 1.04 / 3.4 | 1.17 / 34.8 |
| json | 0.60 / 11.1 | 0.50 / 11.0 | 0.24 / 11.6 | 1.11 / 3.7 | 1.21 / 38.2 |
| path | 0.62 / 11.9 | 0.50 / 11.1 | 0.23 / 11.2 | 1.03 / 3.9 | 1.21 / 40.5 |
| post-json | 1.35 / 10.6 | 2.42 / 13.5 | 0.59 / 28.9 | 1.64 / 9.7 | 2.15 / 38.2 |

All requests succeeded.

What these numbers support:

- The runs of one server differ by up to about 40% on this machine, so smaller
  differences between ForgeApi, Axum, Actix Web and ASP.NET Core mean nothing
  here.
- ForgeApi is in the same range as the other native servers. Its median for
  `plaintext` was the lowest of them, and for `post-json` the highest.
- Since a request costs ForgeApi a few microseconds, socket system calls
  dominate these measurements. A sampling profile of the `plaintext` load shows
  the same.
