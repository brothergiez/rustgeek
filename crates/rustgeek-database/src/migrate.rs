//! SQL migrations.
//!
//! Migrations are versioned SQL scripts applied in version order and recorded in
//! a history table (`geek_migrations` by default) with a checksum, so edited or
//! missing migrations are detected. A database lock prevents two processes from
//! migrating at the same time.
//!
//! On disk, a migration is a pair of files in one directory:
//!
//! ```text
//! migrations/
//! ├── 20261222140000_create_users.up.sql
//! ├── 20261222140000_create_users.down.sql
//! └── 20261223090000_add_user_roles.sql      (up only, cannot be rolled back)
//! ```
//!
//! On PostgreSQL every migration runs in a transaction, unless its script
//! contains the line `-- geek:no-transaction` (for example for
//! `CREATE INDEX CONCURRENTLY`). MySQL commits DDL implicitly, so a failed
//! migration may be partially applied there.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::database::Database;
use crate::dialect::Dialect;
use crate::driver::Connection;
use crate::error::DbError;
use crate::pool::PooledConnection;
use crate::statement::Statement;
use crate::value::Value;

const NO_TRANSACTION: &str = "-- geek:no-transaction";
const DEFAULT_TABLE: &str = "geek_migrations";

/// One versioned migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    version: i64,
    name: String,
    up: String,
    down: Option<String>,
}

impl Migration {
    /// Creates a migration applying `up`.
    ///
    /// ```
    /// use rustgeek_database::migrate::Migration;
    ///
    /// let migration = Migration::new(
    ///     20261222140000,
    ///     "create_users",
    ///     "CREATE TABLE users (id BIGSERIAL PRIMARY KEY, email TEXT NOT NULL UNIQUE)",
    /// )
    /// .down("DROP TABLE users");
    /// assert!(migration.is_reversible());
    /// ```
    pub fn new(version: i64, name: impl Into<String>, up: impl Into<String>) -> Self {
        Self {
            version,
            name: name.into(),
            up: up.into(),
            down: None,
        }
    }

    /// Sets the script that reverts the migration.
    pub fn down(mut self, down: impl Into<String>) -> Self {
        self.down = Some(down.into());
        self
    }

    /// The version, typically a `YYYYMMDDHHMMSS` timestamp.
    pub fn version(&self) -> i64 {
        self.version
    }

    /// The name, such as `create_users`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The script applying the migration.
    pub fn up_sql(&self) -> &str {
        &self.up
    }

    /// The script reverting the migration, if any.
    pub fn down_sql(&self) -> Option<&str> {
        self.down.as_deref()
    }

    /// Whether the migration can be rolled back.
    pub fn is_reversible(&self) -> bool {
        self.down.is_some()
    }

    /// A checksum of the `up` script, ignoring line ending differences.
    pub fn checksum(&self) -> String {
        checksum(&self.up)
    }

    fn transactional(sql: &str) -> bool {
        !sql.lines().any(|line| line.trim() == NO_TRANSACTION)
    }
}

/// 64-bit FNV-1a of the normalized script. It detects accidental edits; it is
/// not a security measure.
fn checksum(sql: &str) -> String {
    format!("{:016x}", fnv1a(sql.replace("\r\n", "\n").trim()))
}

fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The state of a migration relative to the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrationState {
    /// Applied, and unchanged since.
    Applied,
    /// Not applied yet.
    Pending,
    /// Applied, but its script changed since.
    Modified,
    /// Applied, but no longer known to the migrator.
    Missing,
}

impl fmt::Display for MigrationState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MigrationState::Applied => "applied",
            MigrationState::Pending => "pending",
            MigrationState::Modified => "modified",
            MigrationState::Missing => "missing",
        })
    }
}

/// The status of one migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStatus {
    version: i64,
    name: String,
    state: MigrationState,
    applied_at: Option<String>,
}

impl MigrationStatus {
    /// The version.
    pub fn version(&self) -> i64 {
        self.version
    }

    /// The name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The state.
    pub fn state(&self) -> MigrationState {
        self.state
    }

