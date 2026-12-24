//! SQL statement builders.
//!
//! Builders render into a [`Statement`] for a [`Dialect`]: identifiers are
//! validated and quoted, and values are always sent as parameters, so user input
//! can never change the structure of a statement.

use crate::dialect::Dialect;
use crate::error::DbError;
use crate::expr::Expr;
use crate::statement::{SqlWriter, Statement, ToStatement};
use crate::value::Value;

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// Ascending.
    #[default]
    Asc,
    /// Descending.
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JoinKind {
    Inner,
    Left,
}

#[derive(Debug, Clone, PartialEq)]
struct Join {
    kind: JoinKind,
    table: String,
    left: String,
    right: String,
}

fn write_filter(out: &mut SqlWriter, filter: Option<&Expr>) -> Result<(), DbError> {
    if let Some(filter) = filter {
        out.push(" WHERE ");
        filter.write(out)?;
    }
    Ok(())
}

/// A condition built from an empty list may restrict nothing.
fn is_unfiltered(filter: Option<&Expr>) -> bool {
    filter.is_none_or(Expr::matches_everything)
}

fn and_filter(current: Option<Expr>, condition: Expr) -> Option<Expr> {
    Some(match current {
        Some(current) => current.and(condition),
        None => condition,
    })
}

fn write_returning(
    out: &mut SqlWriter,
    returning: &[String],
    deleted: bool,
) -> Result<(), DbError> {
    if returning.is_empty() {
        return Ok(());
    }
    if !out.dialect().supports_returning() {
        return Err(DbError::build(format!(
            "{} does not support RETURNING",
            out.dialect()
        )));
    }
    if out.dialect() == Dialect::SqlServer {
        out.push(" OUTPUT ");
        let prefix = if deleted { "DELETED." } else { "INSERTED." };
        for (index, column) in returning.iter().enumerate() {
            if index > 0 {
                out.push(", ");
            }
            out.push(prefix);
            out.identifier(column)?;
        }
        return Ok(());
    }
    out.push(" RETURNING ");
    out.identifiers(returning)
}

fn names<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Vec<String> {
    names.into_iter().map(Into::into).collect()
}

/// A `SELECT` statement.
///
/// ```
/// use rustgeek_database::{Dialect, Order, Select, ToStatement, col};
///
/// let query = Select::from("users")
///     .columns(["id", "name"])
///     .filter(col("active").eq(true))
///     .order_by("name", Order::Asc)
///     .limit(20)
///     .offset(40);
///
/// let statement = query.to_statement(Dialect::MySql)?;
/// assert_eq!(
///     statement.sql(),
///     "SELECT `id`, `name` FROM `users` WHERE `active` = ? ORDER BY `name` ASC LIMIT 20 OFFSET 40"
/// );
/// # Ok::<(), rustgeek_database::DbError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Select {
    table: String,
    columns: Vec<String>,
    count: bool,
    joins: Vec<Join>,
    filter: Option<Expr>,
    group_by: Vec<String>,
    order_by: Vec<(String, Order)>,
    limit: Option<u64>,
    offset: Option<u64>,
}

impl Select {
    /// Selects from `table`, all columns by default.
    pub fn from(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            columns: Vec::new(),
            count: false,
            joins: Vec::new(),
            filter: None,
            group_by: Vec::new(),
            order_by: Vec::new(),
            limit: None,
            offset: None,
        }
    }

    /// Selects these columns instead of `*`. Columns may be qualified, such as
    /// `users.id` or `posts.*`.
    pub fn columns<S: Into<String>>(mut self, columns: impl IntoIterator<Item = S>) -> Self {
        self.columns.extend(names(columns));
        self
    }

    /// Selects one more column.
    pub fn column(mut self, column: impl Into<String>) -> Self {
        self.columns.push(column.into());
        self
    }

    /// Joins `table` on `left = right`, such as `posts.user_id = users.id`.
    pub fn join(
        mut self,
        table: impl Into<String>,
        left: impl Into<String>,
        right: impl Into<String>,
    ) -> Self {
        self.joins.push(Join {
            kind: JoinKind::Inner,
            table: table.into(),
            left: left.into(),
            right: right.into(),
        });
        self
    }

    /// Left-joins `table` on `left = right`.
    pub fn left_join(
        mut self,
        table: impl Into<String>,
        left: impl Into<String>,
        right: impl Into<String>,
    ) -> Self {
        self.joins.push(Join {
            kind: JoinKind::Left,
            table: table.into(),
            left: left.into(),
            right: right.into(),
        });
        self
    }

    /// Adds a condition. Several conditions are combined with `AND`.
    pub fn filter(mut self, condition: Expr) -> Self {
        self.filter = and_filter(self.filter.take(), condition);
        self
    }

    /// Groups rows by `columns`.
    pub fn group_by<S: Into<String>>(mut self, columns: impl IntoIterator<Item = S>) -> Self {
        self.group_by.extend(names(columns));
        self
    }

    /// Sorts by `column`. Several sort keys apply in order.
    pub fn order_by(mut self, column: impl Into<String>, order: Order) -> Self {
        self.order_by.push((column.into(), order));
        self
    }

    /// Returns at most `limit` rows.
    pub fn limit(mut self, limit: u64) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Skips the first `offset` rows.
    pub fn offset(mut self, offset: u64) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Counts the matching rows instead, as a single `count` column. Sorting,
    /// limit and offset are ignored, which makes it suitable for pagination
    /// totals.
    pub fn count(mut self) -> Self {
        self.count = true;
        self
    }
}

