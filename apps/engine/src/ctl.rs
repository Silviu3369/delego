//! `ctl`: the command-line client to Core, for development, tests and diagnostics.
//!
//! It checks Core before sending anything (security.md §6) and prints every answer as one line
//! of JSON. `approval decide` exists only in development builds (`dev-approvals`, ADR-012).

use crate::paths::{Paths, read_pipe_name};
use crate::verify::check_server;
use crate::wire::{read_envelope, request, to_json, write_envelope};
use clap::{Subcommand, ValueEnum};
use delego_protocol::{
    ApprovalList, EventsVerify, HealthGet, Message, RunCancel, RunGet, RunWatch, TaskSubmit,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// Windows: all instances of the pipe are busy.
const ERROR_PIPE_BUSY: i32 = 231;

#[derive(Debug, Subcommand)]
pub enum CtlCommand {
    /// Core's health.
    Health,
    #[command(subcommand)]
    Task(TaskCommand),
    #[command(subcommand)]
    Run(RunCommand),
    #[command(subcommand)]
    Approval(ApprovalCommand),
    #[command(subcommand)]
    Events(EventsCommand),
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Submits the task in a JSON file (`goal`, `acceptance`, `config`, `deadline_at_ms`).
    Submit { file: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum RunCommand {
    Show {
        id: String,
    },
    /// Prints the run's events as they are recorded, until it finishes.
    Watch {
        id: String,
    },
    Cancel {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ApprovalCommand {
    /// Approvals waiting for the user, with exactly what each authorises.
    List,
    /// Decides an approval. Development builds only (ADR-012).
    #[cfg(feature = "dev-approvals")]
    Decide { id: String, decision: Answer },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Answer {
    Approve,
    Deny,
}

#[derive(Debug, Subcommand)]
pub enum EventsCommand {
    /// Verifies the hash chain of a stream (a run id).
    Verify { stream: String },
}

/// Opens the pipe and checks the server: the current user first, then this executable.
pub async fn connect(paths: &Paths) -> Result<NamedPipeClient, String> {
    let name = read_pipe_name(paths).map_err(|error| {
        format!(
            "Core is not running here (no pipe name in {}: {error})",
            paths.pipe_name_file().display()
        )
    })?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => return Err(format!("cannot connect to Core: {error}")),
        }
    };
    let pid =
        delego_win::pipe_server_process_id(&client).map_err(|e| format!("server process: {e}"))?;
    let own_sid = delego_win::current_user_sid().map_err(|e| format!("user: {e}"))?;
    let own_exe = std::env::current_exe().map_err(|e| format!("executable: {e}"))?;
    check_server(
        &own_sid,
        &own_exe,
        delego_win::process_user_sid(pid),
        delego_win::process_image_path(pid),
    )
    .map_err(|reason| format!("refusing the server: {reason}"))?;
    Ok(client)
}

/// Runs one command; the exit code is 1 when Core answers with an error.
pub async fn run(paths: Paths, command: CtlCommand) -> Result<u8, String> {
    let message = match &command {
        CtlCommand::Health => Message::HealthGet(HealthGet {}),
        CtlCommand::Task(TaskCommand::Submit { file }) => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let task: TaskSubmit =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            Message::TaskSubmit(task)
        }
        CtlCommand::Run(RunCommand::Show { id }) => Message::RunGet(RunGet { run_id: id.clone() }),
        CtlCommand::Run(RunCommand::Watch { id }) => Message::RunWatch(RunWatch {
            run_id: id.clone(),
            after_gseq: 0,
        }),
        CtlCommand::Run(RunCommand::Cancel { id }) => {
            Message::RunCancel(RunCancel { run_id: id.clone() })
        }
        CtlCommand::Approval(ApprovalCommand::List) => Message::ApprovalList(ApprovalList {}),
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Approval(ApprovalCommand::Decide { id, decision }) => {
            use delego_protocol::{ApprovalAnswer, ApprovalDecide};
            Message::ApprovalDecide(ApprovalDecide {
                approval_id: id.clone(),
                decision: match decision {
                    Answer::Approve => ApprovalAnswer::Approve,
                    Answer::Deny => ApprovalAnswer::Deny,
                },
            })
        }
        CtlCommand::Events(EventsCommand::Verify { stream }) => {
            Message::EventsVerify(EventsVerify {
                stream: stream.clone(),
            })
        }
    };
    let watching = matches!(message, Message::RunWatch(_));
    let mut pipe = connect(&paths).await?;
    write_envelope(&mut pipe, &request(message))
        .await
        .map_err(|e| e.to_string())?;
    loop {
        let answer = read_envelope(&mut pipe)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Core closed the connection")?;
        println!("{}", to_json(&answer).map_err(|e| e.to_string())?);
        match &answer.message {
            Message::Error(_) => return Ok(1),
            Message::RunEvents(events) if watching && !events.finished => continue,
            _ => return Ok(0),
        }
    }
}
