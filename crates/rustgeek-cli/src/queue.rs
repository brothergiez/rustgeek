//! Queue commands. The connection comes from `[queue]`, like the application.

use rustgeek::config::Config;
use rustgeek::jobs::{self, Queue};

use crate::Result;
use crate::project::Project;

/// Runs the application worker.
pub(crate) fn work(project: &Project, args: &[String]) -> Result<std::process::ExitCode> {
    std::env::set_current_dir(&project.root)?;
    let config = Config::load()?;
    let settings: jobs::QueueSettings = config.get_or_default("queue")?;
    if settings.connection.is_empty() || settings.connection == "sync" {
        println!("sync connection runs jobs during dispatch; nothing to work");
        return Ok(std::process::ExitCode::SUCCESS);
    }
    let status = project
        .command("run", args)
        .env("RUSTGEEK_QUEUE_WORK", "1")
        .status()?;
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    Ok(std::process::ExitCode::from(code.unwrap_or(1)))
}

/// Lists failed jobs.
pub(crate) fn failed(project: &Project) -> Result<()> {
    block_on(project, async {
        let queue = open(project).await?;
        let jobs = queue.failed(50).await?;
        if jobs.is_empty() {
            println!("no failed jobs");
        }
        for job in jobs {
            println!("{}  {}  {}", job.id, job.name, job.error);
        }
        Ok(())
    })
}

/// Retries one failed job, or every failed job.
pub(crate) fn retry(project: &Project, id: Option<&str>) -> Result<()> {
    let id = id.map(str::to_owned);
    block_on(project, async move {
        let queue = open(project).await?;
        match id {
            Some(id) => {
                if queue.retry(&id).await? {
                    println!("retried {id}");
                } else {
                    return Err(format!("no failed job `{id}`").into());
                }
            }
            None => {
                let jobs = queue.failed(500).await?;
                if jobs.is_empty() {
                    println!("no failed jobs");
                }
                for job in jobs {
                    if queue.retry(&job.id).await? {
                        println!("retried {}", job.id);
                    }
                }
            }
        }
        Ok(())
    })
}

/// Deletes one failed job, or every failed job.
pub(crate) fn forget(project: &Project, id: Option<&str>) -> Result<()> {
    let id = id.map(str::to_owned);
    block_on(project, async move {
        let queue = open(project).await?;
        match id {
            Some(id) => {
                if queue.forget(&id).await? {
                    println!("forgot {id}");
                } else {
                    return Err(format!("no failed job `{id}`").into());
                }
            }
            None => {
                let jobs = queue.failed(500).await?;
                if jobs.is_empty() {
                    println!("no failed jobs");
                }
                for job in jobs {
                    if queue.forget(&job.id).await? {
                        println!("forgot {}", job.id);
                    }
                }
            }
        }
        Ok(())
    })
}

fn block_on(project: &Project, work: impl std::future::Future<Output = Result<()>>) -> Result<()> {
    std::env::set_current_dir(&project.root)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(work)
}

async fn open(project: &Project) -> Result<Queue> {
    let _ = project;
    let config = Config::load()?;
    let settings: jobs::QueueSettings = config.get_or_default("queue")?;
    if settings.connection == "sqs" {
        let database: rustgeek::database::DatabaseSettings = config.get_or_default("database")?;
        if database.url.expose().is_empty()
            && std::env::var("DATABASE_URL").unwrap_or_default().is_empty()
        {
            return Err(
                "SQS failed jobs are listed from the database; set DATABASE_URL, or `database.url`"
                    .into(),
            );
        }
    }
    jobs::connect(&config)
        .await
        .map_err(|error| error.to_string().into())
}