impl ToStatement for Select {
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError> {
        let mut out = SqlWriter::new(dialect);
        // One row per group would make `COUNT(*)` count each group.
        let count_groups = self.count && !self.group_by.is_empty();
        if count_groups {
            out.push("SELECT COUNT(*) AS ");
            out.identifier("count")?;
            out.push(" FROM (");
        }
        out.push("SELECT ");
        if count_groups {
            out.push("1 AS ");
            out.identifier("group")?;
        } else if self.count {
            out.push("COUNT(*) AS ");
            out.identifier("count")?;
        } else if self.columns.is_empty() {
            out.push("*");
        } else {
            out.identifiers(&self.columns)?;
        }
        out.push(" FROM ");
        out.identifier(&self.table)?;
        for join in &self.joins {
            out.push(match join.kind {
                JoinKind::Inner => " INNER JOIN ",
                JoinKind::Left => " LEFT JOIN ",
            });
            out.identifier(&join.table)?;
            out.push(" ON ");
            out.identifier(&join.left)?;
            out.push(" = ");
            out.identifier(&join.right)?;
        }
        write_filter(&mut out, self.filter.as_ref())?;
        if !self.group_by.is_empty() {
            out.push(" GROUP BY ");
            out.identifiers(&self.group_by)?;
        }
        if count_groups {
            out.push(") AS ");
            out.identifier("groups")?;
        }
        if !self.count {
            if !self.order_by.is_empty() {
                out.push(" ORDER BY ");
                for (index, (column, order)) in self.order_by.iter().enumerate() {
                    if index > 0 {
                        out.push(", ");
                    }
                    out.identifier(column)?;
                    out.push(match order {
                        Order::Asc => " ASC",
                        Order::Desc => " DESC",
                    });
                }
            }
            if dialect == Dialect::SqlServer {
                if self.limit.is_some() || self.offset.is_some() {
                    if self.order_by.is_empty() {
                        out.push(" ORDER BY (SELECT NULL)");
                    }
                    out.push(&format!(" OFFSET {} ROWS", self.offset.unwrap_or(0)));
                    if let Some(limit) = self.limit {
                        out.push(&format!(" FETCH NEXT {limit} ROWS ONLY"));
                    }
                }
            } else {
                match (self.limit, self.offset) {
                    (Some(limit), _) => out.push(&format!(" LIMIT {limit}")),
                    (None, Some(_)) if dialect == Dialect::MySql => {
                        out.push(" LIMIT 18446744073709551615");
                    }
                    (None, Some(_)) if dialect == Dialect::Sqlite => out.push(" LIMIT -1"),
                    (None, _) => {}
                }
                if let Some(offset) = self.offset {
                    out.push(&format!(" OFFSET {offset}"));
                }
            }
        }
        Ok(out.finish())
    }
}

/// An `INSERT` statement for one row.
///
/// ```
/// use rustgeek_database::{Dialect, Insert, ToStatement};
///
/// let insert = Insert::into("users")
///     .value("name", "Ana")
///     .value("email", "ana@example.com")
///     .returning(["id", "created_at"]);
///
/// let statement = insert.to_statement(Dialect::Postgres)?;
/// assert_eq!(
///     statement.sql(),
///     r#"INSERT INTO "users" ("name", "email") VALUES ($1, $2) RETURNING "id", "created_at""#
/// );
/// # Ok::<(), rustgeek_database::DbError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Insert {
    table: String,
    values: Vec<(String, Value)>,
    returning: Vec<String>,
}

