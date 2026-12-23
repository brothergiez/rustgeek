//! Health and readiness endpoints, registered with [`ForgeApp::health`](crate::ForgeApp::health).
//!
//! | Endpoint | Meaning | Checks |
//! |---|---|---|
//! | `GET /health/live` | the process is running and serving requests | none |
//! | `GET /health/ready` | the application can do its work | all of them |
//! | `GET /health` | same as `/health/ready` | all of them |
//!
//! A passing report has status `200`, a failing one `503`:
//!
//! ```json
//! {"status":"down","checks":{"database":"down","redis":"up"}}
//! ```
//!
//! Reports say which check failed, never why: the error is logged instead,
//! because it may name hosts or credentials.
//!
//! ```
//! use rustgeek::prelude::*;
//! use rustgeek::health::Health;
//!
//! let mut app = ForgeApp::new();
//! app.health(Health::new().check("disk", || async {
//!     std::fs::metadata(".").map(|_| ())
//! }));
//! ```

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use rustgeek_core::{BoxFuture, IntoResponse, Response, StatusCode};
use serde::Serialize;
use tokio::task::JoinSet;

type Check = Arc<dyn Fn() -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

/// The checks deciding whether the application is ready.
#[derive(Clone)]
pub struct Health {
    checks: Vec<(String, Check)>,
    timeout: Duration,
}

impl Default for Health {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Serialize)]
struct Report {
    status: &'static str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    checks: BTreeMap<String, &'static str>,
}

const UP: &str = "up";
const DOWN: &str = "down";

impl Health {
    /// Creates a report without checks, which is ready whenever it is served.
    pub fn new() -> Self {
        Self {
            checks: Vec::new(),
            timeout: Duration::from_secs(5),
        }
    }

    /// Adds a check, such as a database ping. It passes when the future returns
    /// `Ok` within the [`timeout`](Health::timeout).
    ///
    /// # Panics
    ///
    /// Panics when a check named `name` already exists.
    #[must_use]
    pub fn check<F, Fut, E>(mut self, name: impl Into<String>, check: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: Display,
    {
        let name = name.into();
        assert!(
            self.checks.iter().all(|(other, _)| *other != name),
            "health check `{name}` already exists"
        );
        let check: Check = Arc::new(move || {
            let future = check();
            Box::pin(async move { future.await.map_err(|error| error.to_string()) })
        });
        self.checks.push((name, check));
        self
    }

    /// How long each check may take. Defaults to 5 seconds.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Runs the checks concurrently.
    async fn report(&self) -> Report {
        // Every check starts as down, so that a panicking one stays down.
        let mut checks: BTreeMap<String, &'static str> = self
            .checks
            .iter()
            .map(|(name, _)| (name.clone(), DOWN))
            .collect();

        let mut running = JoinSet::new();
        for (name, check) in &self.checks {
            let (name, check, timeout) = (name.clone(), Arc::clone(check), self.timeout);
            running.spawn(async move {
                let result = tokio::time::timeout(timeout, check()).await;
                (name, result.unwrap_or_else(|_| Err("timed out".into())))
            });
        }
        while let Some(finished) = running.join_next().await {
            match finished {
                Ok((name, Ok(()))) => {
                    checks.insert(name, UP);
                }
                Ok((name, Err(error))) => {
                    tracing::warn!(check = %name, ?error, "health check failed");
                }
                Err(error) => tracing::error!(%error, "health check panicked"),
            }
        }

        let ready = checks.values().all(|status| *status == UP);
        Report {
            status: if ready { UP } else { DOWN },
            checks,
        }
    }

    pub(crate) async fn ready(&self) -> Response {
        respond(&self.report().await)
    }

    pub(crate) fn live() -> Response {
        respond(&Report {
            status: UP,
            checks: BTreeMap::new(),
        })
    }
}

fn respond(report: &Report) -> Response {
    let status = if report.status == UP {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let mut response = rustgeek_serializer::Json(report).into_response();
    *response.status_mut() = status;
    response.headers_mut().insert(
        rustgeek_core::header::CACHE_CONTROL,
        rustgeek_core::HeaderValue::from_static("no-store"),
    );
    response
}

impl fmt::Debug for Health {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.checks.iter().map(|(name, _)| name).collect();
        f.debug_struct("Health")
            .field("checks", &names)
            .field("timeout", &self.timeout)
            .finish()
    }
}
