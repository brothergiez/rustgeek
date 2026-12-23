//! Lets tooling, such as the `forge` CLI, ask an application about itself.
//!
//! When the `FORGEAPI_INTROSPECT` environment variable names a file, serving the
//! application writes its routes and OpenAPI document to that file and returns
//! without accepting connections. The file must not exist yet.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::{ForgeApp, ForgeResult};

pub(crate) const VARIABLE: &str = "FORGEAPI_INTROSPECT";

/// The file to report to, if tooling started the application.
pub(crate) fn target() -> Option<OsString> {
    std::env::var_os(VARIABLE).filter(|path| !path.is_empty())
}

impl ForgeApp {
    /// Writes the description of the application to `path`.
    pub(crate) fn write_introspection(self, path: impl AsRef<Path>) -> ForgeResult<()> {
        let path = path.as_ref();
        tracing::warn!(
            path = %path.display(),
            "{VARIABLE} is set: describing the application instead of serving it"
        );
        let report = self.introspection();
        // Never overwrites anything, whatever the variable points to.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(report.to_string().as_bytes())?;
        Ok(())
    }

    #[cfg_attr(not(feature = "openapi"), allow(unused_mut))]
    fn introspection(mut self) -> Value {
        // Without the feature there is no document to add routes or report.
        #[cfg(feature = "openapi")]
        self.serve_openapi();
        #[cfg(feature = "openapi")]
        let openapi = self.openapi_document();
        #[cfg(not(feature = "openapi"))]
        let openapi = Value::Null;

        let routes: Vec<Value> = self
            .route_table()
            .map(|(route, endpoint)| {
                json!({
                    "method": route.method().as_str(),
                    "pattern": route.pattern(),
                    "name": route.name(),
                    "secured": self.is_secured(endpoint),
                })
            })
            .collect();
        json!({ "routes": routes, "openapi": openapi })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_routes() {
        let mut app = ForgeApp::new();
        app.get("/users", || async { "users" }).name("users.index");
        app.post("/users", || async { "created" });

        let report = app.introspection();

        assert_eq!(
            report["routes"],
            json!([
                { "method": "GET", "pattern": "/users", "name": "users.index", "secured": false },
                { "method": "POST", "pattern": "/users", "name": null, "secured": false },
            ])
        );
        assert_eq!(report["openapi"].is_null(), !cfg!(feature = "openapi"));
    }
}
