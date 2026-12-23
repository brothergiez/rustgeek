//! Data access. Repositories receive the connection pool through dependency
//! injection and return `DbError`s, which convert into HTTP errors.

use std::sync::Arc;

use rustgeek::database::{
    ConstraintKind, Database, DbError, Delete, Expr, Insert, Order, Select, Update, col,
};
use rustgeek::prelude::*;

use crate::dto::{CreateProject, CreateTask, ListTasks, UpdateTask};
use crate::model::{Activity, Project, ProjectSummary, Task};

const TASK_COLUMNS: [&str; 9] = [
    "id",
    "project_id",
    "title",
    "done",
    "priority",
    "tags",
    "due_on",
    "created_at",
    "updated_at",
];

pub struct ProjectRepository {
    db: Arc<Database>,
}

impl Injectable for ProjectRepository {
    type Dependencies = Arc<Database>;

    fn inject(db: Self::Dependencies) -> Self {
        Self { db }
    }
}

impl ProjectRepository {
    /// Raw SQL for queries the builder does not cover, such as aggregates.
    pub async fn summaries(&self) -> Result<Vec<ProjectSummary>, DbError> {
        self.db
            .query(
                "SELECT p.id, p.name,
                        count(t.id) FILTER (WHERE NOT t.done) AS open_tasks,
                        count(t.id) AS total_tasks
                 FROM projects p
                 LEFT JOIN tasks t ON t.project_id = p.id
                 GROUP BY p.id
                 ORDER BY p.id",
            )
            .fetch_all()
            .await
    }

    pub async fn find(&self, id: i64) -> Result<Option<Project>, DbError> {
        self.db
            .query(Select::from("projects").filter(col("id").eq(id)))
            .fetch_optional()
            .await
    }

    pub async fn create(&self, input: CreateProject) -> Result<Project, DbError> {
        self.db
            .query(
                Insert::into("projects")
                    .value("name", input.name.trim())
                    .value("description", input.description)
                    .returning(["id", "name", "description", "created_at"]),
            )
            .fetch_one()
            .await
    }

    /// Deletes a project and, through `ON DELETE CASCADE`, its tasks.
    pub async fn delete(&self, id: i64) -> Result<bool, DbError> {
        let result = self
            .db
            .sql(Delete::from("projects").filter(col("id").eq(id)))
            .execute()
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn activity(&self, id: i64) -> Result<Vec<Activity>, DbError> {
        self.db
            .query(
                Select::from("activity")
                    .columns(["id", "message", "created_at"])
                    .filter(col("project_id").eq(id))
                    .order_by("id", Order::Desc),
            )
            .fetch_all()
            .await
    }

    /// Completes every open task of a project and records it, atomically.
    pub async fn complete_all(&self, id: i64) -> Result<u64, DbError> {
        self.db
            .transaction(|tx| {
                Box::pin(async move {
                    let completed = tx
                        .sql(
                            Update::table("tasks")
                                .set("done", true)
                                .set_raw("updated_at", "now()")
                                .filter(col("project_id").eq(id).and(col("done").eq(false))),
                        )
                        .execute()
                        .await?
                        .rows_affected();
                    tx.sql(
                        Insert::into("activity")
                            .value("project_id", id)
                            .value("message", format!("Completed {completed} task(s)")),
                    )
                    .execute()
                    .await?;
                    Ok::<_, DbError>(completed)
                })
            })
            .await
    }
}

pub struct TaskRepository {
    db: Arc<Database>,
}

impl Injectable for TaskRepository {
    type Dependencies = Arc<Database>;

    fn inject(db: Self::Dependencies) -> Self {
        Self { db }
    }
}

/// A task referencing a missing project violates its foreign key.
fn missing_project(error: DbError, project_id: i64) -> ForgeError {
    if error.constraint_kind() == Some(ConstraintKind::ForeignKey) {
        ForgeError::not_found(format!("Project {project_id} not found"))
    } else {
        error.into()
    }
}

impl TaskRepository {
    /// Builds the query from the optional filters.
    pub async fn list(&self, project_id: i64, filter: &ListTasks) -> Result<Vec<Task>, DbError> {
        let mut query = Select::from("tasks")
            .columns(TASK_COLUMNS)
            .filter(col("project_id").eq(project_id))
            .order_by("done", Order::Asc)
            .order_by("priority", Order::Asc)
            .order_by("id", Order::Asc)
            .limit(filter.limit.unwrap_or(50))
            .offset(filter.offset.unwrap_or(0));
        if let Some(done) = filter.done {
            query = query.filter(col("done").eq(done));
        }
        if let Some(priority) = filter.priority {
            query = query.filter(col("priority").eq(priority));
        }
        if let Some(tag) = &filter.tag {
            query = query.filter(Expr::raw("? = ANY(tags)", [tag.as_str().into()]));
        }
        self.db.query(query).fetch_all().await
    }

    pub async fn create(&self, project_id: i64, input: CreateTask) -> ForgeResult<Task> {
        self.db
            .query(
                Insert::into("tasks")
                    .value("project_id", project_id)
                    .value("title", input.title.trim())
                    .value("priority", input.priority)
                    .value("tags", input.tags)
                    .value("due_on", input.due_on)
                    .returning(TASK_COLUMNS),
            )
            .fetch_one()
            .await
            .map_err(|error| missing_project(error, project_id))
    }

    /// Updates the provided fields only.
    pub async fn update(&self, id: i64, input: UpdateTask) -> Result<Option<Task>, DbError> {
        let mut update = Update::table("tasks")
            .set_raw("updated_at", "now()")
            .filter(col("id").eq(id))
            .returning(TASK_COLUMNS);
        if let Some(title) = input.title {
            update = update.set("title", title.trim());
        }
        if let Some(done) = input.done {
            update = update.set("done", done);
        }
        if let Some(priority) = input.priority {
            update = update.set("priority", priority);
        }
        if let Some(tags) = input.tags {
            update = update.set("tags", tags);
        }
        if let Some(due_on) = input.due_on {
            update = update.set("due_on", due_on);
        }
        self.db.query(update).fetch_optional().await
    }

    pub async fn delete(&self, id: i64) -> Result<bool, DbError> {
        let result = self
            .db
            .sql(Delete::from("tasks").filter(col("id").eq(id)))
            .execute()
            .await?;
        Ok(result.rows_affected() > 0)
    }
}
