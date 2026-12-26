# Background jobs and scheduling

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["jobs"] }
rustgeek-jobs = "=1.2.1"
```

Use a job for work that should not hold up a response: sending mail, resizing
uploads, calling slow third parties.

## Defining a job

A job is a serializable type. It says what to do and how often to try.

```rust
use rustgeek::jobs::{BoxError, Job, JobContext};

#[derive(Serialize, Deserialize)]
struct SendWelcome {
    user_id: u64,
}

impl Job for SendWelcome {
    const NAME: &'static str = "send_welcome";
    const MAX_ATTEMPTS: u32 = 5;

    async fn handle(self, ctx: JobContext) -> Result<(), BoxError> {
        let mailer = ctx.resolve::<Mailer>()?; // from the service container
        mailer.welcome(self.user_id).await?;
        Ok(())
    }
}
```

Keep jobs small: store identifiers, and load the current data when the job
runs.

## Queues

| Queue | Create it with | Survives a restart | Shared between processes |
|---|---|---|---|
| Sync | `Queue::sync()` | the job runs during dispatch | no |
| Memory | `Queue::memory()` | no | no |
| PostgreSQL or MySQL 8 | `Queue::new(DatabaseQueue::new(db))` | yes | yes |
| Redis | `redis.queue()` | depends on Redis persistence | yes |
| SQS | `Queue::new(rustgeek::cloud::SqsQueue::new(sqs))` | yes | yes |

SQL Server and SQLite are database drivers, and the database job queue is not
available there. Use PostgreSQL, MySQL, Redis, SQS or the sync queue for jobs.

A generated project reads the connection from `[queue]` in `geek.toml`:

```toml
[queue]
connection = "sync"   # sync, memory, database, redis or sqs
name = "default"
```

```rust
let queue = rustgeek::jobs::connect(&config).await?;
queue.dispatch(&SendWelcome { user_id: 42 }).await?;
```

`sync` runs the job in the process that dispatched it, ignores a delay, and
returns a failure to the caller. The other connections store the job for a
worker.

```rust
use rustgeek::jobs::{DatabaseQueue, Queue};

// Database queue: create its table once, for example in a migration step at startup.
let store = DatabaseQueue::new(db.clone());
store.install().await?;
let queue = Queue::new(store);
```

The database queue uses the `geek_jobs` table.

## Dispatching

```rust
use std::time::Duration;

queue.dispatch(&SendWelcome { user_id: 42 }).await?;
queue.dispatch_in(&SendWelcome { user_id: 7 }, Duration::from_secs(3600)).await?;
```

A handler can dispatch jobs by taking the queue from state or the container.

## Running workers

```rust
use rustgeek::jobs::Worker;
use rustgeek::lifecycle::shutdown_signal;

let service = app.try_into_service()?; // checks the container, as run() does
let worker = Worker::new(queue.clone())
    .services(service.container())
    .register::<SendWelcome>()
    .concurrency(8);

let server = rustgeek::server::Server::bind("127.0.0.1:3000", Default::default()).await?;
let (served, ()) = tokio::join!(
    server.serve(service),
    worker.run(shutdown_signal()),
);
served?;
```

The worker above shares the process with the server. A generated project also
runs it with `geek queue:work`, after `geek make:job` has registered the job.

```bash
geek make:job SendWelcome
geek queue:work
geek queue:failed
geek queue:retry
geek queue:forget <id>
```

`geek queue:work` does nothing while the connection is `sync`, because those
jobs already ran during dispatch.

## Running the worker in production

`geek queue:work` is the development command. It loads `[queue]`, then runs
`cargo run` with `RUSTGEEK_QUEUE_WORK=1`. A generated `src/main.rs` checks that
variable:

```rust
if std::env::var_os("RUSTGEEK_QUEUE_WORK").is_some() {
    return my_api::jobs::work(config, queue).await;
}
my_api::app::build(config, queue)?.run().await?;
```

Without the variable, the same binary serves HTTP. With it, `jobs::work` builds
the application, registers the jobs, and runs the worker until `Ctrl+C` or
`SIGTERM`. On shutdown the worker stops reserving jobs and waits up to 30
seconds for jobs already running. Jobs that do not finish in that time stay
unacknowledged and run again.

A separate worker process needs a queue that other processes can see:

| Connection | Separate worker |
|---|---|
| `database` | Yes. PostgreSQL or MySQL, same URL as the API. `connect` creates `geek_jobs`. |
| `redis` | Yes. `queue.url` or `REDIS_URL`. |
| `sqs` | Yes. The SQS settings, plus `DATABASE_URL` so failed jobs can be listed. |
| `memory` | No. The jobs live in the process that dispatched them. |
| `sync` | No worker. The job already ran during dispatch. |

Build the release binary, and put `geek.toml`, the profile overlay and the
environment next to the directory the process starts in. `Config::load()` reads
them from the working directory.

```bash
cargo build --release --locked
```

```toml
# geek.production.toml
[queue]
connection = "database"
name = "default"

