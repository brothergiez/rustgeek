//! Commands that ask the application about itself.
//!
//! The application is run with `FORGEAPI_INTROSPECT` set, which makes ForgeApi
//! write a report instead of accepting connections.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::Result;
use crate::project::Project;

/// A directory only this user can read, removed when dropped.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new() -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!("forge-{}-{nanos}", std::process::id()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if the path exists, so another user cannot prepare it.
        builder.create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn inspect(project: &Project, args: &[String]) -> Result<Value> {
    let directory = PrivateDir::new()?;
    let report = directory.0.join("report.json");
    let status = project
        .command("run", args)
        .env("FORGEAPI_INTROSPECT", &report)
        // Keep the application's output apart from the result.
        .stdout(Stdio::from(io::stderr()))
        .status()?;
    if !status.success() {
        return Err("the application failed; see the output above".into());
    }
    let report = fs::read_to_string(report).map_err(|_| {
        "the application exited without a report; it must be served with `ForgeApp::run`, \
         `listen` or `serve`"
    })?;
    Ok(serde_json::from_str(&report)?)
}

/// `forge routes`.
pub(crate) fn routes(project: &Project, args: &[String]) -> Result<()> {
    let report = inspect(project, args)?;
    print!("{}", table(&report));
    Ok(())
}

/// Formats the routes of a report in aligned columns.
fn table(report: &Value) -> String {
    let mut rows = vec![["METHOD", "PATH", "NAME", "AUTH"].map(str::to_owned)];
    for route in report["routes"].as_array().into_iter().flatten() {
        let text = |key: &str| route[key].as_str().unwrap_or("-").to_owned();
        let auth = if route["secured"].as_bool() == Some(true) {
            "yes"
        } else {
            "-"
        };
        rows.push([
            text("method"),
            text("pattern"),
            text("name"),
            auth.to_owned(),
        ]);
    }
    let width = |column: usize| rows.iter().map(|row| row[column].len()).max().unwrap_or(0);
    let widths = [width(0), width(1), width(2)];
    rows.iter()
        .map(|[method, path, name, auth]| {
            format!(
                "{method:<0$}  {path:<1$}  {name:<2$}  {auth}\n",
                widths[0], widths[1], widths[2]
            )
        })
        .collect()
}

/// `forge openapi:generate`.
pub(crate) fn openapi(project: &Project, output: &Path, args: &[String]) -> Result<()> {
    let report = inspect(project, args)?;
    let document = &report["openapi"];
    if document.is_null() {
        return Err("enable the `openapi` feature of forgeapi to generate a document".into());
    }
    let document = format!("{}\n", serde_json::to_string_pretty(document)?);
    if output == Path::new("-") {
        print!("{document}");
    } else {
        fs::write(project.root.join(output), document)?;
        println!("wrote {}", output.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use forgeapi::serde_json::json;

    use super::*;

    #[test]
    fn aligns_the_route_table() {
        let report = json!({ "routes": [
            { "method": "DELETE", "pattern": "/users/:id", "name": "users.destroy", "secured": true },
            { "method": "GET", "pattern": "/", "name": null, "secured": false },
        ]});

        assert_eq!(
            table(&report),
            "METHOD  PATH        NAME           AUTH\n\
             DELETE  /users/:id  users.destroy  yes\n\
             GET     /           -              -\n"
        );
    }
}
