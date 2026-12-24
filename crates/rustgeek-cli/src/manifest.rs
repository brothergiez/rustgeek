//! The record of files written by `geek new` and `geek make:*`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::Result;

/// Bumped when the scaffold layout changes in a way `geek upgrade` must apply.
/// Every bump needs a matching migration in `upgrade`.
pub(crate) const TEMPLATE_VERSION: u32 = 2;

/// Projects created before the manifest existed.
pub(crate) const UNKNOWN_TEMPLATE: u32 = 0;

const PATH: &str = ".geek/manifest.toml";

/// The generated files of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub(crate) template: u32,
    pub(crate) files: Vec<Entry>,
}

/// One generated file and the hash of the contents the generator wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) path: String,
    pub(crate) hash: String,
    pub(crate) origin: String,
}

/// Writes the manifest for a project `geek new` has just created.
pub(crate) fn write_new(root: &Path, files: &[&str]) -> Result<()> {
    let mut entries = Vec::new();
    for path in files {
        entries.push(entry(root, path, "new")?);
    }
    store(
        root,
        &Manifest {
            template: TEMPLATE_VERSION,
            files: entries,
        },
    )
}

/// Records files a generator created.
///
/// A project without a manifest is left alone.
pub(crate) fn record_created(root: &Path, created: &[&str], origin: &str) -> Result<()> {
    let Some(mut manifest) = load(root)? else {
        return Ok(());
    };
    for path in created {
        manifest.files.retain(|entry| entry.path != *path);
        manifest.files.push(entry(root, path, origin)?);
    }
    store(root, &manifest)
}

/// Updates hashes of files the generator changed.
///
/// The hash moves only when the file still matched the manifest before the
/// change. An edited file keeps its original hash.
pub(crate) fn record_updates(root: &Path, before: &[(String, String)]) -> Result<()> {
    let Some(mut manifest) = load(root)? else {
        return Ok(());
    };
    for (path, previous) in before {
        let Some(entry) = manifest.files.iter_mut().find(|entry| entry.path == *path) else {
            continue;
        };
        if entry.hash == *previous {
            entry.hash = hash_file(&root.join(path))?;
        }
    }
    store(root, &manifest)
}

/// Hash of a project file, taken before a generator edits it.
pub(crate) fn hash_path(root: &Path, path: &str) -> Result<String> {
    hash_file(&root.join(path))
}

/// Hash of file contents.
pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::from("sha256:");
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Reads the manifest, or `None` when the project has none.
pub(crate) fn load(root: &Path) -> Result<Option<Manifest>> {
    let path = root.join(PATH);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(None);
    };
    let mut template = None;
    let mut entries = Vec::new();
    let mut current = Entry {
        path: String::new(),
        hash: String::new(),
        origin: String::new(),
    };
    let mut in_file = false;
    for line in text.lines() {
        let line = line.trim();
        if line == "[[files]]" {
            if in_file {
                entries.push(current);
            }
            current = Entry {
                path: String::new(),
                hash: String::new(),
                origin: String::new(),
            };
            in_file = true;
            continue;
        }
        if let Some(value) = line.strip_prefix("template = ") {
            template = Some(
                value
                    .parse()
                    .map_err(|_| format!("invalid template version {value}"))?,
            );
            continue;
        }
        if !in_file {
            continue;
        }
        if let Some(value) = line.strip_prefix("path = ") {
            current.path = unquote(value)?;
        } else if let Some(value) = line.strip_prefix("hash = ") {
            current.hash = unquote(value)?;
        } else if let Some(value) = line.strip_prefix("origin = ") {
            current.origin = unquote(value)?;
        }
    }
    if in_file {
        entries.push(current);
    }
    let template = template.ok_or("the manifest has no template version")?;
    Ok(Some(Manifest {
        template,
        files: entries,
    }))
}

/// Writes `manifest`, replacing any previous one.
pub(crate) fn store(root: &Path, manifest: &Manifest) -> Result<()> {
    let mut entries = manifest.files.clone();
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    let mut text = format!(
        "# Written by geek. The hashes are the files as the generator left them.\ntemplate = {}\ncli = \"{}\"\n",
        manifest.template,
        env!("CARGO_PKG_VERSION")
    );
    for entry in &entries {
        let _ = write!(
            text,
            "\n[[files]]\npath = \"{}\"\nhash = \"{}\"\norigin = \"{}\"\n",
            entry.path, entry.hash, entry.origin
        );
    }
    let path = root.join(PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn entry(root: &Path, path: &str, origin: &str) -> Result<Entry> {
    Ok(Entry {
        path: path.replace('\\', "/"),
        hash: hash_file(&root.join(path))?,
        origin: origin.to_owned(),
    })
}

fn hash_file(path: &Path) -> Result<String> {
    Ok(hash_bytes(&fs::read(path)?))
}

fn unquote(value: &str) -> Result<String> {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid manifest value {value}").into())
}
