//! The migration commands. They read `[database]` from the project's
//! configuration, or `DATABASE_URL`.

use rustgeek::config::Config;
use rustgeek::database::{self, DatabaseSettings, Migrator};

use crate::Result;
use crate::project::Project;

const DIRECTORY: &str = "migrations";

/// What to do with the database.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Up,
    Status,
    Rollback(usize),
}

/// Creates an empty migration.
pub(crate) fn create(project: &Project, name: &str) -> Result<()> {
    let (up, down) = Migrator::create(project.root.join(DIRECTORY), name)?;
    let mut created = Vec::new();
    for path in [up, down] {
        let path = path.strip_prefix(&project.root).unwrap_or(&path);
        let recorded = path.to_string_lossy().replace('\\', "/");
        println!("created {recorded}");
        created.push(recorded);
    }
    let created: Vec<&str> = created.iter().map(String::as_str).collect();
    crate::manifest::record_created(&project.root, &created, "make:migration")?;
    Ok(())
}

/// Connects to the database and performs `action`.
pub(crate) fn run(project: &Project, action: Action) -> Result<()> {
    // Configuration files and `.env` are relative to the project.
    std::env::set_current_dir(&project.root)?;
    let settings = settings()?;
    let migrator = Migrator::from_dir(DIRECTORY)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let db = database::connect(&settings).await?;
        match action {
            Action::Up => {
                let applied = migrator.run(&db).await?;
                for migration in &applied {
                    println!("applied {}_{}", migration.version(), migration.name());
                }
                if applied.is_empty() {
                    println!("nothing to migrate");
                }
            }
            Action::Rollback(steps) => {
                let reverted = migrator.rollback(&db, steps).await?;
                for migration in &reverted {
                    println!("rolled back {}_{}", migration.version(), migration.name());
                }
                if reverted.is_empty() {
                    println!("nothing to roll back");
                }
            }
            Action::Status => {
                let statuses = migrator.status(&db).await?;
                for status in &statuses {
                    println!(
                        "{:<8}  {}_{}  {}",
                        status.state().to_string(),
                        status.version(),
                        status.name(),
                        status.applied_at().unwrap_or_default()
                    );
                }
                if statuses.is_empty() {
                    println!("no migrations");
                }
            }
        }
        db.close();
        Ok(())
    })
}

pub(crate) fn settings() -> Result<DatabaseSettings> {
    let mut settings: DatabaseSettings = Config::load()?.get_or_default("database")?;
    if settings.url.expose().is_empty() {
        let url = std::env::var("DATABASE_URL").unwrap_or_default();
        if url.is_empty() {
            return Err("set DATABASE_URL, or `database.url` in geek.toml".into());
        }
        settings.url = DatabaseSettings::new(url).url;
    }
    Ok(settings)
}
