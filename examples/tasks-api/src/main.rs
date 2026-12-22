//! A database-driven REST API: projects and their tasks, stored in PostgreSQL.
//!
//! It shows SQL migrations, the query builder next to raw SQL, transactions,
//! constraint violations mapped to HTTP errors, and the connection pool shared
//! through dependency injection.
//!
//! ```text
//! migrations/        versioned SQL, applied at startup
//! src/
//! ├── model.rs       rows returned by the API
//! ├── dto.rs         request payloads and validation rules
//! ├── repository.rs  SQL
//! ├── controller.rs  HTTP layer
//! └── main.rs        bootstrap
//! ```
//!
//! ```bash
//! docker compose -f examples/tasks-api/docker-compose.yml up -d
//! cargo run -p tasks-api
//!
//! curl -X POST http://127.0.0.1:3000/api/v1/projects \
//!      -H 'content-type: application/json' -d '{"name":"Launch"}'
//! curl -X POST http://127.0.0.1:3000/api/v1/projects/1/tasks \
//!      -H 'content-type: application/json' \
//!      -d '{"title":"Write docs","priority":1,"tags":["docs"],"due_on":"2027-01-15"}'
//! curl 'http://127.0.0.1:3000/api/v1/projects/1/tasks?done=false&tag=docs'
//! curl -X PATCH http://127.0.0.1:3000/api/v1/tasks/1 \
//!      -H 'content-type: application/json' -d '{"done":true}'
//! curl -X POST http://127.0.0.1:3000/api/v1/projects/1/complete
//! curl http://127.0.0.1:3000/api/v1/projects
//! ```

mod controller;
mod dto;
mod model;
mod repository;

use forgeapi::config::ConfigError;
use forgeapi::database::{self, Database, DatabaseSettings, Migrator};
use forgeapi::middleware::{Logger, RequestIdMiddleware};
use forgeapi::prelude::*;
use forgeapi::serde_json::Value;

use crate::controller::{ProjectController, TaskController};
use crate::repository::{ProjectRepository, TaskRepository};

const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");

fn load_config() -> Result<Config, ConfigError> {
    Config::builder()
        .file(format!("{MANIFEST_DIR}/forge.toml"))
        .optional_file(format!("{MANIFEST_DIR}/forge.{{profile}}.toml"))
        .env_file(".env")
        .env_prefix("FORGE")
        .build()
}

/// Connects to the database and applies pending migrations.
async fn connect(config: &Config) -> ForgeResult<Database> {
    let settings: DatabaseSettings = config.get_or_default("database")?;
    let db = database::connect(&settings).await?;
    let migrator = Migrator::from_dir(format!("{MANIFEST_DIR}/migrations"))?;
    for migration in migrator.run(&db).await? {
        tracing::info!(
            version = migration.version(),
            name = migration.name(),
            "migration applied"
        );
    }
    Ok(db)
}

/// Reports whether the database is reachable, for load balancers.
async fn health(Inject(db): Inject<Database>) -> ForgeResult<Json<Value>> {
    if let Err(error) = db.ping().await {
        tracing::warn!(%error, "database unreachable");
        return Err(ForgeError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "DATABASE_UNAVAILABLE",
            "The database is unreachable",
        ));
    }
    let pool = db.pool();
    Ok(Json(json!({
        "status": "ok",
        "database": { "connections": pool.size(), "idle": pool.num_idle() },
    })))
}

