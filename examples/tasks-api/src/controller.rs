//! HTTP layer.

use std::sync::Arc;

use rustgeek::prelude::*;
use rustgeek::serde_json::Value;

use crate::dto::{CreateProject, CreateTask, ListTasks, UpdateTask};
use crate::model::{Activity, Project, ProjectSummary, Task};
use crate::repository::{ProjectRepository, TaskRepository};

fn project_not_found(id: i64) -> ForgeError {
    ForgeError::not_found(format!("Project {id} not found"))
}

pub struct ProjectController {
    projects: Arc<ProjectRepository>,
    tasks: Arc<TaskRepository>,
}

impl Injectable for ProjectController {
    type Dependencies = (Arc<ProjectRepository>, Arc<TaskRepository>);

    fn inject((projects, tasks): Self::Dependencies) -> Self {
        Self { projects, tasks }
    }
}

impl Controller for ProjectController {
    const PREFIX: &'static str = "/api/v1/projects";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.get("/", Self::index).name("projects.index");
        routes.post("/", Self::store).name("projects.store");
        routes.get("/:id<uint>", Self::show).name("projects.show");
        routes
            .delete("/:id<uint>", Self::destroy)
            .name("projects.destroy");
        routes
            .get("/:id<uint>/tasks", Self::tasks)
            .name("projects.tasks");
        routes
            .post("/:id<uint>/tasks", Self::add_task)
            .name("projects.tasks.store");
        routes
            .post("/:id<uint>/complete", Self::complete)
            .name("projects.complete");
        routes
            .get("/:id<uint>/activity", Self::activity)
            .name("projects.activity");
    }
}

impl ProjectController {
    async fn index(self: Arc<Self>) -> ForgeResult<Json<Vec<ProjectSummary>>> {
        Ok(Json(self.projects.summaries().await?))
    }

    async fn store(
        self: Arc<Self>,
        Valid(Json(input)): Valid<Json<CreateProject>>,
    ) -> ForgeResult<(StatusCode, Json<Project>)> {
        let name = input.name.trim().to_owned();
        match self.projects.create(input).await {
            Ok(project) => Ok((StatusCode::CREATED, Json(project))),
            Err(error) if error.is_unique_violation() => Err(ForgeError::conflict(format!(
                "A project named \"{name}\" already exists"
            ))),
            Err(error) => Err(error.into()),
        }
    }

    async fn show(self: Arc<Self>, Path(id): Path<i64>) -> ForgeResult<Json<Project>> {
        let project = self.projects.find(id).await?;
        project.map(Json).ok_or_else(|| project_not_found(id))
    }

    async fn destroy(self: Arc<Self>, Path(id): Path<i64>) -> ForgeResult<StatusCode> {
        if self.projects.delete(id).await? {
            Ok(StatusCode::NO_CONTENT)
        } else {
            Err(project_not_found(id))
        }
    }

    async fn tasks(
        self: Arc<Self>,
        Path(id): Path<i64>,
        Valid(Query(filter)): Valid<Query<ListTasks>>,
    ) -> ForgeResult<Json<Vec<Task>>> {
        if self.projects.find(id).await?.is_none() {
            return Err(project_not_found(id));
        }
        Ok(Json(self.tasks.list(id, &filter).await?))
    }

    async fn add_task(
        self: Arc<Self>,
        Path(id): Path<i64>,
        Valid(Json(input)): Valid<Json<CreateTask>>,
    ) -> ForgeResult<(StatusCode, Json<Task>)> {
        Ok((
            StatusCode::CREATED,
            Json(self.tasks.create(id, input).await?),
        ))
    }

    async fn complete(self: Arc<Self>, Path(id): Path<i64>) -> ForgeResult<Json<Value>> {
        if self.projects.find(id).await?.is_none() {
            return Err(project_not_found(id));
        }
        let completed = self.projects.complete_all(id).await?;
        Ok(Json(json!({ "completed": completed })))
    }

    async fn activity(self: Arc<Self>, Path(id): Path<i64>) -> ForgeResult<Json<Vec<Activity>>> {
        Ok(Json(self.projects.activity(id).await?))
    }
}

pub struct TaskController {
    tasks: Arc<TaskRepository>,
}

impl Injectable for TaskController {
    type Dependencies = Arc<TaskRepository>;

    fn inject(tasks: Self::Dependencies) -> Self {
        Self { tasks }
    }
}

impl Controller for TaskController {
    const PREFIX: &'static str = "/api/v1/tasks";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes
            .patch("/:id<uint>", Self::update)
            .name("tasks.update");
        routes
            .delete("/:id<uint>", Self::destroy)
            .name("tasks.destroy");
    }
}

impl TaskController {
    async fn update(
        self: Arc<Self>,
        Path(id): Path<i64>,
        Valid(Json(input)): Valid<Json<UpdateTask>>,
    ) -> ForgeResult<Json<Task>> {
        if input.is_empty() {
            return Err(ForgeError::bad_request(
                "Provide at least one field to update",
            ));
        }
        let task = self.tasks.update(id, input).await?;
        task.map(Json)
            .ok_or_else(|| ForgeError::not_found(format!("Task {id} not found")))
    }

    async fn destroy(self: Arc<Self>, Path(id): Path<i64>) -> ForgeResult<StatusCode> {
        if self.tasks.delete(id).await? {
            Ok(StatusCode::NO_CONTENT)
        } else {
            Err(ForgeError::not_found(format!("Task {id} not found")))
        }
    }
}
