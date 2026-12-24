//! The seed commands. They use the same database settings as migrations.

use rustgeek::database::{self, Seeder};

use crate::Result;
use crate::migrate;
use crate::project::Project;

const DIRECTORY: &str = "seeds";

/// Creates an empty seed script.
pub(crate) fn create(project: &Project, name: &str) -> Result<()> {
    let path = Seeder::create(project.root.join(DIRECTORY), name)?;
    let path = path.strip_prefix(&project.root).unwrap_or(&path);
    println!("created {}", path.display());
    let recorded = path.to_string_lossy().replace('\\', "/");
    crate::manifest::record_created(&project.root, &[recorded.as_str()], "make:seed")?;
    Ok(())
}

/// Runs every seed, or one seed when `name` is set.
pub(crate) fn run(project: &Project, name: Option<&str>) -> Result<()> {
    std::env::set_current_dir(&project.root)?;
    let settings = migrate::settings()?;
    let directory = project.root.join(DIRECTORY);
    if !directory.is_dir() {
        return Err("no seeds directory; create one with `geek make:seed <name>`".into());
    }
    let seeder = Seeder::from_dir(&directory)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let db = database::connect(&settings).await?;
        match name {
            Some(name) => {
                seeder.run_named(&db, name).await?;
                println!("seeded {name}");
            }
            None => {
                let ran = seeder.run(&db).await?;
                for seed in &ran {
                    println!("seeded {seed}");
                }
                if ran.is_empty() {
                    println!("nothing to seed");
                }
            }
        }
        db.close();
        Ok(())
    })
}
