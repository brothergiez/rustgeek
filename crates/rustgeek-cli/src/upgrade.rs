//! `geek upgrade`: bring a generated project up to the current scaffold.

use std::fs;
use std::path::Path;

use crate::Result;
use crate::manifest::{self, Entry, Manifest, TEMPLATE_VERSION, UNKNOWN_TEMPLATE};
use crate::project::Project;

/// Files `geek make:*` inserts into. Upgrade patches these and never replaces them.
const PATCHED: &[&str] = &[
    "src/routes.rs",
    "src/controllers/mod.rs",
    "src/services/mod.rs",
    "src/models/mod.rs",
    "src/middleware/mod.rs",
    "src/jobs/mod.rs",
];

/// One step from the previous template version to `to`.
struct Migration {
    to: u32,
    changes: &'static [Change],
}

/// A scaffold change applied only when the file still matches the manifest.
///
/// The first migration will construct these variants. Until then the upgrade
/// command is in place and the current template needs no file changes.
#[allow(dead_code)]
enum Change {
    /// Rewrite a file the generators do not insert into.
    Replace { path: &'static str },
    /// Replace one snippet, leaving registrations and developer edits around it.
    Patch {
        path: &'static str,
        from: &'static str,
        to: &'static str,
    },
    /// Write a file the new scaffold added.
    Add { path: &'static str },
}

/// Migrations in order. Add one whenever [`TEMPLATE_VERSION`] increases.
const MIGRATIONS: &[Migration] = &[Migration {
    to: 2,
    changes: &[
        Change::Add {
            path: "src/jobs/mod.rs",
        },
        Change::Patch {
            path: "src/lib.rs",
            from: "pub mod controllers;\n",
            to: "pub mod controllers;\npub mod jobs;\n",
        },
        Change::Replace {
            path: "src/main.rs",
        },
        Change::Replace { path: "src/app.rs" },
        Change::Replace {
            path: "tests/api.rs",
        },
        Change::Patch {
            path: "geek.toml",
            from: "url = \"${DATABASE_URL:-}\"\n",
            to: "url = \"${DATABASE_URL:-}\"\n\n[queue]\n# sync runs a job during dispatch. Use database, redis or sqs with `geek queue:work`.\nconnection = \"sync\"\nname = \"default\"\n",
        },
        Change::Patch {
            path: "Cargo.toml",
            from: "features = [\"openapi\"]",
            to: "features = [\"openapi\", \"jobs\"]",
        },
    ],
}];

/// Upgrades the project, or records a manifest for a project that has none.
pub(crate) fn run(project: &Project, dry_run: bool, adopt: bool) -> Result<()> {
    validate_migrations()?;
    let name = package_name(&project.root)?;
    let mut adopted_now = false;
    let mut manifest = match manifest::load(&project.root)? {
        Some(manifest) => {
            if adopt {
                return Err(".geek/manifest.toml already exists".into());
            }
            manifest
        }
        None if adopt => {
            adopted_now = true;
            adopt_manifest(&project.root, &name)?
        }
        None => {
            return Err(
                "this project has no .geek/manifest.toml; run `geek upgrade --adopt` first".into(),
            );
        }
    };

    if manifest.template > TEMPLATE_VERSION {
        return Err(format!(
            "this project uses template {}, newer than this CLI ({TEMPLATE_VERSION})",
            manifest.template
        )
        .into());
    }

    if adopted_now && dry_run {
        println!("would record .geek/manifest.toml");
    } else if adopted_now {
        manifest::store(&project.root, &manifest)?;
        println!("recorded .geek/manifest.toml");
    }

    let started = manifest.template;
    if manifest.template == UNKNOWN_TEMPLATE {
        recognize(&project.root, &name, &mut manifest)?;
    }

    let mut pending = false;
    while manifest.template < TEMPLATE_VERSION {
        let next = manifest.template + 1;
        let migration = MIGRATIONS
            .iter()
            .find(|migration| migration.to == next)
            .ok_or_else(|| format!("no migration to template {next}"))?;
        apply(&project.root, &name, &mut manifest, migration, dry_run)?;
        manifest.template = next;
        pending = true;
    }

    let changed = adopted_now || pending || manifest.template != started;
    if dry_run {
        if changed {
            println!("dry run; no files written");
        } else {
            println!("template {TEMPLATE_VERSION} is current");
        }
        return Ok(());
    }

    if changed {
        manifest::store(&project.root, &manifest)?;
    }
    if pending || manifest.template != started {
        println!("upgraded to template {TEMPLATE_VERSION}");
    } else {
        println!("template {TEMPLATE_VERSION} is current");
    }
    Ok(())
}

/// Records the files that still match the scaffold this CLI generates.
fn adopt_manifest(root: &Path, name: &str) -> Result<Manifest> {
    let mut files = Vec::new();
    for (path, _) in crate::new::FILES {
        let file = root.join(path);
        if !file.is_file() {
            continue;
        }
        files.push(Entry {
            path: (*path).to_owned(),
            hash: baseline_hash(root, name, path)?,
            origin: "adopt".to_owned(),
        });
    }
    Ok(Manifest {
        template: UNKNOWN_TEMPLATE,
        files,
    })
}

/// Moves a project from before the manifest onto the current template when its
/// scaffold files still match.
fn recognize(root: &Path, name: &str, manifest: &mut Manifest) -> Result<()> {
    let mut blocked = Vec::new();
    for (path, _) in crate::new::FILES {
        if *path == "Cargo.toml" {
            continue;
        }
        match scaffold_state(root, name, path)? {
            State::Current => {}
            State::Missing => blocked.push(format!("{path} is missing")),
            State::Diverged => blocked.push(format!("{path} differs from the current scaffold")),
        }
    }
    if !blocked.is_empty() {
        for line in &blocked {
            eprintln!("{line}");
        }
        return Err(
            "update those files, then run `geek upgrade` again; edited files are left unchanged"
                .into(),
        );
    }
    manifest.template = TEMPLATE_VERSION;
    for (path, _) in crate::new::FILES {
        if root.join(path).is_file() {
            let hash = manifest::hash_path(root, path)?;
            if let Some(entry) = manifest.files.iter_mut().find(|entry| entry.path == *path) {
                entry.hash = hash;
            }
        }
    }
    Ok(())
}

fn apply(
    root: &Path,
    name: &str,
    manifest: &mut Manifest,
    migration: &Migration,
    dry_run: bool,
) -> Result<()> {
    let mut blocked = Vec::new();
    for change in migration.changes {
        match change {
            Change::Replace { path } => {
                if PATCHED.contains(path) || *path == "Cargo.toml" {
                    return Err(format!("{path} must be patched, not replaced").into());
                }
                match ready(root, manifest, path)? {
                    Ready::Yes => {
                        let contents = crate::new::render(path, name, "", None)?;
                        println!("update {path}");
                        if !dry_run {
                            write_file(root, path, &contents)?;
                            set_hash(manifest, path, &contents);
                        }
                    }
                    Ready::Edited => blocked.push(format!("{path} was edited")),
                    Ready::Missing => blocked.push(format!("{path} is missing")),
                }
            }
            Change::Patch { path, from, to } => match ready(root, manifest, path)? {
                Ready::Yes => {
                    let current = fs::read_to_string(root.join(path))?;
                    if !current.contains(from) {
                        blocked.push(format!("{path} no longer contains the expected text"));
                        continue;
                    }
                    let updated = current.replacen(from, to, 1);
                    println!("update {path}");
                    if !dry_run {
                        write_file(root, path, &updated)?;
                        set_hash(manifest, path, &updated);
                    }
                }
                Ready::Edited => blocked.push(format!("{path} was edited")),
                Ready::Missing => blocked.push(format!("{path} is missing")),
            },
            Change::Add { path } => {
                if root.join(path).exists() {
                    blocked.push(format!("{path} already exists"));
                    continue;
                }
                let contents = crate::new::render(path, name, "", None)?;
                println!("create {path}");
                if !dry_run {
                    write_file(root, path, &contents)?;
                    manifest.files.push(Entry {
                        path: (*path).to_owned(),
                        hash: manifest::hash_bytes(contents.as_bytes()),
                        origin: "upgrade".to_owned(),
                    });
                }
            }
        }
    }
    if !blocked.is_empty() {
        for line in &blocked {
            eprintln!("{line}");
        }
        return Err("upgrade stopped so edited files stay unchanged".into());
    }
    Ok(())
}

enum Ready {
    Yes,
    Edited,
    Missing,
}

enum State {
    Current,
    Diverged,
    Missing,
}

fn ready(root: &Path, manifest: &Manifest, path: &str) -> Result<Ready> {
    let file = root.join(path);
    if !file.is_file() {
        return Ok(Ready::Missing);
    }
    let Some(entry) = manifest.files.iter().find(|entry| entry.path == path) else {
        return Ok(Ready::Edited);
    };
    if manifest::hash_path(root, path)? == entry.hash {
        Ok(Ready::Yes)
    } else {
        Ok(Ready::Edited)
    }
}

fn scaffold_state(root: &Path, name: &str, path: &str) -> Result<State> {
    let file = root.join(path);
    if !file.is_file() {
        return Ok(State::Missing);
    }
    let current = fs::read_to_string(&file)?;
    let expected = crate::new::render(path, name, "", None)?;
    if current == expected {
        return Ok(State::Current);
    }
    if PATCHED.contains(&path) && contains_template(&current, &expected) {
        return Ok(State::Current);
    }
    Ok(State::Diverged)
}

fn contains_template(current: &str, expected: &str) -> bool {
    expected
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .all(|line| current.lines().any(|candidate| candidate.trim() == line))
}

fn baseline_hash(root: &Path, name: &str, path: &str) -> Result<String> {
    if path == "Cargo.toml" {
        return manifest::hash_path(root, path);
    }
    match scaffold_state(root, name, path)? {
        State::Current => manifest::hash_path(root, path),
        State::Diverged | State::Missing => {
            let expected = crate::new::render(path, name, "", None)?;
            Ok(manifest::hash_bytes(expected.as_bytes()))
        }
    }
}

fn set_hash(manifest: &mut Manifest, path: &str, contents: &str) {
    let hash = manifest::hash_bytes(contents.as_bytes());
    if let Some(entry) = manifest.files.iter_mut().find(|entry| entry.path == path) {
        entry.hash = hash;
    }
}

fn write_file(root: &Path, path: &str, contents: &str) -> Result<()> {
    let file = root.join(path);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(file, contents)?;
    Ok(())
}

fn validate_migrations() -> Result<()> {
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        let expected = u32::try_from(index).unwrap_or(u32::MAX) + 2;
        if migration.to != expected {
            return Err(format!(
                "migration {} should produce template {expected}",
                migration.to
            )
            .into());
        }
        for change in migration.changes {
            match change {
                Change::Replace { path } if PATCHED.contains(path) || *path == "Cargo.toml" => {
                    return Err(format!("{path} must be patched, not replaced").into());
                }
                Change::Replace { .. } | Change::Patch { .. } | Change::Add { .. } => {}
            }
        }
    }
    Ok(())
}

fn package_name(root: &Path) -> Result<String> {
    let text = fs::read_to_string(root.join("Cargo.toml"))?;
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("name = ") {
            return value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .map(str::to_owned)
                .ok_or_else(|| "Cargo.toml has an invalid package name".into());
        }
    }
    Err("Cargo.toml has no package name".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("geek-upgrade-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("src")).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_manifest(root: &Path, path: &str, contents: &str) {
        fs::write(root.join(path), contents).unwrap();
        manifest::store(
            root,
            &Manifest {
                template: 1,
                files: vec![Entry {
                    path: path.to_owned(),
                    hash: manifest::hash_bytes(contents.as_bytes()),
                    origin: "new".to_owned(),
                }],
            },
        )
        .unwrap();
    }

    #[test]
    fn replaces_a_file_that_still_matches_the_manifest() {
        let temp = Temp::new("replace");
        let original = crate::new::render("src/main.rs", "demo-api", "", None).unwrap();
        write_manifest(&temp.0, "src/main.rs", &original);
        let mut loaded = manifest::load(&temp.0).unwrap().unwrap();
        let migration = Migration {
            to: 2,
            changes: &[Change::Replace {
                path: "src/main.rs",
            }],
        };

        apply(&temp.0, "demo-api", &mut loaded, &migration, false).unwrap();

        assert_eq!(
            fs::read_to_string(temp.0.join("src/main.rs")).unwrap(),
            original
        );
    }

    #[test]
    fn leaves_an_edited_file_unchanged() {
        let temp = Temp::new("edited");
        write_manifest(&temp.0, "src/main.rs", "fn main() {}\n");
        fs::write(temp.0.join("src/main.rs"), "fn main() { /* edited */ }\n").unwrap();
        let mut loaded = manifest::load(&temp.0).unwrap().unwrap();
        let migration = Migration {
            to: 2,
            changes: &[Change::Replace {
                path: "src/main.rs",
            }],
        };

        let error = apply(&temp.0, "demo-api", &mut loaded, &migration, false).unwrap_err();

        assert!(error.to_string().contains("edited"), "{error}");
        assert_eq!(
            fs::read_to_string(temp.0.join("src/main.rs")).unwrap(),
            "fn main() { /* edited */ }\n"
        );
    }

    #[test]
    fn patches_a_marker_file_and_keeps_the_inserted_lines() {
        let temp = Temp::new("patch");
        let original = "fn register() {\n    // geek:controllers\n}\n";
        write_manifest(&temp.0, "src/routes.rs", original);
        let mut loaded = manifest::load(&temp.0).unwrap().unwrap();
        let migration = Migration {
            to: 2,
            changes: &[Change::Patch {
                path: "src/routes.rs",
                from: "fn register() {",
                to: "fn register(app: &mut App) {",
            }],
        };

        apply(&temp.0, "demo-api", &mut loaded, &migration, false).unwrap();

        let updated = fs::read_to_string(temp.0.join("src/routes.rs")).unwrap();
        assert!(
            updated.contains("fn register(app: &mut App) {"),
            "{updated}"
        );
        assert!(updated.contains("// geek:controllers"), "{updated}");
    }
}