impl Insert {
    /// Inserts into `table`.
    pub fn into(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            values: Vec::new(),
            returning: Vec::new(),
        }
    }

    /// Sets `column` to `value`.
    pub fn value(mut self, column: impl Into<String>, value: impl Into<Value>) -> Self {
        self.values.push((column.into(), value.into()));
        self
    }

    /// Returns these columns of the inserted row. Not supported by MySQL, where
    /// the generated key is available as `last_insert_id`.
    pub fn returning<S: Into<String>>(mut self, columns: impl IntoIterator<Item = S>) -> Self {
        self.returning.extend(names(columns));
        self
    }
}

impl ToStatement for Insert {
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError> {
        let mut out = SqlWriter::new(dialect);
        out.push("INSERT INTO ");
        out.identifier(&self.table)?;
        if self.values.is_empty() {
            if dialect == Dialect::SqlServer {
                write_returning(&mut out, &self.returning, false)?;
            }
            out.push(match dialect {
                Dialect::MySql => " () VALUES ()",
                Dialect::Postgres | Dialect::Sqlite | Dialect::SqlServer => " DEFAULT VALUES",
            });
        } else {
            out.push(" (");
            for (index, (column, _)) in self.values.iter().enumerate() {
                if index > 0 {
                    out.push(", ");
                }
                out.identifier(column)?;
            }
            out.push(")");
            if dialect == Dialect::SqlServer {
                write_returning(&mut out, &self.returning, false)?;
            }
            out.push(" VALUES (");
            for (index, (_, value)) in self.values.iter().enumerate() {
                if index > 0 {
                    out.push(", ");
                }
                out.param(value.clone());
            }
            out.push(")");
        }
        if dialect != Dialect::SqlServer {
            write_returning(&mut out, &self.returning, false)?;
        }
        Ok(out.finish())
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Assignment {
    Value(Value),
    Raw(String),
}

/// An `UPDATE` statement.
///
/// Updates require a filter; call [`Update::all_rows`] to update every row on
/// purpose.
///
/// ```
/// use rustgeek_database::{Dialect, ToStatement, Update, col};
///
/// let update = Update::table("users")
///     .set("name", "Ana Maria")
///     .filter(col("id").eq(1));
///
/// let statement = update.to_statement(Dialect::MySql)?;
/// assert_eq!(statement.sql(), "UPDATE `users` SET `name` = ? WHERE `id` = ?");
/// # Ok::<(), rustgeek_database::DbError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    table: String,
    values: Vec<(String, Assignment)>,
    filter: Option<Expr>,
    all_rows: bool,
    returning: Vec<String>,
}

impl Update {
    /// Updates rows of `table`.
    pub fn table(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            values: Vec::new(),
            filter: None,
            all_rows: false,
            returning: Vec::new(),
        }
    }

    /// Sets `column` to `value`.
    pub fn set(mut self, column: impl Into<String>, value: impl Into<Value>) -> Self {
        self.values
            .push((column.into(), Assignment::Value(value.into())));
        self
    }

    /// Sets `column` to a raw SQL expression, such as `now()` or `version + 1`.
    ///
    /// Never build `sql` from user input.
    pub fn set_raw(mut self, column: impl Into<String>, sql: impl Into<String>) -> Self {
        self.values
            .push((column.into(), Assignment::Raw(sql.into())));
        self
    }

    /// Adds a condition. Several conditions are combined with `AND`.
    pub fn filter(mut self, condition: Expr) -> Self {
        self.filter = and_filter(self.filter.take(), condition);
        self
    }

    /// Allows updating every row when no filter is set.
    pub fn all_rows(mut self) -> Self {
        self.all_rows = true;
        self
    }

    /// Returns these columns of the updated rows. Not supported by MySQL.
    pub fn returning<S: Into<String>>(mut self, columns: impl IntoIterator<Item = S>) -> Self {
        self.returning.extend(names(columns));
        self
    }
}

impl ToStatement for Update {
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError> {
        if self.values.is_empty() {
            return Err(DbError::build("UPDATE without any column to set"));
        }
        if !self.all_rows && is_unfiltered(self.filter.as_ref()) {
            return Err(DbError::build(
                "UPDATE without a filter; call `all_rows()` to update every row",
            ));
        }
        let mut out = SqlWriter::new(dialect);
        out.push("UPDATE ");
        out.identifier(&self.table)?;
        out.push(" SET ");
        for (index, (column, value)) in self.values.iter().enumerate() {
            if index > 0 {
                out.push(", ");
            }
            out.identifier(column)?;
            out.push(" = ");
            match value {
                Assignment::Value(value) => out.param(value.clone()),
                Assignment::Raw(sql) => out.push(sql),
            }
        }
        if dialect == Dialect::SqlServer {
            write_returning(&mut out, &self.returning, false)?;
        }
        write_filter(&mut out, self.filter.as_ref())?;
        if dialect != Dialect::SqlServer {
            write_returning(&mut out, &self.returning, false)?;
        }
        Ok(out.finish())
    }
}