    /// When the migration was applied, as reported by the database.
    pub fn applied_at(&self) -> Option<&str> {
        self.applied_at.as_deref()
    }
}

#[derive(Debug, Clone)]
struct Applied {
    name: String,
    checksum: String,
    applied_at: Option<String>,
}

/// Applies, reverts and reports migrations.
///
/// ```ignore
/// let migrator = Migrator::from_dir("migrations")?;
/// for migration in migrator.run(&db).await? {
///     tracing::info!(version = migration.version(), name = migration.name(), "migrated");
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Migrator {
    migrations: BTreeMap<i64, Migration>,
    table: String,
}

impl Default for Migrator {
    fn default() -> Self {
        Self {
            migrations: BTreeMap::new(),
            table: DEFAULT_TABLE.to_owned(),
        }
    }
}

impl Migrator {
    /// Creates a migrator without migrations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a migration, for example one embedded with `include_str!`.
    ///
    /// # Panics
    ///
    /// Panics when another migration has the same version.
    pub fn migration(mut self, migration: Migration) -> Self {
        let version = migration.version;
        if self.migrations.insert(version, migration).is_some() {
            panic!("duplicate migration version {version}");
        }
        self
    }

    /// Loads the migrations of a directory. See the [module documentation](self)
    /// for the file layout.
    pub fn from_dir(dir: impl AsRef<Path>) -> Result<Self, DbError> {
        let dir = dir.as_ref();
        let entries = std::fs::read_dir(dir).map_err(|error| {
            DbError::migration(format!(
                "cannot read migrations directory {}: {error}",
                dir.display()
            ))
        })?;

        let mut scripts: BTreeMap<i64, (String, Option<String>, Option<String>)> = BTreeMap::new();
        for entry in entries {
            let path = entry
                .map_err(|error| DbError::migration(error.to_string()))?
                .path();
            let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(stem) = file.strip_suffix(".sql") else {
                continue;
            };
            let (stem, is_down) = match stem.strip_suffix(".down") {
                Some(stem) => (stem, true),
                None => (stem.strip_suffix(".up").unwrap_or(stem), false),
            };
            let (version, name) = parse_file_stem(stem).ok_or_else(|| {
                DbError::migration(format!(
                    "invalid migration file name `{file}`, expected `<version>_<name>.up.sql`"
                ))
            })?;
            let sql = std::fs::read_to_string(&path).map_err(|error| {
                DbError::migration(format!("cannot read {}: {error}", path.display()))
            })?;

            let script = scripts
                .entry(version)
                .or_insert_with(|| (name.to_owned(), None, None));
            if script.0 != name {
                return Err(DbError::migration(format!(
                    "migration version {version} is used by `{}` and `{name}`",
                    script.0
                )));
            }
            let slot = if is_down {
                &mut script.2
            } else {
                &mut script.1
            };
            if slot.replace(sql).is_some() {
                return Err(DbError::migration(format!(
                    "migration {version} has more than one {} script",
                    if is_down { "down" } else { "up" }
                )));
            }
        }

        let mut migrator = Self::new();
        for (version, (name, up, down)) in scripts {
            let up = up.ok_or_else(|| {
                DbError::migration(format!("migration {version}_{name} has no up script"))
            })?;
            let mut migration = Migration::new(version, name, up);
            migration.down = down;
            migrator.migrations.insert(version, migration);
        }
        Ok(migrator)
    }

    /// Uses another history table than `geek_migrations`.
    pub fn table(mut self, table: impl Into<String>) -> Self {
        self.table = table.into();
        self
    }

    /// The known migrations, in version order.
    pub fn migrations(&self) -> impl ExactSizeIterator<Item = &Migration> {
        self.migrations.values()
    }