[logging]
level = "info"
format = "json"
```

Start the worker with the release binary:

```bash
GEEK_PROFILE=production RUSTGEEK_QUEUE_WORK=1 ./target/release/my-api
```

The HTTP server is the same binary without `RUSTGEEK_QUEUE_WORK`. Both
processes must load the same `[queue]` name and connection. Several worker
processes may share one queue.

### systemd

Install the binary and configuration under `/opt/my-api`, owned by the service
user. The HTTP unit and the worker unit differ only by
`RUSTGEEK_QUEUE_WORK`.

`/etc/systemd/system/my-api.service`:

```ini
[Unit]
Description=My API
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=my-api
Group=my-api
WorkingDirectory=/opt/my-api
Environment=GEEK_PROFILE=production
EnvironmentFile=-/opt/my-api/.env
ExecStart=/opt/my-api/my-api
Restart=on-failure
RestartSec=3
KillSignal=SIGTERM
TimeoutStopSec=40

[Install]
WantedBy=multi-user.target
```

`/etc/systemd/system/my-api-worker.service`:

```ini
[Unit]
Description=My API queue worker
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=my-api
Group=my-api
WorkingDirectory=/opt/my-api
Environment=GEEK_PROFILE=production
Environment=RUSTGEEK_QUEUE_WORK=1
EnvironmentFile=-/opt/my-api/.env
ExecStart=/opt/my-api/my-api
Restart=on-failure
RestartSec=3
KillSignal=SIGTERM
TimeoutStopSec=40

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now my-api my-api-worker
sudo journalctl -u my-api-worker -f
```

`TimeoutStopSec=40` is longer than the worker drain, which defaults to 30
seconds. systemd sends `SIGTERM`, and the worker finishes the jobs already in
progress. The production server does not need `geek` or `cargo`.

A container runs the worker the same way: the same image, the same
configuration, and `RUSTGEEK_QUEUE_WORK=1` on the worker container. Give the
worker a stop grace period longer than 30 seconds.

The deployment checklist is in [Deployment](Deployment.md#queue-worker).

- A job that fails, panics or times out is retried with exponential backoff, up
  to `MAX_ATTEMPTS`.
- Return `Permanent::new(error)` to give up without retrying, for example when
  the data no longer exists.
- Jobs that used all attempts are kept as failed jobs:

  ```rust
  for job in queue.failed(50).await? { /* inspect */ }
  queue.retry(id).await?;
  queue.forget(id).await?;
  ```

- Delivery is **at least once**: a job can run twice, for example when a worker
  stops after doing the work but before acknowledging it. Make jobs safe to
  repeat, for instance by checking whether the mail was already sent.

## Scheduled tasks

```rust
use std::time::Duration;
use rustgeek::jobs::Scheduler;

let scheduler = Scheduler::new()
    .single_instance(redis.cache()) // when several instances run, only one runs each occurrence
    .every("heartbeat", Duration::from_secs(30), || async { Ok(()) })
    .cron("nightly-report", "0 2 * * mon-fri", {
        let queue = queue.clone();
        move || {
            let queue = queue.clone();
            async move {
                queue.dispatch(&NightlyReport).await?;
                Ok(())
            }
        }
    })?;

scheduler.run(rustgeek::lifecycle::shutdown_signal()).await;
```

- Cron expressions have five fields (minute, hour, day of month, month, day of
  week) and are evaluated in **UTC**.
- A task never overlaps with itself: the next run waits for the previous one.
- A scheduled task is not retried. For work that must complete, let the task
  dispatch a job.

The [`media-api`](../../examples/media-api) example processes uploads in a job
and runs a scheduled cleanup.
