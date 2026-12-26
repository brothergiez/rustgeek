//! Records the `rustgeek` version this CLI was built against, and checks that
//! `crate-versions.txt` matches the workspace pins.
//!
//! `geek new` writes those versions into the application `Cargo.toml`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let crate_manifest = manifest_dir.join("Cargo.toml");
    let workspace_manifest = manifest_dir.join("../../Cargo.toml");
    let versions = manifest_dir.join("crate-versions.txt");
    println!("cargo:rerun-if-changed={}", crate_manifest.display());
    println!("cargo:rerun-if-changed={}", workspace_manifest.display());
    println!("cargo:rerun-if-changed={}", versions.display());

    let table = read(&versions);
    let version = table_version(&table, "rustgeek").unwrap_or_else(|| {
        dependency_version(&read(&crate_manifest))
            .or_else(|| dependency_version(&read(&workspace_manifest)))
            .unwrap_or_else(|| panic!("rustgeek dependency version is missing"))
    });
    println!("cargo:rustc-env=RUSTGEEK_VERSION={version}");

    let workspace = read(&workspace_manifest);
    if !workspace.is_empty() {
        let expected = workspace_versions(&workspace);
        let actual = parse_table(&table);
        if expected != actual {
            panic!("crate-versions.txt does not match the workspace dependency versions");
        }
    }
}

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn parse_table(table: &str) -> BTreeMap<String, String> {
    table
        .lines()
        .filter_map(|line| {
            let (name, version) = line.split_once('=')?;
            Some((name.to_owned(), version.to_owned()))
        })
        .collect()
}

fn table_version(table: &str, name: &str) -> Option<String> {
    parse_table(table).get(name).cloned()
}

fn workspace_versions(manifest: &str) -> BTreeMap<String, String> {
    manifest
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, rest) = line.split_once(" = ")?;
            if name != "rustgeek" && !name.starts_with("rustgeek-") {
                return None;
            }
            let version = rest.split("version").nth(1)?.split('"').nth(1)?;
            Some((name.to_owned(), version.trim_start_matches('=').to_owned()))
        })
        .collect()
}

fn dependency_version(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let line = line.trim();
        if !(line.starts_with("rustgeek ") || line.starts_with("rustgeek=")) {
            return None;
        }
        let version = line.split("version").nth(1)?;
        let version = version.split('"').nth(1)?;
        Some(version.trim_start_matches('=').to_owned())
    })
}
