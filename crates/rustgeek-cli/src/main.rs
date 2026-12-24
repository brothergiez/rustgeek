//! `geek`, the command line tool of the RustGeek framework.

mod make;
mod manifest;
mod migrate;
mod names;
mod new;
mod project;
mod queue;
mod report;
mod seed;
mod upgrade;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use crate::make::Kind;
use crate::project::Project;

/// The result of a command; errors are printed to the user.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Parser)]
#[command(name = "geek", version, about = "Build REST APIs with RustGeek")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Arguments handed to cargo, such as `--release`.
#[derive(Debug, Args)]
struct CargoArgs {
    /// Arguments passed to cargo, such as `--release`.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a new project
    New {
        /// The directory to create; its name is the package name
        name: PathBuf,
        /// Depend on a local RustGeek checkout instead of the Git repository
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Update generated files to the current scaffold
    Upgrade {
        /// Show the changes without writing them
        #[arg(long)]
        dry_run: bool,
        /// Record a manifest for a project created before `geek` wrote one
        #[arg(long)]
        adopt: bool,
    },
    /// Run the application (`cargo run`)
    Serve(CargoArgs),
    /// Compile the application (`cargo build`)
    Build(CargoArgs),
    /// Run the tests (`cargo test`)
    Test(CargoArgs),
    /// Type check the application (`cargo check`)
    Check(CargoArgs),
    /// Create a controller and register its routes
    #[command(name = "make:controller")]
    MakeController {
        /// Such as `UserController` or `user`
        name: String,
    },
    /// Create a service and register it in the container
    #[command(name = "make:service")]
    MakeService {
        /// Such as `UserService` or `user`
        name: String,
    },
    /// Create a model
    #[command(name = "make:model")]
    MakeModel {
        /// Such as `User`
        name: String,
    },
    /// Create a middleware
    #[command(name = "make:middleware")]
    MakeMiddleware {
        /// Such as `AuthMiddleware` or `auth`
        name: String,
    },
    /// Create the up and down scripts of a migration
    #[command(name = "make:migration")]
    MakeMigration {
        /// Such as `create_users`
        name: String,
    },
    /// Create a background job and register it with the worker
    #[command(name = "make:job")]
    MakeJob {
        /// Such as `SendWelcome` or `send_welcome`
        name: String,
    },
    /// Run the queue worker
    #[command(name = "queue:work")]
    QueueWork(CargoArgs),
    /// List failed jobs
    #[command(name = "queue:failed")]
    QueueFailed,
    /// Retry a failed job, or every failed job
    #[command(name = "queue:retry")]
    QueueRetry {
        /// The job id. Omit it to retry every failed job.
        id: Option<String>,
    },
    /// Delete a failed job, or every failed job
    #[command(name = "queue:forget")]
    QueueForget {
        /// The job id. Omit it to delete every failed job.
        id: Option<String>,
    },
    /// Create a seed script
    #[command(name = "make:seed")]
    MakeSeed {
        /// Such as `users`
        name: String,
    },
    /// Run seed scripts
    Seed {
        /// One seed name, such as `users`. Omit it to run every seed.
        name: Option<String>,
    },
    /// Apply pending migrations, or manage them with a subcommand
    Migrate {
        #[command(subcommand)]
        action: Option<MigrateAction>,
    },
    /// Revert the most recent migrations
    #[command(name = "migrate:rollback")]
    MigrateRollback {
        /// How many migrations to revert
        #[arg(long, default_value_t = 1)]
        steps: usize,
    },
    /// Show which migrations are applied
    #[command(name = "migrate:status")]
    MigrateStatus,
    /// List the routes of the application
    Routes(CargoArgs),
    /// Write the OpenAPI document of the application
    #[command(name = "openapi:generate")]
    OpenapiGenerate {
        /// Where to write it; `-` prints to standard output
        #[arg(short, long, default_value = "openapi.json")]
        output: PathBuf,
        #[command(flatten)]
        cargo: CargoArgs,
    },
}

#[derive(Debug, Subcommand)]
enum MigrateAction {
    /// Create the up and down scripts of a migration
    Create {
        /// Such as `create_users`
        name: String,
    },
    /// Apply pending migrations
    Up,
    /// Show which migrations are applied
    Status,
    /// Revert the most recent migrations
    Rollback {
        /// How many migrations to revert
        #[arg(long, default_value_t = 1)]
        steps: usize,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            // Such as why a database refused the connection.
            let mut cause = error.source();
            while let Some(error) = cause {
                eprintln!("  caused by: {error}");
                cause = error.source();
            }
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<ExitCode> {
    let project = || Project::find(&std::env::current_dir()?);
    match command {
        Command::New { name, path } => new::create(&name, path.as_deref())?,
        Command::Upgrade { dry_run, adopt } => upgrade::run(&project()?, dry_run, adopt)?,
        Command::Serve(cargo) => return project()?.cargo("run", &cargo.args),
        Command::Build(cargo) => return project()?.cargo("build", &cargo.args),
        Command::Test(cargo) => return project()?.cargo("test", &cargo.args),
        Command::Check(cargo) => return project()?.cargo("check", &cargo.args),
        Command::MakeController { name } => make::generate(&project()?, Kind::Controller, &name)?,
        Command::MakeService { name } => make::generate(&project()?, Kind::Service, &name)?,
        Command::MakeModel { name } => make::generate(&project()?, Kind::Model, &name)?,
        Command::MakeMiddleware { name } => make::generate(&project()?, Kind::Middleware, &name)?,
        Command::MakeMigration { name }
        | Command::Migrate {
            action: Some(MigrateAction::Create { name }),
        } => migrate::create(&project()?, &name)?,
        Command::MakeJob { name } => make::generate(&project()?, Kind::Job, &name)?,
        Command::QueueWork(cargo) => return queue::work(&project()?, &cargo.args),
        Command::QueueFailed => queue::failed(&project()?)?,
        Command::QueueRetry { id } => queue::retry(&project()?, id.as_deref())?,
        Command::QueueForget { id } => queue::forget(&project()?, id.as_deref())?,
        Command::MakeSeed { name } => seed::create(&project()?, &name)?,
        Command::Seed { name } => seed::run(&project()?, name.as_deref())?,
        Command::Migrate {
            action: None | Some(MigrateAction::Up),
        } => migrate::run(&project()?, migrate::Action::Up)?,
        Command::MigrateStatus
        | Command::Migrate {
            action: Some(MigrateAction::Status),
        } => migrate::run(&project()?, migrate::Action::Status)?,
        Command::MigrateRollback { steps }
        | Command::Migrate {
            action: Some(MigrateAction::Rollback { steps }),
        } => migrate::run(&project()?, migrate::Action::Rollback(steps))?,
        Command::Routes(cargo) => report::routes(&project()?, &cargo.args)?,
        Command::OpenapiGenerate { output, cargo } => {
            report::openapi(&project()?, &output, &cargo.args)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn declares_a_consistent_command_line() {
        Cli::command().debug_assert();
    }

    #[test]
    fn passes_flags_to_cargo() {
        let cli = Cli::parse_from(["geek", "build", "--release", "--locked"]);
        let Command::Build(cargo) = cli.command else {
            panic!("expected build");
        };
        assert_eq!(cargo.args, ["--release", "--locked"]);
    }
}
