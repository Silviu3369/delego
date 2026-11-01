//! `delego-engine`: the Delego engine binary (ADR-002). One binary, three roles, always run as
//! separate processes: `core`, `worker` and `ctl`.
//!
//! M0 (T0.7): each role starts, logs its version and exits cleanly. No behaviour yet.

use clap::{Parser, ValueEnum};
use std::path::PathBuf;
use std::process::ExitCode;

/// Delego engine.
#[derive(Debug, Parser)]
#[command(name = "delego-engine", version)]
struct Args {
    /// Which role this process runs.
    #[arg(long, value_enum)]
    role: Role,

    /// Directory for log files. Default: %LOCALAPPDATA%\Delego\logs.
    #[arg(long)]
    log_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Role {
    /// Long-lived: registry, policy decisions, approvals, scheduler, supervision.
    Core,
    /// Claims runs and executes them.
    Worker,
    /// Command-line client to Core, for development, tests and diagnostics.
    Ctl,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Core => "core",
            Role::Worker => "worker",
            Role::Ctl => "ctl",
        }
    }
}

/// The installed location of the logs. Computed here, in the binary; library crates only ever
/// receive a path.
fn default_log_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Delego").join("logs"))
}

fn main() -> ExitCode {
    let args = Args::parse();
    let Some(log_dir) = args.log_dir.or_else(default_log_dir) else {
        eprintln!("delego-engine: LOCALAPPDATA is not set; pass --log-dir");
        return ExitCode::from(2);
    };
    if let Err(error) = delego_observability::init_file_logging(&log_dir, args.role.name()) {
        eprintln!("delego-engine: {error}");
        return ExitCode::from(1);
    }

    let version = env!("CARGO_PKG_VERSION");
    tracing::info!(role = args.role.name(), version, "starting");
    // No behaviour in M0: the role exits right away.
    tracing::info!(role = args.role.name(), version, "stopping");
    ExitCode::SUCCESS
}