    /// Creates an empty migration pair in `dir`, versioned with the current UTC
    /// time, and returns the paths of the up and down scripts.
    pub fn create(dir: impl AsRef<Path>, name: &str) -> Result<(PathBuf, PathBuf), DbError> {
        let name = name.trim().replace([' ', '-'], "_").to_lowercase();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(DbError::migration(format!(
                "invalid migration name `{name}`: use letters, digits and underscores"
            )));
        }
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir).map_err(|error| {
            DbError::migration(format!("cannot create {}: {error}", dir.display()))
        })?;
        let version = crate::time::compact_utc_now();
        let up = dir.join(format!("{version}_{name}.up.sql"));
        let down = dir.join(format!("{version}_{name}.down.sql"));
        for (path, comment) in [
            (&up, "-- Write the migration here.\n"),
            (&down, "-- Revert the migration here.\n"),
        ] {
            std::fs::write(path, comment).map_err(|error| {
                DbError::migration(format!("cannot write {}: {error}", path.display()))
            })?;
        }
        Ok((up, down))
    }

    /// Reports the state of every known and applied migration, in version order.
    pub async fn status(&self, db: &Database) -> Result<Vec<MigrationStatus>, DbError> {
        let mut connection = db.pool().acquire().await?;
        self.ensure_table(&mut *connection, db.dialect()).await?;
        let applied = self.applied(&mut *connection, db.dialect()).await?;
        Ok(self.plan(&applied))
    }

    /// Applies every pending migration in version order and returns them.
    ///
    /// Fails without applying anything when an applied migration was modified or
    /// is missing.
    pub async fn run(&self, db: &Database) -> Result<Vec<Migration>, DbError> {
        let dialect = db.dialect();
        let mut connection = db.pool().acquire().await?;
        // Cancelled, the connection would keep the lock: close it instead.
        connection.discard();
        lock(&mut *connection, dialect, &self.table).await?;
        let result = self.run_locked(&mut *connection, dialect).await;
        self.release(&mut connection, dialect, result).await
    }

    /// Reverts the `steps` most recently applied migrations and returns them.
    ///
    /// Fails without reverting anything when one of them is unknown or has no
    /// down script.
    pub async fn rollback(&self, db: &Database, steps: usize) -> Result<Vec<Migration>, DbError> {
        let dialect = db.dialect();
        let mut connection = db.pool().acquire().await?;
        connection.discard();
        lock(&mut *connection, dialect, &self.table).await?;
        let result = self.rollback_locked(&mut *connection, dialect, steps).await;
        self.release(&mut connection, dialect, result).await
    }

    async fn run_locked(
        &self,
        connection: &mut dyn Connection,
        dialect: Dialect,
    ) -> Result<Vec<Migration>, DbError> {
        self.ensure_table(connection, dialect).await?;
        let applied = self.applied(connection, dialect).await?;
        let plan = self.plan(&applied);
        if let Some(problem) = plan.iter().find(|status| {
            matches!(
                status.state,
                MigrationState::Modified | MigrationState::Missing
            )
        }) {
            return Err(DbError::migration(format!(
                "migration {}_{} is {}; restore it before migrating",
                problem.version, problem.name, problem.state
            )));
        }

        let mut done = Vec::new();
        for status in plan
            .iter()
            .filter(|status| status.state == MigrationState::Pending)
        {
            let migration = &self.migrations[&status.version];
            self.apply(connection, dialect, migration, &migration.up, true)
                .await?;
            tracing::info!(
                version = migration.version,
                name = %migration.name,
                "applied migration"
            );
            done.push(migration.clone());
        }
        Ok(done)
    }

    async fn rollback_locked(
        &self,
        connection: &mut dyn Connection,
        dialect: Dialect,
        steps: usize,
    ) -> Result<Vec<Migration>, DbError> {
        self.ensure_table(connection, dialect).await?;
        let applied = self.applied(connection, dialect).await?;
        let mut targets = Vec::new();
        for version in applied.keys().rev().take(steps) {
            let migration = self.migrations.get(version).ok_or_else(|| {
                DbError::migration(format!(
                    "cannot roll back migration {version}: it is not known"
                ))
            })?;
            if migration.down.is_none() {
                return Err(DbError::migration(format!(
                    "cannot roll back migration {}_{}: it has no down script",
                    migration.version, migration.name
                )));
            }
            targets.push(migration);
        }

        let mut done = Vec::new();
        for migration in targets {
            let down = migration.down.as_deref().unwrap_or_default();
            self.apply(connection, dialect, migration, down, false)
                .await?;
            tracing::info!(
                version = migration.version,
                name = %migration.name,
                "rolled back migration"
            );
            done.push(migration.clone());
        }
        Ok(done)
    }

    /// Releases the migration lock. A connection that cannot release it is
    /// closed, which releases session locks.
    async fn release<T>(
        &self,
        connection: &mut PooledConnection,
        dialect: Dialect,
        result: Result<T, DbError>,
    ) -> Result<T, DbError> {
        match unlock(&mut **connection, dialect, &self.table).await {
            // A failed migration may have left a transaction open.
            Ok(()) if result.is_ok() => connection.keep(),
            Ok(()) => {}
            Err(error) => tracing::warn!(%error, "failed to release the migration lock"),
        }
        result
    }

    fn plan(&self, applied: &BTreeMap<i64, Applied>) -> Vec<MigrationStatus> {
        let mut versions: Vec<i64> = self
            .migrations
            .keys()
            .chain(applied.keys())
            .copied()
            .collect();
        versions.sort_unstable();
        versions.dedup();

        versions
            .into_iter()
            .map(|version| {
                let known = self.migrations.get(&version);
                let record = applied.get(&version);
                let state = match (known, record) {
                    (Some(migration), Some(record)) if migration.checksum() == record.checksum => {
                        MigrationState::Applied
                    }
                    (Some(_), Some(_)) => MigrationState::Modified,
                    (Some(_), None) => MigrationState::Pending,
                    (None, _) => MigrationState::Missing,
                };
                MigrationStatus {
                    version,
                    name: known.map_or_else(
                        || record.map(|record| record.name.clone()).unwrap_or_default(),
                        |migration| migration.name.clone(),
                    ),
                    state,
                    applied_at: record.and_then(|record| record.applied_at.clone()),
                }
            })
            .collect()
    }

    async fn ensure_table(
        &self,
        connection: &mut dyn Connection,
        dialect: Dialect,
    ) -> Result<(), DbError> {
        let table = dialect.quote_identifier(&self.table, false)?;
        let sql = match dialect {
            Dialect::MySql => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 version BIGINT PRIMARY KEY, \
                 name VARCHAR(255) NOT NULL, \
                 checksum VARCHAR(64) NOT NULL, \
                 applied_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6))"
            ),
            Dialect::Postgres => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 version BIGINT PRIMARY KEY, \
                 name TEXT NOT NULL, \
                 checksum TEXT NOT NULL, \
                 applied_at TIMESTAMPTZ NOT NULL DEFAULT now())"
            ),
            Dialect::Sqlite => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 version INTEGER PRIMARY KEY, \
                 name TEXT NOT NULL, \
                 checksum TEXT NOT NULL, \
                 applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)"
            ),
            Dialect::SqlServer => format!(
                "IF OBJECT_ID(N'{table}', N'U') IS NULL \
                 CREATE TABLE {table} (\
                 version BIGINT PRIMARY KEY, \
                 name NVARCHAR(255) NOT NULL, \
                 checksum NVARCHAR(64) NOT NULL, \
                 applied_at DATETIME2 NOT NULL DEFAULT SYSUTCDATETIME())"
            ),
        };
        connection.batch(&sql).await
    }

    async fn applied(
        &self,
        connection: &mut dyn Connection,
        dialect: Dialect,
    ) -> Result<BTreeMap<i64, Applied>, DbError> {
        let table = dialect.quote_identifier(&self.table, false)?;
        let statement = Statement::new(format!(
            "SELECT version, name, checksum, applied_at FROM {table} ORDER BY version"
        ));
        let rows = connection.query(&statement).await?;
        rows.into_iter()
            .map(|row| {
                let version: i64 = row.get("version")?;
                let applied = Applied {
                    name: row.get("name")?,
                    checksum: row.get("checksum")?,
                    applied_at: row.get("applied_at")?,
                };
                Ok((version, applied))
            })
            .collect()
    }

    async fn apply(
        &self,
        connection: &mut dyn Connection,
        dialect: Dialect,
        migration: &Migration,
        sql: &str,
        up: bool,
    ) -> Result<(), DbError> {
        let table = dialect.quote_identifier(&self.table, false)?;
        let record = if up {
            Statement::with_params(
                format!(
                    "INSERT INTO {table} (version, name, checksum) VALUES ({}, {}, {})",
                    dialect.placeholder(1),
                    dialect.placeholder(2),
                    dialect.placeholder(3)
                ),
                vec![
                    Value::Int(migration.version),
                    Value::from(migration.name.as_str()),
                    Value::from(migration.checksum()),
                ],
            )
        } else {
            Statement::with_params(
                format!(
                    "DELETE FROM {table} WHERE version = {}",
                    dialect.placeholder(1)
                ),
                vec![Value::Int(migration.version)],
            )
        };

        let transactional = dialect != Dialect::MySql && Migration::transactional(sql);
        let context = |error: DbError| {
            DbError::migration(format!(
                "{} {}_{}: {error}",
                if up { "applying" } else { "reverting" },
                migration.version,
                migration.name
            ))
        };

        if transactional {
            connection.batch(dialect.begin_transaction()).await?;
            let result = async {
                connection.batch(sql).await?;
                connection.execute(&record).await?;
                connection.batch("COMMIT").await
            }
            .await;
            if let Err(error) = result {
                if let Err(rollback) = connection.batch("ROLLBACK").await {
                    tracing::warn!(error = %rollback, "failed to roll back a migration");
                }
                return Err(context(error));
            }
        } else {
            connection.batch(sql).await.map_err(context)?;
            connection.execute(&record).await.map_err(context)?;
        }
        Ok(())
    }
}

