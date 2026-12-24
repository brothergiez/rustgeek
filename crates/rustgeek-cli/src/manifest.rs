//! The record of files written by `geek new` and `geek make:*`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::Result;

/// Bumped when the scaffold layout changes in a way a later upgrade must know.
pub(crate) const TEMPLATE_VERSION: u32 = 1;

const PATH: &str = ".geek/manifest.toml";

/// One generated file and the hash of the contents the generator wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: String,
    hash: String,
    origin: String,
}

/// Writes the manifest for a project `geek new` has just created.
pub(crate) fn write_new(root: &Path, files: &[&str]) -> Result<()> {
    let mut entries = Vec::new();
    for path in files {
        entries.push(entry(root, path, "new")?);
    }
    store(root, &entries)
}

/// Records files a generator created.
///
/// A project without a manifest is left alone.
pub(crate) fn record_created(root: &Path, created: &[&str], origin: &str) -> Result<()> {
    let Some(mut entries) = load(root)? else {
        return Ok(());
    };
    for path in created {
        entries.retain(|entry| entry.path != *path);
        entries.push(entry(root, path, origin)?);
    }
    store(root, &entries)
}

/// Updates hashes of files the generator changed.
///
/// The hash moves only when the file still matched the manifest before the
/// change. An edited file keeps its original hash.
pub(crate) fn record_updates(root: &Path, before: &[(String, String)]) -> Result<()> {
    let Some(mut entries) = load(root)? else {
        return Ok(());
    };
    for (path, previous) in before {
        let Some(entry) = entries.iter_mut().find(|entry| entry.path == *path) else {
            continue;
        };
        if entry.hash == *previous {
            entry.hash = hash_file(&root.join(path))?;
        }
    }
    store(root, &entries)
}

/// Hash of a project file, taken before a generator edits it.
pub(crate) fn hash_path(root: &Path, path: &str) -> Result<String> {
    hash_file(&root.join(path))
}

fn entry(root: &Path, path: &str, origin: &str) -> Result<Entry> {
    Ok(Entry {
        path: path.replace('\\', "/"),
        hash: hash_file(&root.join(path))?,
        origin: origin.to_owned(),
    })
}

fn hash_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(bytes);
    let mut hex = String::from("sha256:");
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn store(root: &Path, entries: &[Entry]) -> Result<()> {
    let mut entries = entries.to_vec();
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    let mut text = format!(
        "# Written by geek. The hashes are the files as the generator left them.\ntemplate = {TEMPLATE_VERSION}\ncli = \"{}\"\n",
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

fn load(root: &Path) -> Result<Option<Vec<Entry>>> {
    let path = root.join(PATH);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(None);
    };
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
    Ok(Some(entries))
}

fn unquote(value: &str) -> Result<String> {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid manifest value {value}").into())
}
