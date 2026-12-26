#![allow(missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A fresh directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("geek-cli-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn geek(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_geek"))
        .args(args)
        .current_dir(directory)
        .env_remove("DATABASE_URL")
        .output()
        .unwrap()
}

#[track_caller]
fn succeed(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[track_caller]
fn fail(output: Output) -> String {
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn file_hash(path: &Path) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(fs::read(path).unwrap());
    let mut hex = String::from("sha256:");
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn scaffold(temp: &TempDir) -> PathBuf {
    let workspace = workspace();
    let checkout = workspace.to_str().unwrap();
    succeed(geek(&temp.0, &["new", "demo-api", "--path", checkout]));
    temp.0.join("demo-api")
}

const GENERATORS: [[&str; 2]; 7] = [
    ["make:controller", "UserController"],
    ["make:service", "user"],
    ["make:model", "User"],
    ["make:middleware", "AuthMiddleware"],
    ["make:job", "SendWelcome"],
    ["make:migration", "create_users"],
    ["make:seed", "users"],
];

#[test]
fn creates_a_project() {
    let temp = TempDir::new("new");
    let project = scaffold(&temp);

    for path in [
        "Cargo.toml",
        "geek.toml",
        ".env.example",
        "README.md",
        "migrations",
        "tests",
        "src/main.rs",
        "src/app.rs",
        "src/routes.rs",
        "src/controllers",
        "src/services",
        "src/repositories",
        "src/models",
        "src/requests",
        "src/middleware",
        "src/config",
        "src/jobs",
        ".geek/manifest.toml",
    ] {
        assert!(project.join(path).exists(), "{path}");
    }
    let manifest = read(project.join("Cargo.toml"));
    assert!(manifest.contains("name = \"demo-api\""), "{manifest}");
    assert!(!manifest.contains("{{"), "{manifest}");
    assert!(read(project.join("src/main.rs")).contains("demo_api::app::build"));
    let generated = read(project.join(".geek/manifest.toml"));
    assert!(generated.contains("template = 2"), "{generated}");
    assert!(
        generated.contains(&format!("cli = \"{}\"", env!("CARGO_PKG_VERSION"))),
        "{generated}"
    );
    assert!(
        generated.contains(&file_hash(&project.join("src/main.rs"))),
        "{generated}"
    );

    let error = fail(geek(&temp.0, &["new", "demo-api"]));
    assert!(error.contains("not empty"), "{error}");
    for name in ["test", "type", "1api"] {
        fail(geek(&temp.0, &["new", name]));
        assert!(!temp.0.join(name).exists(), "{name}");
    }
}

#[test]
fn depends_on_the_crates_io_release_by_default() {
    let temp = TempDir::new("registry");

    succeed(geek(&temp.0, &["new", "api"]));

    let project = temp.0.join("api");
    let manifest = read(project.join("Cargo.toml"));
    let version = env!("RUSTGEEK_VERSION");
    assert!(
        manifest.contains(&format!("rustgeek = {{ version = \"={version}\"")),
        "{manifest}"
    );
    assert!(
        manifest.contains("This file is the source of truth for crate versions and features."),
        "{manifest}"
    );
    assert!(
        manifest.contains("rustgeek-openapi = \"=1.2.1\""),
        "{manifest}"
    );
    assert!(
        manifest.contains("rustgeek-jobs = \"=1.2.1\""),
        "{manifest}"
    );
    assert!(
        manifest.contains("rustgeek-testing = \"=1.2.0\""),
        "{manifest}"
    );
    assert!(!project.join(".cargo/config.toml").exists());
}

#[test]
fn generators_wire_new_items_into_the_project() {
    let temp = TempDir::new("make");
    let project = scaffold(&temp);
    // Generators work from any directory of the project.
    let source = project.join("src");

    for args in GENERATORS {
        succeed(geek(&source, &args));
    }

    assert!(read(source.join("routes.rs")).contains("    app.controller::<UserController>();"));
    let controllers = read(source.join("controllers/mod.rs"));
    assert!(controllers.contains("mod user_controller;\npub use user_controller::UserController;"));
    assert!(read(source.join("controllers/user_controller.rs")).contains("\"/users\""));
    assert!(
        read(source.join("services/mod.rs"))
            .contains("    app.services().add::<UserService>(Lifetime::Singleton);")
    );
    assert!(read(source.join("models/mod.rs")).contains("pub use user::User;"));
    assert!(read(source.join("middleware/mod.rs")).contains("pub use auth_middleware::"));
    assert!(read(source.join("jobs/send_welcome.rs")).contains("struct SendWelcome"));
    assert!(
        read(source.join("jobs/mod.rs")).contains("worker = worker.register::<SendWelcome>();")
    );
    assert_eq!(fs::read_dir(project.join("migrations")).unwrap().count(), 3);
    assert!(project.join("seeds/users.sql").exists());
    let generated = read(project.join(".geek/manifest.toml"));
    assert!(
        generated.contains("path = \"src/controllers/user_controller.rs\""),
        "{generated}"
    );
    assert!(
        generated.contains("origin = \"make:migration\""),
        "{generated}"
    );

    let error = fail(geek(&project, &["make:model", "user"]));
    assert!(error.contains("already exists"), "{error}");
    fail(geek(&project, &["make:model", "../escape"]));
}

#[test]
fn keeps_the_original_hash_of_an_edited_generated_file() {
    let temp = TempDir::new("manifest");
    let project = scaffold(&temp);
    let manifest = read(project.join(".geek/manifest.toml"));
    let original = manifest
        .split("path = \"src/routes.rs\"")
        .nth(1)
        .and_then(|rest| rest.lines().find(|line| line.starts_with("hash = ")))
        .unwrap()
        .to_owned();

    let routes = project.join("src/routes.rs");
    let mut edited = read(routes.clone());
    edited.push_str("// edited\n");
    fs::write(&routes, edited).unwrap();
    succeed(geek(&project, &["make:controller", "Post"]));

    let updated = read(project.join(".geek/manifest.toml"));
    let kept = updated
        .split("path = \"src/routes.rs\"")
        .nth(1)
        .and_then(|rest| rest.lines().find(|line| line.starts_with("hash = ")))
        .unwrap();
    assert_eq!(kept, original);
    assert!(updated.contains("path = \"src/controllers/post_controller.rs\""));
}

#[test]
fn updates_the_hash_of_an_untouched_generated_file() {
    let temp = TempDir::new("pristine");
    let project = scaffold(&temp);
    let routes = project.join("src/routes.rs");
    let original = file_hash(&routes);

    succeed(geek(&project, &["make:controller", "Post"]));

    let updated = file_hash(&routes);
    assert_ne!(updated, original);
    let manifest = read(project.join(".geek/manifest.toml"));
    assert!(manifest.contains(&updated), "{manifest}");
    assert!(!manifest.contains(&original), "{manifest}");
}

#[test]
fn upgrade_reports_a_current_template() {
    let temp = TempDir::new("upgrade");
    let project = scaffold(&temp);

    let output = succeed(geek(&project, &["upgrade"]));

    assert!(output.contains("template 2 is current"), "{output}");
}

#[test]
fn upgrade_adopts_a_project_created_before_the_manifest() {
    let temp = TempDir::new("adopt");
    let project = scaffold(&temp);
    succeed(geek(&project, &["make:controller", "Post"]));
    fs::remove_dir_all(project.join(".geek")).unwrap();

    let missing = fail(geek(&project, &["upgrade"]));
    assert!(missing.contains("--adopt"), "{missing}");

    let dry = succeed(geek(&project, &["upgrade", "--adopt", "--dry-run"]));
    assert!(dry.contains("dry run"), "{dry}");
    assert!(!project.join(".geek/manifest.toml").exists());

    let output = succeed(geek(&project, &["upgrade", "--adopt"]));
    assert!(output.contains("recorded .geek/manifest.toml"), "{output}");
    assert!(project.join(".geek/manifest.toml").exists());
    let current = succeed(geek(&project, &["upgrade"]));
    assert!(current.contains("template 2 is current"), "{current}");
}

#[test]
fn upgrade_refuses_a_scaffold_file_that_no_longer_matches() {
    let temp = TempDir::new("diverged");
    let project = scaffold(&temp);
    fs::remove_dir_all(project.join(".geek")).unwrap();
    fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();

    let error = fail(geek(&project, &["upgrade", "--adopt"]));

    assert!(error.contains("src/main.rs differs"), "{error}");
    assert!(project.join(".geek/manifest.toml").exists());
}

#[test]
fn generators_work_without_a_manifest() {
    let temp = TempDir::new("no-manifest");
    let project = scaffold(&temp);
    fs::remove_dir_all(project.join(".geek")).unwrap();

    succeed(geek(&project, &["make:controller", "Post"]));

    assert!(!project.join(".geek/manifest.toml").exists());
    assert!(project.join("src/controllers/post_controller.rs").exists());
}

#[test]
fn explains_how_to_register_without_markers() {
    let temp = TempDir::new("markers");
    let project = scaffold(&temp);
    fs::write(project.join("src/routes.rs"), "// hand written\n").unwrap();

    let output = succeed(geek(&project, &["make:controller", "Post"]));

    assert!(
        output.contains("app.controller::<PostController>();"),
        "{output}"
    );
    assert_eq!(read(project.join("src/routes.rs")), "// hand written\n");
}

#[test]
fn migrations_need_a_database_url() {
    let temp = TempDir::new("database");
    let project = scaffold(&temp);

    let error = fail(geek(&project, &["migrate:status"]));

    assert!(error.contains("DATABASE_URL"), "{error}");
}

#[test]
fn creates_a_seed_and_requires_a_database_url() {
    let temp = TempDir::new("seed");
    let project = scaffold(&temp);

    let output = succeed(geek(&project, &["make:seed", "users"]));
    assert!(output.contains("created seeds/users.sql"), "{output}");
    assert!(project.join("seeds/users.sql").exists());

    let error = fail(geek(&project, &["seed"]));
    assert!(error.contains("DATABASE_URL"), "{error}");
}

#[test]
fn creates_a_job_and_sync_queue_has_nothing_to_work() {
    let temp = TempDir::new("job");
    let project = scaffold(&temp);

    let output = succeed(geek(&project, &["make:job", "SendWelcome"]));
    assert!(
        output.contains("created src/jobs/send_welcome.rs"),
        "{output}"
    );
    assert!(
        read(project.join("src/jobs/mod.rs"))
            .contains("worker = worker.register::<SendWelcome>();")
    );

    let work = succeed(geek(&project, &["queue:work"]));
    assert!(work.contains("nothing to work"), "{work}");
    let failed = succeed(geek(&project, &["queue:failed"]));
    assert!(failed.contains("no failed jobs"), "{failed}");
}

/// Compiles a generated project, which takes a while. Run it with
/// `cargo test -p rustgeek-cli -- --ignored`.
#[test]
#[ignore = "compiles a whole project"]
fn generated_project_builds_and_passes_its_tests() {
    let temp = TempDir::new("build");
    let project = scaffold(&temp);
    for args in GENERATORS {
        succeed(geek(&project, &args));
    }
    let cargo = |args: &[&str]| {
        let output = Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&project)
            .env("CARGO_TARGET_DIR", temp.0.join("target"))
            .output()
            .unwrap();
        succeed(output);
    };

    cargo(&["fmt", "--check"]);
    cargo(&["clippy", "--all-targets", "--", "-D", "warnings"]);
    cargo(&["test"]);

    let routes = succeed(geek(&project, &["routes"]));
    assert!(routes.contains("/users/:id<uint>"), "{routes}");
    succeed(geek(&project, &["openapi:generate"]));
    assert!(read(project.join("openapi.json")).contains("\"/users/{id}\""));
}