fn app(config: Config, db: Database) -> Result<ForgeApp, ConfigError> {
    let mut app = ForgeApp::from_config(config)?;

    app.services()
        .instance(db)
        .add::<ProjectRepository>(Lifetime::Singleton)
        .add::<TaskRepository>(Lifetime::Singleton);

    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new().skip_path("/health"));

    app.get("/health", health);
    app.controller::<ProjectController>()
        .controller::<TaskController>();

    Ok(app)
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let config = load_config()?;
    forgeapi::logging::init_from_config(&config)?;

    let db = connect(&config).await?;
    app(config, db)?.run().await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forgeapi::config::Format;
    use forgeapi::database::{PoolOptions, postgres};

    use super::*;

    /// An app on a private schema of the test database, dropped afterwards.
    struct TestApp {
        service: ForgeService,
        admin: Database,
        schema: String,
    }

    impl TestApp {
        /// Runs when `FORGEAPI_TEST_POSTGRES_URL` is set.
        async fn start() -> Option<Self> {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let Ok(url) = std::env::var("FORGEAPI_TEST_POSTGRES_URL") else {
                eprintln!("FORGEAPI_TEST_POSTGRES_URL is not set; skipping");
                return None;
            };
            let schema = format!(
                "tasks_api_{}_{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            );
            let admin = postgres::connect(&url, PoolOptions::new().max_connections(1))
                .await
                .unwrap();
            admin
                .batch(&format!("CREATE SCHEMA {schema}"))
                .await
                .unwrap();

            let separator = if url.contains('?') { '&' } else { '?' };
            let scoped = format!("{url}{separator}options=-csearch_path%3D{schema}");
            let config = Config::builder()
                .source(Format::Toml, include_str!("../forge.toml"))
                .env_vars([("DATABASE_URL", scoped)])
                .build()
                .unwrap();
            let db = connect(&config).await.unwrap();
            let service = app(config, db).unwrap().into_service();
            Some(Self {
                service,
                admin,
                schema,
            })
        }

        async fn send(
            &self,
            method: Method,
            uri: &str,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let mut request = Request::builder().method(method).uri(uri);
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
            let response = self.service.handle(request.body(body).unwrap()).await;
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap();
            let json = forgeapi::serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, json)
        }

        async fn stop(self) {
            self.admin
                .batch(&format!("DROP SCHEMA {} CASCADE", self.schema))
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn manages_projects_and_tasks() {
        let Some(app) = TestApp::start().await else {
            return;
        };

        let (status, project) = app
            .send(
                Method::POST,
                "/api/v1/projects",
                Some(json!({ "name": "Launch", "description": "v1.0" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(project["id"], 1);
        assert!(project["created_at"].as_str().unwrap().ends_with('Z'));

        let (status, body) = app
            .send(
                Method::POST,
                "/api/v1/projects",
                Some(json!({ "name": "Launch" })),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["message"], "A project named \"Launch\" already exists");

        for task in [
            json!({ "title": "Write docs", "priority": 1, "tags": ["docs"], "due_on": "2027-01-15" }),
            json!({ "title": "Ship", "tags": ["release"] }),
            json!({ "title": "Celebrate", "priority": 3 }),
        ] {
            let (status, _) = app
                .send(Method::POST, "/api/v1/projects/1/tasks", Some(task))
                .await;
            assert_eq!(status, StatusCode::CREATED);
        }

        let (_, tasks) = app
            .send(Method::GET, "/api/v1/projects/1/tasks", None)
            .await;
        let titles: Vec<&str> = tasks
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["Write docs", "Ship", "Celebrate"]);
        assert_eq!(tasks[0]["due_on"], "2027-01-15");
        assert_eq!(tasks[0]["tags"], json!(["docs"]));

        let (_, tasks) = app
            .send(Method::GET, "/api/v1/projects/1/tasks?tag=release", None)
            .await;
        assert_eq!(tasks.as_array().unwrap().len(), 1);
        assert_eq!(tasks[0]["title"], "Ship");

        let (status, task) = app
            .send(
                Method::PATCH,
                "/api/v1/tasks/1",
                Some(json!({ "done": true, "due_on": null })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(task["done"], true);
        assert_eq!(task["due_on"], Value::Null);
        assert_eq!(task["title"], "Write docs");

        let (_, tasks) = app
            .send(
                Method::GET,
                "/api/v1/projects/1/tasks?done=false&limit=1",
                None,
            )
            .await;
        assert_eq!(tasks[0]["title"], "Ship");
        assert_eq!(tasks.as_array().unwrap().len(), 1);

        let (status, body) = app
            .send(Method::POST, "/api/v1/projects/1/complete", None)
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["completed"], 2);
        let (_, activity) = app
            .send(Method::GET, "/api/v1/projects/1/activity", None)
            .await;
        assert_eq!(activity[0]["message"], "Completed 2 task(s)");

        let (_, projects) = app.send(Method::GET, "/api/v1/projects", None).await;
        assert_eq!(
            projects,
            json!([{ "id": 1, "name": "Launch", "open_tasks": 0, "total_tasks": 3 }])
        );

        let (status, _) = app.send(Method::DELETE, "/api/v1/tasks/3", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = app.send(Method::DELETE, "/api/v1/tasks/3", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _) = app.send(Method::DELETE, "/api/v1/projects/1", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, body) = app.send(Method::GET, "/api/v1/projects/1", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["message"], "Project 1 not found");

        app.stop().await;
    }

    #[tokio::test]
    async fn rejects_invalid_requests() {
        let Some(app) = TestApp::start().await else {
            return;
        };

        let (status, body) = app
            .send(
                Method::POST,
                "/api/v1/projects/9/tasks",
                Some(json!({ "title": "Orphan" })),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["message"], "Project 9 not found");

        app.send(
            Method::POST,
            "/api/v1/projects",
            Some(json!({ "name": "Ops" })),
        )
        .await;
        let (status, body) = app
            .send(
                Method::POST,
                "/api/v1/projects/1/tasks",
                Some(json!({ "title": " ", "priority": 5, "due_on": "2026-02-30" })),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body["errors"],
            json!({
                "due_on": ["Must be a date formatted as YYYY-MM-DD"],
                "priority": ["Must be at most 3"],
                "title": ["This field is required"],
            })
        );

        let (status, _) = app
            .send(Method::PATCH, "/api/v1/tasks/1", Some(json!({})))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = app
            .send(
                Method::PATCH,
                "/api/v1/tasks/42",
                Some(json!({ "done": true })),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = app
            .send(Method::GET, "/api/v1/projects/1/tasks?limit=500", None)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let (status, body) = app.send(Method::GET, "/health", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");

        app.stop().await;
    }
}
