//! Opening Core's pipe (architecture.md §10.2): the name Core keeps in the data directory, then
//! the server check of [`check_server`], before anything is sent.

use crate::check_server;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// Windows: no pipe of that name exists.
const ERROR_FILE_NOT_FOUND: i32 = 2;
/// Windows: all instances of the pipe are busy.
const ERROR_PIPE_BUSY: i32 = 231;
/// How long busy instances are waited for.
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// Where Core keeps its pipe name, under its data directory.
pub fn pipe_name_file(data_dir: &Path) -> PathBuf {
    data_dir.join("run").join("pipe-name")
}

/// The pipe name Core created.
pub fn read_pipe_name(data_dir: &Path) -> io::Result<String> {
    let text = std::fs::read_to_string(pipe_name_file(data_dir))?;
    Ok(text.trim().to_string())
}

/// Why no checked connection was made. In every case nothing was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// No Core holds the pipe: there is no name yet, or nothing serves it.
    NotRunning(String),
    /// Something holds the pipe that is not the expected Core.
    Refused(String),
    /// Anything else, such as every instance busy for five seconds.
    Failed(String),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::NotRunning(reason) | ConnectError::Failed(reason) => {
                write!(f, "{reason}")
            }
            ConnectError::Refused(reason) => write!(f, "refusing the server: {reason}"),
        }
    }
}

/// Opens the pipe of the Core whose data directory is `data_dir` and checks the server: the
/// current user first, then `expected_server`, the executable Core must be.
pub async fn connect(
    data_dir: &Path,
    expected_server: &Path,
) -> Result<NamedPipeClient, ConnectError> {
    let name = read_pipe_name(data_dir).map_err(|error| {
        ConnectError::NotRunning(format!(
            "Core is not running here (no pipe name in {}: {error})",
            pipe_name_file(data_dir).display()
        ))
    })?;
    let deadline = Instant::now() + BUSY_WAIT;
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => {
                return Err(ConnectError::NotRunning(format!(
                    "Core is not running here (nothing serves {name})"
                )));
            }
            Err(error) => {
                return Err(ConnectError::Failed(format!(
                    "cannot connect to Core: {error}"
                )));
            }
        }
    };
    // A server that cannot be identified is refused like a wrong one.
    let pid = delego_win::pipe_server_process_id(&client).map_err(|error| {
        ConnectError::Refused(format!("the server's process id cannot be read ({error})"))
    })?;
    let own_sid = delego_win::current_user_sid()
        .map_err(|error| ConnectError::Failed(format!("the current user: {error}")))?;
    check_server(
        &own_sid,
        expected_server,
        delego_win::process_user_sid(pid),
        delego_win::process_image_path(pid),
    )
    .map_err(ConnectError::Refused)?;
    Ok(client)
}
