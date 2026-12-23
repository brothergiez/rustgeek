//! The application a command works on.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::Result;

/// A Cargo package.
#[derive(Debug)]
pub(crate) struct Project {
    pub(crate) root: PathBuf,
}

impl Project {
    /// The closest package at or above `directory`.
    pub(crate) fn find(directory: &Path) -> Result<Self> {
        directory
            .ancestors()
            .find(|dir| dir.join("Cargo.toml").is_file())
            .map(|root| Self {
                root: root.to_owned(),
            })
            .ok_or_else(|| "no Cargo.toml found; run this inside a project".into())
    }

    /// A cargo command running in the project.
    pub(crate) fn command(&self, subcommand: &str, args: &[String]) -> Command {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
        let mut command = Command::new(cargo);
        command.arg(subcommand).args(args).current_dir(&self.root);
        command
    }

    /// Runs cargo and exits the way it did.
    pub(crate) fn cargo(&self, subcommand: &str, args: &[String]) -> Result<ExitCode> {
        let status = self.command(subcommand, args).status()?;
        let code = status.code().and_then(|code| u8::try_from(code).ok());
        Ok(ExitCode::from(code.unwrap_or(1)))
    }
}
