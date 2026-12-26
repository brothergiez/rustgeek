//! `geek new`.

use std::fs;
use std::path::Path;

use crate::Result;
use crate::names::{Name, is_keyword};

/// Names that cargo refuses, or that would clash with a dependency.
const RESERVED: &[&str] = &[
    "alloc",
    "build",
    "core",
    "deps",
    "examples",
    "rustgeek",
    "incremental",
    "proc-macro",
    "proc_macro",
    "serde",
    "std",
    "test",
    "tokio",
];

macro_rules! template {
    ($name:literal) => {
        include_str!(concat!("../templates/new/", $name))
    };
}

/// The files of a new project.
pub(crate) const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", template!("Cargo.toml.tmpl")),
    ("geek.toml", template!("geek.toml.tmpl")),
    (".env.example", template!("env.example.tmpl")),
    (".gitignore", template!("gitignore.tmpl")),
    ("README.md", template!("README.md.tmpl")),
    ("migrations/.gitkeep", ""),
    ("tests/api.rs", template!("api_test.rs.tmpl")),
    ("src/main.rs", template!("main.rs.tmpl")),
    ("src/lib.rs", template!("lib.rs.tmpl")),
    ("src/app.rs", template!("app.rs.tmpl")),
    ("src/routes.rs", template!("routes.rs.tmpl")),
    ("src/controllers/mod.rs", template!("controllers.rs.tmpl")),
    (
        "src/controllers/health_controller.rs",
        template!("health_controller.rs.tmpl"),
    ),
    ("src/services/mod.rs", template!("services.rs.tmpl")),
    (
        "src/services/health_service.rs",
        template!("health_service.rs.tmpl"),
    ),
    ("src/repositories/mod.rs", template!("repositories.rs.tmpl")),
    ("src/models/mod.rs", template!("models.rs.tmpl")),
    ("src/models/health.rs", template!("health.rs.tmpl")),
    ("src/requests/mod.rs", template!("requests.rs.tmpl")),
    ("src/middleware/mod.rs", template!("middleware.rs.tmpl")),
    ("src/config/mod.rs", template!("config.rs.tmpl")),
    ("src/jobs/mod.rs", template!("jobs.rs.tmpl")),
];

/// Creates a project in `directory`, depending on the checkout at `framework`
/// when given.
pub(crate) fn create(directory: &Path, framework: Option<&Path>) -> Result<()> {
    let name = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("the project needs a directory name")?;
    Name::parse(name)?;
    if is_keyword(name) || RESERVED.contains(&name) {
        return Err(format!("`{name}` is reserved; choose another project name").into());
    }
    if fs::read_dir(directory).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(format!("{} already exists and is not empty", directory.display()).into());
    }

    let dependency = match framework {
        Some(path) => local_dependency(path)?,
        // The application manifest pins the framework version this CLI was built with.
        None => format!("version = \"={}\"", env!("RUSTGEEK_VERSION")),
    };
    for (file, _) in FILES {
        let path = directory.join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, render(file, name, &dependency, framework)?)?;
    }
    let files: Vec<&str> = FILES.iter().map(|(file, _)| *file).collect();
    crate::manifest::write_new(directory, &files)?;

    println!("created {}\n", directory.display());
    println!("next:\n  cd {}\n  geek serve", directory.display());
    Ok(())
}

/// The contents `geek new` writes for `file`.
pub(crate) fn render(
    file: &str,
    name: &str,
    dependency: &str,
    framework: Option<&Path>,
) -> Result<String> {
    let template = FILES
        .iter()
        .find(|(path, _)| *path == file)
        .map(|(_, template)| *template)
        .ok_or_else(|| format!("{file} is not a scaffold file"))?;
    Ok(template
        .replace("{{name}}", name)
        .replace("{{crate}}", &name.replace('-', "_"))
        .replace("{{dependency}}", dependency)
        .replace(
            "{{feature_crates}}",
            &crate_lines(framework, &["rustgeek-openapi", "rustgeek-jobs"])?,
        )
        .replace(
            "{{dev_crates}}",
            &crate_lines(framework, &["rustgeek-testing"])?,
        ))
}

/// Version pins, or path dependencies, for the crates behind enabled features.
pub(crate) fn crate_lines(framework: Option<&Path>, crates: &[&str]) -> Result<String> {
    let mut lines = Vec::new();
    for name in crates {
        lines.push(crate_line(framework, name)?);
    }
    Ok(lines.join("\n"))
}

/// One dependency line for a framework crate.
pub(crate) fn crate_line(framework: Option<&Path>, name: &str) -> Result<String> {
    if let Some(checkout) = framework {
        let path = crate_path(checkout, name)?;
        return Ok(format!("{name} = {{ path = {path:?} }}"));
    }
    let version = crate_version(name)?;
    Ok(format!("{name} = \"={version}\""))
}

/// The version `geek new` pins for `name`.
pub(crate) fn crate_version(name: &str) -> Result<&'static str> {
    include_str!("../crate-versions.txt")
        .lines()
        .find_map(|line| {
            let (crate_name, version) = line.split_once('=')?;
            (crate_name == name).then_some(version)
        })
        .ok_or_else(|| format!("{name} has no pinned version").into())
}

fn crate_path(checkout: &Path, name: &str) -> Result<String> {
    let root = fs::canonicalize(checkout)
        .map_err(|error| format!("cannot open {}: {error}", checkout.display()))?;
    let package = root.join("crates").join(name);
    let package = if package.join("Cargo.toml").is_file() {
        package
    } else {
        root.join(name)
    };
    let package = fs::canonicalize(&package)
        .map_err(|_| format!("{} is not a RustGeek checkout", checkout.display()))?;
    let package = package
        .to_str()
        .ok_or("the path to RustGeek is not valid UTF-8")?;
    let package = package.strip_prefix(r"\\?\").unwrap_or(package);
    Ok(package.to_owned())
}

/// A path dependency on the `rustgeek` crate of a checkout.
fn local_dependency(checkout: &Path) -> Result<String> {
    let root = fs::canonicalize(checkout)
        .map_err(|error| format!("cannot open {}: {error}", checkout.display()))?;
    let package = [root.join("crates/rustgeek"), root.clone()]
        .into_iter()
        .find(|dir| {
            fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|manifest| manifest.contains("name = \"rustgeek\""))
        })
        .ok_or_else(|| format!("{} is not a RustGeek checkout", checkout.display()))?;
    let package = package
        .to_str()
        .ok_or("the path to RustGeek is not valid UTF-8")?;
    // Windows' canonical paths start with `\\?\`, which cargo does not accept.
    let package = package.strip_prefix(r"\\?\").unwrap_or(package);
    Ok(format!("path = {package:?}"))
}
