//! Database seeds.
//!
//! A seed is a SQL script in one directory. Files run in file-name order, so
//! `01_users.sql` runs before `02_posts.sql`. Unlike migrations, a seed can run
//! again. Write inserts that are safe to repeat, or clear the rows first.
//!
//! ```text
//! seeds/
//! ├── 01_users.sql
//! └── 02_posts.sql
//! ```

use std::path::{Path, PathBuf};

use crate::database::Database;
use crate::error::DbError;

/// One SQL seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    name: String,
    sql: String,
}

impl Seed {
    /// Creates a seed named `name` that runs `sql`.
    pub fn new(name: impl Into<String>, sql: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            sql: sql.into(),
        }
    }

    /// The seed name, such as `users`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The SQL script.
    pub fn sql(&self) -> &str {
        &self.sql
    }
}

/// Loads and runs seed scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seeder {
    seeds: Vec<Seed>,
}

impl Seeder {
    /// Creates a seeder without seeds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a seed. Later seeds run after earlier ones.
    #[must_use]
    pub fn seed(mut self, seed: Seed) -> Self {
        self.seeds.push(seed);
        self
    }

    /// Loads the `.sql` files of `dir`, in file-name order.
    pub fn from_dir(dir: impl AsRef<Path>) -> Result<Self, DbError> {
        let dir = dir.as_ref();
        let entries = std::fs::read_dir(dir).map_err(|error| {
            DbError::migration(format!(
                "cannot read seeds directory {}: {error}",
                dir.display()
            ))
        })?;
        let mut files = Vec::new();
        for entry in entries {
            let path = entry
                .map_err(|error| DbError::migration(error.to_string()))?
                .path();
            let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(name) = file.strip_suffix(".sql") else {
                continue;
            };
            check_name(name)?;
            let sql = std::fs::read_to_string(&path).map_err(|error| {
                DbError::migration(format!("cannot read {}: {error}", path.display()))
            })?;
            files.push((file.to_owned(), Seed::new(name, sql)));
        }
        files.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(Self {
            seeds: files.into_iter().map(|(_, seed)| seed).collect(),
        })
    }

    /// The loaded seeds, in run order.
    pub fn seeds(&self) -> &[Seed] {
        &self.seeds
    }

    /// Creates an empty seed script and returns its path.
    pub fn create(dir: impl AsRef<Path>, name: &str) -> Result<PathBuf, DbError> {
        let name = normalize(name)?;
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir).map_err(|error| {
            DbError::migration(format!("cannot create {}: {error}", dir.display()))
        })?;
        let path = dir.join(format!("{name}.sql"));
        if path.exists() {
            return Err(DbError::migration(format!(
                "seed {} already exists",
                path.display()
            )));
        }
        std::fs::write(&path, "-- Write the seed here.\n").map_err(|error| {
            DbError::migration(format!("cannot write {}: {error}", path.display()))
        })?;
        Ok(path)
    }

    /// Runs every seed in order and returns their names.
    pub async fn run(&self, db: &Database) -> Result<Vec<String>, DbError> {
        let mut ran = Vec::new();
        for seed in &self.seeds {
            self.apply(db, seed).await?;
            ran.push(seed.name.clone());
        }
        Ok(ran)
    }

    /// Runs the seed called `name`.
    pub async fn run_named(&self, db: &Database, name: &str) -> Result<(), DbError> {
        let name = normalize(name)?;
        let seed = self
            .seeds
            .iter()
            .find(|seed| seed.name == name)
            .ok_or_else(|| DbError::migration(format!("seed `{name}` was not found")))?;
        self.apply(db, seed).await
    }

    async fn apply(&self, db: &Database, seed: &Seed) -> Result<(), DbError> {
        let sql = seed.sql.clone();
        db.transaction(move |tx| {
            Box::pin(async move {
                tx.batch(&sql).await?;
                Ok::<_, DbError>(())
            })
        })
        .await?;
        tracing::info!(name = %seed.name, "applied seed");
        Ok(())
    }
}

fn normalize(name: &str) -> Result<String, DbError> {
    let name = name.trim().replace([' ', '-'], "_").to_lowercase();
    check_name(&name)?;
    Ok(name)
}

fn check_name(name: &str) -> Result<(), DbError> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    if valid {
        Ok(())
    } else {
        Err(DbError::migration(format!(
            "invalid seed name `{name}`: use letters, digits and underscores"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::PoolOptions;
    use crate::testing::{MockDriver, MockState};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("geek-seed-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_seeds_in_file_name_order() {
        let dir = temp_dir("order");
        std::fs::write(
            dir.join("02_posts.sql"),
            "INSERT INTO posts DEFAULT VALUES;",
        )
        .unwrap();
        std::fs::write(
            dir.join("01_users.sql"),
            "INSERT INTO users DEFAULT VALUES;",
        )
        .unwrap();
        std::fs::write(dir.join("readme.txt"), "ignore").unwrap();
        let seeder = Seeder::from_dir(&dir).unwrap();
        let names: Vec<_> = seeder.seeds().iter().map(Seed::name).collect();
        assert_eq!(names, ["01_users", "02_posts"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn creates_a_seed_file() {
        let dir = temp_dir("create");
        let path = Seeder::create(&dir, "Users").unwrap();
        assert_eq!(path.file_name().unwrap(), "users.sql");
        assert!(Seeder::create(&dir, "users").is_err());
        assert!(Seeder::create(&dir, "../escape").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn runs_each_seed_in_a_transaction() {
        let state = MockState::new();
        let db = Database::new(MockDriver::new(state.clone()), PoolOptions::new());
        let seeder = Seeder::new()
            .seed(Seed::new("users", "INSERT INTO users DEFAULT VALUES;"))
            .seed(Seed::new("posts", "INSERT INTO posts DEFAULT VALUES;"));
        let ran = seeder.run(&db).await.unwrap();
        assert_eq!(ran, ["users", "posts"]);
        let log = state.log().join("\n");
        assert!(log.contains("INSERT INTO users"), "{log}");
        assert!(log.contains("INSERT INTO posts"), "{log}");
        assert!(log.contains("BEGIN"), "{log}");
    }
}