fn parse_file_stem(stem: &str) -> Option<(i64, &str)> {
    let (version, name) = stem.split_once('_')?;
    if version.is_empty() || !version.bytes().all(|byte| byte.is_ascii_digit()) || name.is_empty() {
        return None;
    }
    Some((version.parse().ok()?, name))
}

/// A stable advisory lock key derived from the history table name.
fn lock_key(table: &str) -> i64 {
    (fnv1a(table) >> 1) as i64
}

async fn lock(
    connection: &mut dyn Connection,
    dialect: Dialect,
    table: &str,
) -> Result<(), DbError> {
    match dialect {
        Dialect::Postgres => {
            let statement =
                Statement::with_params("SELECT pg_advisory_lock($1)", vec![lock_key(table).into()]);
            connection.query(&statement).await.map(drop)
        }
        Dialect::MySql => {
            let statement =
                Statement::with_params("SELECT GET_LOCK(?, 300) AS locked", vec![table.into()]);
            let rows = connection.query(&statement).await?;
            match rows.first().map(|row| row.get::<Option<i64>>("locked")) {
                Some(Ok(Some(1))) => Ok(()),
                _ => Err(DbError::migration(
                    "timed out waiting for the migration lock",
                )),
            }
        }
        Dialect::Sqlite => Ok(()),
        Dialect::SqlServer => {
            let statement = Statement::with_params(
                "DECLARE @result INT; \
                 EXEC @result = sp_getapplock @Resource = @P1, @LockMode = N'Exclusive', \
                 @LockOwner = N'Session', @LockTimeout = 300000; \
                 SELECT @result AS locked",
                vec![table.into()],
            );
            let rows = connection.query(&statement).await?;
            match rows.first().map(|row| row.get::<Option<i64>>("locked")) {
                Some(Ok(Some(code))) if code >= 0 => Ok(()),
                _ => Err(DbError::migration(
                    "timed out waiting for the migration lock",
                )),
            }
        }
    }
}