/// A `DELETE` statement.
///
/// Deletes require a filter; call [`Delete::all_rows`] to delete every row on
/// purpose.
#[derive(Debug, Clone, PartialEq)]
pub struct Delete {
    table: String,
    filter: Option<Expr>,
    all_rows: bool,
    returning: Vec<String>,
}

impl Delete {
    /// Deletes rows of `table`.
    pub fn from(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            filter: None,
            all_rows: false,
            returning: Vec::new(),
        }
    }

    /// Adds a condition. Several conditions are combined with `AND`.
    pub fn filter(mut self, condition: Expr) -> Self {
        self.filter = and_filter(self.filter.take(), condition);
        self
    }

    /// Allows deleting every row when no filter is set.
    pub fn all_rows(mut self) -> Self {
        self.all_rows = true;
        self
    }

    /// Returns these columns of the deleted rows. Not supported by MySQL.
    pub fn returning<S: Into<String>>(mut self, columns: impl IntoIterator<Item = S>) -> Self {
        self.returning.extend(names(columns));
        self
    }
}

impl ToStatement for Delete {
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError> {
        if !self.all_rows && is_unfiltered(self.filter.as_ref()) {
            return Err(DbError::build(
                "DELETE without a filter; call `all_rows()` to delete every row",
            ));
        }
        let mut out = SqlWriter::new(dialect);
        out.push("DELETE FROM ");
        out.identifier(&self.table)?;
        if dialect == Dialect::SqlServer {
            write_returning(&mut out, &self.returning, true)?;
        }
        write_filter(&mut out, self.filter.as_ref())?;
        if dialect != Dialect::SqlServer {
            write_returning(&mut out, &self.returning, true)?;
        }
        Ok(out.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::col;

    fn sql(statement: &impl ToStatement, dialect: Dialect) -> String {
        statement.to_statement(dialect).unwrap().sql().to_owned()
    }

    #[test]
    fn renders_selects() {
        let query = Select::from("posts")
            .columns(["posts.*", "users.name"])
            .join("users", "users.id", "posts.user_id")
            .filter(col("posts.published").eq(true))
            .filter(col("users.id").is_in([1, 2]))
            .order_by("posts.created_at", Order::Desc)
            .order_by("posts.id", Order::Asc)
            .limit(10);
        let statement = query.to_statement(Dialect::Postgres).unwrap();
        assert_eq!(
            statement.sql(),
            r#"SELECT "posts".*, "users"."name" FROM "posts" INNER JOIN "users" ON "users"."id" = "posts"."user_id" WHERE ("posts"."published" = $1 AND "users"."id" IN ($2, $3)) ORDER BY "posts"."created_at" DESC, "posts"."id" ASC LIMIT 10"#
        );
        assert_eq!(statement.params().len(), 3);
    }

    #[test]
    fn renders_counts_and_offsets() {
        let query = Select::from("users")
            .filter(col("active").eq(true))
            .order_by("id", Order::Asc)
            .limit(5)
            .offset(10);
        assert_eq!(
            sql(&query.clone().count(), Dialect::Postgres),
            r#"SELECT COUNT(*) AS "count" FROM "users" WHERE "active" = $1"#
        );
        assert_eq!(
            sql(&Select::from("users").offset(3), Dialect::MySql),
            "SELECT * FROM `users` LIMIT 18446744073709551615 OFFSET 3"
        );
        assert_eq!(
            sql(&Select::from("users").offset(3), Dialect::Postgres),
            r#"SELECT * FROM "users" OFFSET 3"#
        );
        assert_eq!(
            sql(
                &Select::from("orders")
                    .columns(["status"])
                    .group_by(["status"]),
                Dialect::MySql
            ),
            "SELECT `status` FROM `orders` GROUP BY `status`"
        );
    }

    #[test]
    fn renders_inserts() {
        let insert = Insert::into("users").value("name", "Ana").value("age", 30);
        let statement = insert.to_statement(Dialect::MySql).unwrap();
        assert_eq!(
            statement.sql(),
            "INSERT INTO `users` (`name`, `age`) VALUES (?, ?)"
        );
        assert_eq!(statement.params(), &[Value::from("Ana"), Value::Int(30)]);
        assert_eq!(
            sql(&Insert::into("events"), Dialect::Postgres),
            r#"INSERT INTO "events" DEFAULT VALUES"#
        );
        assert_eq!(
            sql(
                &Insert::into("users").value("name", "Ana").returning(["id"]),
                Dialect::SqlServer
            ),
            "INSERT INTO [users] ([name]) OUTPUT INSERTED.[id] VALUES (@P1)"
        );
        assert!(
            Insert::into("users")
                .value("name", "Ana")
                .returning(["id"])
                .to_statement(Dialect::MySql)
                .is_err()
        );
    }

    #[test]
    fn renders_updates() {
        let update = Update::table("users")
            .set("name", "Ana")
            .set_raw("updated_at", "now()")
            .filter(col("id").eq(7))
            .returning(["id"]);
        let statement = update.to_statement(Dialect::Postgres).unwrap();
        assert_eq!(
            statement.sql(),
            r#"UPDATE "users" SET "name" = $1, "updated_at" = now() WHERE "id" = $2 RETURNING "id""#
        );
        assert_eq!(
            sql(
                &Update::table("users")
                    .set("name", "Ana")
                    .filter(col("id").eq(7))
                    .returning(["id"]),
                Dialect::SqlServer
            ),
            "UPDATE [users] SET [name] = @P1 OUTPUT INSERTED.[id] WHERE [id] = @P2"
        );
        assert_eq!(statement.params(), &[Value::from("Ana"), Value::Int(7)]);

        assert!(
            Update::table("users")
                .set("active", false)
                .to_statement(Dialect::Postgres)
                .is_err()
        );
        assert_eq!(
            sql(
                &Update::table("users").set("active", false).all_rows(),
                Dialect::Postgres
            ),
            r#"UPDATE "users" SET "active" = $1"#
        );
        assert!(
            Update::table("users")
                .filter(col("id").eq(1))
                .to_statement(Dialect::Postgres)
                .is_err()
        );
    }

    #[test]
    fn renders_deletes() {
        assert_eq!(
            sql(
                &Delete::from("users").filter(col("id").eq(1)),
                Dialect::MySql
            ),
            "DELETE FROM `users` WHERE `id` = ?"
        );
        assert!(Delete::from("users").to_statement(Dialect::MySql).is_err());
        assert_eq!(
            sql(&Delete::from("sessions").all_rows(), Dialect::Postgres),
            r#"DELETE FROM "sessions""#
        );
        assert_eq!(
            sql(
                &Delete::from("users")
                    .filter(col("id").eq(1))
                    .returning(["id"]),
                Dialect::SqlServer
            ),
            "DELETE FROM [users] OUTPUT DELETED.[id] WHERE [id] = @P1"
        );
        assert_eq!(
            sql(
                &Select::from("users")
                    .order_by("id", Order::Asc)
                    .limit(10)
                    .offset(20),
                Dialect::SqlServer
            ),
            "SELECT * FROM [users] ORDER BY [id] ASC OFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY"
        );
        assert_eq!(
            sql(&Select::from("users").limit(5), Dialect::SqlServer),
            "SELECT * FROM [users] ORDER BY (SELECT NULL) OFFSET 0 ROWS FETCH NEXT 5 ROWS ONLY"
        );
    }

    #[test]
    fn rejects_invalid_identifiers() {
        assert!(
            Select::from("users; DROP TABLE users")
                .to_statement(Dialect::Postgres)
                .is_err()
        );
        assert!(
            Select::from("users")
                .order_by("name DESC", Order::Asc)
                .to_statement(Dialect::Postgres)
                .is_err()
        );
    }

    #[test]
    fn conditions_from_empty_lists_do_not_count_as_filters() {
        let none: Vec<i64> = Vec::new();
        for filter in [
            Expr::all([]),
            col("id").not_in(none.clone()),
            col("id").is_in(none.clone()).not(),
            Expr::any([col("id").eq(1), Expr::all([])]),
        ] {
            let delete = Delete::from("users").filter(filter.clone());
            assert!(
                delete.to_statement(Dialect::Postgres).is_err(),
                "{filter:?}"
            );
        }
        // Matching nothing is safe, and so is asking for every row.
        let delete = Delete::from("users").filter(col("id").is_in(none));
        assert!(delete.to_statement(Dialect::Postgres).is_ok());
        let delete = Delete::from("users").filter(Expr::all([])).all_rows();
        assert!(delete.to_statement(Dialect::Postgres).is_ok());
    }

    #[test]
    fn counts_groups() {
        let statement = Select::from("posts")
            .group_by(["author_id"])
            .count()
            .to_statement(Dialect::Postgres)
            .unwrap();
        assert_eq!(
            statement.sql(),
            r#"SELECT COUNT(*) AS "count" FROM (SELECT 1 AS "group" FROM "posts" GROUP BY "author_id") AS "groups""#
        );
    }
}
