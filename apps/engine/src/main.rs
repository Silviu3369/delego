//! `delego-engine`: the Delego engine binary (ADR-002). One binary, three roles, always run as
//! separate processes: `core`, `worker` and `ctl`; and `restore` (M7 T7.4), run once into an
//! empty data folder while no Core holds it.

mod accounts;
mod agents;
mod approvals;
mod backup;
mod brief;
mod bundle;
mod catalogue;
mod clock;
mod core;
mod ctl;
mod diagnostics;
mod first_party;
mod grants;
mod knowledge;
mod knowledge_decide;
mod lanes;
mod library;
mod memory;
mod migration;
mod package;
mod paths;
mod planning;
mod plans;
mod providers;
mod reading;
mod relations;
mod reports;
mod restore;
mod retention;
mod routines;
mod schedule;
mod sealer;
mod sources;
mod studio;
mod tools;
mod toolservers;
mod update;
mod verify;
mod worker;

use clap::{Parser, ValueEnum};
use paths::Paths;
use std::path::PathBuf;
use std::process::ExitCode;

/// Delego engine.
#[derive(Debug, Parser)]
#[command(name = "delego-engine", version)]
struct Args {
    /// Which role this process runs.
    #[arg(long, value_enum)]
    role: Role,

    /// Directory for the database and runtime files. Default: %LOCALAPPDATA%\Delego.
    #[arg(long)]
    data_dir: Option<PathBuf>,

    /// Directory for log files. Default: <data dir>\logs.
    #[arg(long)]
    log_dir: Option<PathBuf>,

    /// The backup folder to restore (`--role restore` only).
    #[arg(long)]
    from: Option<PathBuf>,

    /// The `ctl` command.
    #[command(subcommand)]
    command: Option<ctl::CtlCommand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Role {
    /// Long-lived: registry, policy decisions, approvals, scheduler, supervision.
    Core,
    /// Claims runs and executes them.
    Worker,
    /// Command-line client to Core, for development, tests and diagnostics.
    Ctl,
    /// Restores a backup (`--from`) into an empty data folder, then exits (M7 T7.4).
    Restore,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Core => "core",
            Role::Worker => "worker",
            Role::Ctl => "ctl",
            Role::Restore => "restore",
        }
    }
}

/// The installed location of Delego's data. Computed here, in the binary; library crates only
/// ever receive a path.
fn default_data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Delego"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = Args::parse();
    let Some(data) = args.data_dir.or_else(default_data_dir) else {
        eprintln!("delego-engine: LOCALAPPDATA is not set; pass --data-dir");
        return ExitCode::from(2);
    };
    let logs = args.log_dir.unwrap_or_else(|| data.join("logs"));
    if let Err(error) = delego_observability::init_file_logging(&logs, args.role.name()) {
        eprintln!("delego-engine: {error}");
        return ExitCode::from(1);
    }
    let paths = Paths { data, logs };
    let version = env!("CARGO_PKG_VERSION");
    tracing::info!(role = args.role.name(), version, "starting");

    if args.from.is_some() && args.role != Role::Restore {
        eprintln!("delego-engine: --from is for --role restore only");
        return ExitCode::from(2);
    }
    let code = match (args.role, args.command) {
        (Role::Ctl, Some(command)) => match ctl::run(paths, command).await {
            Ok(code) => ExitCode::from(code),
            Err(error) => {
                eprintln!("delego-engine ctl: {error}");
                ExitCode::from(2)
            }
        },
        (Role::Ctl, None) => {
            eprintln!("delego-engine ctl: a command is required (see --help)");
            ExitCode::from(2)
        }
        (_, Some(_)) => {
            eprintln!("delego-engine: commands are for --role ctl only");
            ExitCode::from(2)
        }
        (Role::Core, None) => match core::run(paths).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(core::CoreError::NameTaken { name, file }) => {
                eprintln!(
                    "delego-engine core: the pipe name {name} is already taken, possibly by another program squatting it. Core does not start. Delete {} to generate a new random name.",
                    file.display()
                );
                tracing::error!(%name, "pipe name taken; not starting");
                ExitCode::from(3)
            }
            Err(core::CoreError::AlreadyRunning) => {
                eprintln!(
                    "delego-engine core: Core is already running for this data directory; this one does not start."
                );
                tracing::warn!("Core already running; not starting");
                ExitCode::from(4)
            }
            Err(core::CoreError::Other(error)) => {
                eprintln!("delego-engine core: {error}");
                ExitCode::from(1)
            }
        },
        (Role::Restore, None) => {
            let Some(from) = args.from else {
                eprintln!("delego-engine restore: --from <backup folder> is required");
                return ExitCode::from(2);
            };
            match restore::run(&paths, &from).await {
                Ok(restored) => {
                    tracing::info!(backup = %restored.backup_id, "restored");
                    println!("{}", restored.to_json());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    tracing::warn!(%error, "not restored");
                    eprintln!("delego-engine restore: {error}");
                    ExitCode::from(1)
                }
            }
        }
        (Role::Worker, None) => match worker::run(paths).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("delego-engine worker: {error}");
                tracing::error!(%error, "worker stopped");
                ExitCode::from(1)
            }
        },
    };
    tracing::info!(role = args.role.name(), version, "stopping");
    code
}