async fn unlock(
    connection: &mut dyn Connection,
    dialect: Dialect,
    table: &str,
) -> Result<(), DbError> {
    let statement = match dialect {
        Dialect::Postgres => Statement::with_params(
            "SELECT pg_advisory_unlock($1)",
            vec![lock_key(table).into()],
        ),
        Dialect::MySql => Statement::with_params("SELECT RELEASE_LOCK(?)", vec![table.into()]),
        Dialect::Sqlite => return Ok(()),
        Dialect::SqlServer => Statement::with_params(
            "EXEC sp_releaseapplock @Resource = @P1, @LockOwner = N'Session'",
            vec![table.into()],
        ),
    };
    connection.query(&statement).await.map(drop)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::pool::PoolOptions;
    use crate::row::Row;
    use crate::testing::{MockDriver, MockState};

    fn database(state: &Arc<MockState>) -> Database {
        Database::new(MockDriver::new(state.clone()), PoolOptions::new())
    }

    fn history(entries: &[(i64, &str, &str)]) -> Vec<Row> {
        let columns: Arc<[String]> = ["version", "name", "checksum", "applied_at"]
            .map(str::to_owned)
            .into();
        entries
            .iter()
            .map(|&(version, name, checksum)| {
                Row::new(
                    columns.clone(),
                    vec![
                        Value::Int(version),
                        Value::from(name),
                        Value::from(checksum),
                        Value::from("2026-12-22T14:00:00Z"),
                    ],
                )
            })
            .collect()
    }

    fn migrator() -> Migrator {
        Migrator::new()
            .migration(
                Migration::new(1, "create_users", "CREATE TABLE users (id INT)")
                    .down("DROP TABLE users"),
            )
            .migration(
                Migration::new(2, "create_posts", "CREATE TABLE posts (id INT)")
                    .down("DROP TABLE posts"),
            )
    }

    fn checksum_of(version: i64) -> String {
        migrator().migrations[&version].checksum()
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "rustgeek-migrate-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn checksums_ignore_line_endings_and_surrounding_whitespace() {
        let a = Migration::new(1, "a", "CREATE TABLE t (\n  id INT\n);\n");
        let b = Migration::new(1, "a", "\r\nCREATE TABLE t (\r\n  id INT\r\n);");
        let c = Migration::new(1, "a", "CREATE TABLE t (\n  id BIGINT\n);");
        assert_eq!(a.checksum(), b.checksum());
        assert_ne!(a.checksum(), c.checksum());
        assert_eq!(a.checksum().len(), 16);
    }

    #[test]
    fn lock_keys_are_stable_and_positive() {
        assert_eq!(lock_key("geek_migrations"), lock_key("geek_migrations"));
        assert_ne!(lock_key("geek_migrations"), lock_key("other"));
        assert!(lock_key("geek_migrations") >= 0);
    }

    #[test]
    #[should_panic(expected = "duplicate migration version 1")]
    fn duplicate_versions_panic() {
        let _ = Migrator::new()
            .migration(Migration::new(1, "a", "SELECT 1"))
            .migration(Migration::new(1, "b", "SELECT 2"));
    }

    #[test]
    fn plans_compare_known_and_applied_migrations() {
        let migrator =
            migrator().migration(Migration::new(3, "seed", "INSERT INTO users VALUES (1)"));
        let applied: BTreeMap<i64, Applied> = [
            (1, "create_users", checksum_of(1)),
            (2, "create_posts", "changed".to_owned()),
            (0, "legacy", "x".to_owned()),
        ]
        .into_iter()
        .map(|(version, name, checksum)| {
            (
                version,
                Applied {
                    name: name.to_owned(),
                    checksum,
                    applied_at: Some("2026-12-22".to_owned()),
                },
            )
        })
        .collect();

        let plan = migrator.plan(&applied);
        let states: Vec<_> = plan
            .iter()
            .map(|status| (status.version(), status.name(), status.state()))
            .collect();
        assert_eq!(
            states,
            [
                (0, "legacy", MigrationState::Missing),
                (1, "create_users", MigrationState::Applied),
                (2, "create_posts", MigrationState::Modified),
                (3, "seed", MigrationState::Pending),
            ]
        );
        assert_eq!(plan[1].applied_at(), Some("2026-12-22"));
        assert_eq!(plan[3].applied_at(), None);
    }

    #[test]
    fn loads_migrations_from_a_directory() {
        let dir = temp_dir("load");
        std::fs::write(
            dir.join("2_create_posts.up.sql"),
            "CREATE TABLE posts (id INT);",
        )
        .unwrap();
        std::fs::write(dir.join("2_create_posts.down.sql"), "DROP TABLE posts;").unwrap();
        std::fs::write(
            dir.join("1_create_users.sql"),
            "CREATE TABLE users (id INT);",
        )
        .unwrap();
        std::fs::write(dir.join("README.md"), "ignored").unwrap();

        let migrator = Migrator::from_dir(&dir).unwrap();
        let loaded: Vec<_> = migrator
            .migrations()
            .map(|m| (m.version(), m.name(), m.is_reversible()))
            .collect();
        assert_eq!(
            loaded,
            [(1, "create_users", false), (2, "create_posts", true)]
        );
        assert_eq!(
            migrator.migrations().nth(1).unwrap().down_sql(),
            Some("DROP TABLE posts;")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_invalid_directories() {
        let missing = Migrator::from_dir("/definitely/not/here").unwrap_err();
        assert!(
            missing
                .to_string()
                .contains("cannot read migrations directory")
        );

        let dir = temp_dir("bad-name");
        std::fs::write(dir.join("create_users.up.sql"), "SELECT 1").unwrap();
        let error = Migrator::from_dir(&dir).unwrap_err();
        assert!(
            error.to_string().contains("invalid migration file name"),
            "{error}"
        );
        std::fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir("clash");
        std::fs::write(dir.join("1_a.up.sql"), "SELECT 1").unwrap();
        std::fs::write(dir.join("1_b.up.sql"), "SELECT 2").unwrap();
        let error = Migrator::from_dir(&dir).unwrap_err();
        assert!(error.to_string().contains("is used by"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir("down-only");
        std::fs::write(dir.join("1_a.down.sql"), "SELECT 1").unwrap();
        let error = Migrator::from_dir(&dir).unwrap_err();
        assert!(error.to_string().contains("has no up script"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_migration_templates() {
        let dir = temp_dir("create");
        let (up, down) = Migrator::create(&dir, "Create users").unwrap();
        let up_name = up.file_name().unwrap().to_str().unwrap();
        assert!(up_name.ends_with("_create_users.up.sql"), "{up_name}");
        assert_eq!(up_name.len(), "20261222140000_create_users.up.sql".len());
        assert!(down.exists());

        let migrator = Migrator::from_dir(&dir).unwrap();
        assert_eq!(migrator.migrations().len(), 1);
        assert!(Migrator::create(&dir, "drop; table").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn runs_pending_migrations_in_transactions_under_a_lock() {
        let state = MockState::new();
        state.push_rows(Vec::new());
        state.push_rows(history(&[(1, "create_users", &checksum_of(1))]));
        let db = database(&state);

        let applied = migrator().run(&db).await.unwrap();
        assert_eq!(
            applied.iter().map(Migration::version).collect::<Vec<_>>(),
            [2]
        );

        let log = state.log();
        assert_eq!(log[0], "1: query SELECT pg_advisory_lock($1)");
        assert!(log[1].starts_with("1: batch CREATE TABLE IF NOT EXISTS \"geek_migrations\""));
        assert_eq!(
            log[2],
            "1: query SELECT version, name, checksum, applied_at FROM \"geek_migrations\" ORDER BY version"
        );
        assert_eq!(
            &log[3..],
            [
                "1: batch BEGIN",
                "1: batch CREATE TABLE posts (id INT)",
                "1: execute INSERT INTO \"geek_migrations\" (version, name, checksum) VALUES ($1, $2, $3)",
                "1: batch COMMIT",
                "1: query SELECT pg_advisory_unlock($1)",
            ]
        );
    }

    #[tokio::test]
    async fn refuses_to_run_with_modified_migrations() {
        let state = MockState::new();
        state.push_rows(Vec::new());
        state.push_rows(history(&[(1, "create_users", "0000000000000000")]));
        let db = database(&state);

        let error = migrator().run(&db).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("migration 1_create_users is modified"),
            "{error}"
        );
        let log = state.log();
        assert!(!log.iter().any(|entry| entry.contains("CREATE TABLE posts")));
        assert_eq!(
            log.last().unwrap(),
            "1: query SELECT pg_advisory_unlock($1)"
        );
    }

    #[tokio::test]
    async fn failed_migrations_roll_back_and_release_the_lock() {
        let state = MockState::new();
        *state.fail_batch.lock().unwrap() = Some("posts".to_owned());
        let db = database(&state);

        let error = migrator().run(&db).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("applying 2_create_posts: query failed (42601): syntax error"),
            "{error}"
        );
        let log = state.log();
        let tail: Vec<_> = log.iter().rev().take(4).rev().cloned().collect();
        assert_eq!(
            tail,
            [
                "1: batch BEGIN",
                "1: batch CREATE TABLE posts (id INT)",
                "1: batch ROLLBACK",
                "1: query SELECT pg_advisory_unlock($1)",
            ]
        );
        assert!(log.contains(&"1: batch COMMIT".to_owned()));
    }

    #[tokio::test]
    async fn no_transaction_directive_skips_the_transaction() {
        let state = MockState::new();
        let db = database(&state);
        let sql = "-- geek:no-transaction\nCREATE INDEX CONCURRENTLY idx ON users (id)";
        Migrator::new()
            .migration(Migration::new(1, "index_users", sql))
            .run(&db)
            .await
            .unwrap();

        let log = state.log();
        assert!(!log.iter().any(|entry| entry.ends_with("batch BEGIN")));
        assert!(log.contains(&format!("1: batch {sql}")));
    }

    #[tokio::test]
    async fn rolls_back_the_latest_migrations() {
        let state = MockState::new();
        state.push_rows(Vec::new());
        state.push_rows(history(&[
            (1, "create_users", &checksum_of(1)),
            (2, "create_posts", &checksum_of(2)),
        ]));
        let db = database(&state);

        let reverted = migrator().rollback(&db, 1).await.unwrap();
        assert_eq!(
            reverted.iter().map(Migration::name).collect::<Vec<_>>(),
            ["create_posts"]
        );
        let log = state.log();
        assert!(log.contains(&"1: batch DROP TABLE posts".to_owned()));
        assert!(
            log.contains(
                &"1: execute DELETE FROM \"geek_migrations\" WHERE version = $1".to_owned()
            )
        );
        assert!(!log.iter().any(|entry| entry.contains("DROP TABLE users")));
    }

    #[tokio::test]
    async fn rollback_requires_down_scripts() {
        let state = MockState::new();
        state.push_rows(Vec::new());
        state.push_rows(history(&[(
            1,
            "seed",
            &checksum("INSERT INTO t VALUES (1)"),
        )]));
        let db = database(&state);

        let error = Migrator::new()
            .migration(Migration::new(1, "seed", "INSERT INTO t VALUES (1)"))
            .rollback(&db, 1)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("has no down script"), "{error}");
        assert!(
            !state
                .log()
                .iter()
                .any(|entry| entry.ends_with("batch BEGIN"))
        );
    }

    #[tokio::test]
    async fn reports_status() {
        let state = MockState::new();
        state.push_rows(history(&[(1, "create_users", &checksum_of(1))]));
        let db = database(&state);

        let status = migrator().status(&db).await.unwrap();
        let states: Vec<_> = status.iter().map(MigrationStatus::state).collect();
        assert_eq!(states, [MigrationState::Applied, MigrationState::Pending]);
        assert_eq!(status[0].applied_at(), Some("2026-12-22T14:00:00Z"));
        assert!(!state.log().iter().any(|entry| entry.contains("advisory")));
    }
}
