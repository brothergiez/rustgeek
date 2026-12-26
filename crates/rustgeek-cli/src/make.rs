//! The `make:*` generators.

use std::fs;
use std::path::Path;

use crate::Result;
use crate::names::{Name, is_keyword};
use crate::project::Project;

/// What to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Controller,
    Service,
    Model,
    Middleware,
    Job,
}

/// A line to add above a marker comment.
struct Registration {
    file: &'static str,
    marker: &'static str,
    lines: String,
}

/// Creates the file of a new item and wires it into the project.
pub(crate) fn generate(project: &Project, kind: Kind, input: &str) -> Result<()> {
    let name = Name::parse(input)?;
    let (directory, template, name) = match kind {
        Kind::Controller => (
            "controllers",
            include_str!("../templates/make/controller.rs.tmpl"),
            name.with_suffix("controller"),
        ),
        Kind::Service => (
            "services",
            include_str!("../templates/make/service.rs.tmpl"),
            name.with_suffix("service"),
        ),
        Kind::Model => (
            "models",
            include_str!("../templates/make/model.rs.tmpl"),
            name,
        ),
        Kind::Middleware => (
            "middleware",
            include_str!("../templates/make/middleware.rs.tmpl"),
            name.with_suffix("middleware"),
        ),
        Kind::Job => ("jobs", include_str!("../templates/make/job.rs.tmpl"), name),
    };
    let module = name.snake();
    let type_name = name.pascal();
    if is_keyword(&module) || type_name == "Self" {
        return Err(format!("`{input}` is a Rust keyword; choose another name").into());
    }

    let resources = name.clone().without_suffix("controller").plural();
    let source = template
        .replace("{{type}}", &type_name)
        .replace("{{name}}", &module)
        .replace("{{function}}", &module)
        .replace("{{prefix}}", &format!("/{}", resources.kebab()))
        .replace("{{tag}}", &resources.title())
        .replace("{{plural}}", &resources.words());

    let relative = format!("src/{directory}/{module}.rs");
    let path = project.root.join(&relative);
    if path.exists() {
        return Err(format!("{relative} already exists").into());
    }
    if kind == Kind::Job {
        ensure_jobs(project)?;
    }
    fs::create_dir_all(project.root.join("src").join(directory))?;
    fs::write(&path, source)?;
    println!("created {relative}");
    let origin = match kind {
        Kind::Controller => "make:controller",
        Kind::Service => "make:service",
        Kind::Model => "make:model",
        Kind::Middleware => "make:middleware",
        Kind::Job => "make:job",
    };

    // Middleware is a function; everything else is a type.
    let export = if kind == Kind::Middleware {
        &module
    } else {
        &type_name
    };
    let mut registrations = vec![Registration {
        file: match kind {
            Kind::Controller => "src/controllers/mod.rs",
            Kind::Service => "src/services/mod.rs",
            Kind::Model => "src/models/mod.rs",
            Kind::Middleware => "src/middleware/mod.rs",
            Kind::Job => "src/jobs/mod.rs",
        },
        marker: "// geek:modules",
        lines: format!("mod {module};\npub use {module}::{export};"),
    }];
    match kind {
        Kind::Controller => registrations.push(Registration {
            file: "src/routes.rs",
            marker: "// geek:controllers",
            lines: format!("app.controller::<{type_name}>();"),
        }),
        Kind::Service => registrations.push(Registration {
            file: "src/services/mod.rs",
            marker: "// geek:services",
            lines: format!("app.services().add::<{type_name}>(Lifetime::Singleton);"),
        }),
        Kind::Model | Kind::Middleware => {}
        Kind::Job => registrations.push(Registration {
            file: "src/jobs/mod.rs",
            marker: "// geek:jobs",
            lines: format!("worker = worker.register::<{type_name}>();"),
        }),
    }

    let mut updated = Vec::new();
    for registration in registrations {
        let Registration {
            file,
            marker,
            lines,
        } = registration;
        let path = project.root.join(file);
        let before = path
            .exists()
            .then(|| crate::manifest::hash_path(&project.root, file))
            .transpose()?;
        if insert_above(&path, marker, &lines)? {
            println!("updated {file}");
            if let Some(before) = before {
                updated.push((file.to_owned(), before));
            }
        } else {
            println!("add this to {file} (it has no `{marker}` comment):\n{lines}");
        }
    }
    crate::manifest::record_created(&project.root, &[&relative], origin)?;
    crate::manifest::record_updates(&project.root, &updated)?;
    Ok(())
}

/// Creates the jobs module of a project that does not have one yet.
fn ensure_jobs(project: &Project) -> Result<()> {
    let module = project.root.join("src/jobs/mod.rs");
    if !module.exists() {
        fs::create_dir_all(project.root.join("src/jobs"))?;
        fs::write(&module, include_str!("../templates/new/jobs.rs.tmpl"))?;
        println!("created src/jobs/mod.rs");
    }
    let lib = project.root.join("src/lib.rs");
    if let Ok(source) = fs::read_to_string(&lib)
        && !source.contains("pub mod jobs;")
    {
        fs::write(&lib, format!("pub mod jobs;\n{source}"))?;
        println!("updated src/lib.rs");
    }
    enable_jobs_feature(project)?;
    Ok(())
}

/// Adds the `jobs` feature to the `rustgeek` dependency when it is missing.
fn enable_jobs_feature(project: &Project) -> Result<()> {
    let path = project.root.join("Cargo.toml");
    let source = fs::read_to_string(&path)?;
    if source.contains("\"jobs\"") {
        return Ok(());
    }
    let mut updated = source.replacen(
        "features = [\"openapi\"]",
        "features = [\"openapi\", \"jobs\"]",
        1,
    );
    if updated == source {
        println!("add the `jobs` feature to the rustgeek dependency in Cargo.toml");
        return Ok(());
    }
    if !updated.contains("rustgeek-jobs") {
        let line = crate::new::crate_line(None, "rustgeek-jobs")?;
        updated = updated.replacen(
            "features = [\"openapi\", \"jobs\"] }\n",
            &format!("features = [\"openapi\", \"jobs\"] }}\n{line}\n"),
            1,
        );
    }
    fs::write(path, updated)?;
    println!("updated Cargo.toml");
    Ok(())
}

/// Inserts `lines` above the line holding only `marker`, with its indentation.
/// Returns `false` when there is no such line.
fn insert_above(path: &Path, marker: &str, lines: &str) -> Result<bool> {
    let Ok(source) = fs::read_to_string(path) else {
        return Ok(false);
    };
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        if line.trim() == marker {
            let indent = &line[..line.len() - line.trim_start().len()];
            let block: String = lines
                .lines()
                .map(|line| format!("{indent}{line}\n"))
                .collect();
            let mut updated = source.clone();
            updated.insert_str(offset, &block);
            fs::write(path, updated)?;
            return Ok(true);
        }
        offset += line.len();
    }
    Ok(false)
}
