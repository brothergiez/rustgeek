# Background jobs and scheduling

```toml
[dependencies]
rustgeek = { version = "1", features = ["jobs"] }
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
