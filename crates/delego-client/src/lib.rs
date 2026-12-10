//! The pipe client of `ctl` and the desktop shell (architecture.md §10.2, security.md §6).
//!
//! Every client of Core connects the same way, through this crate:
//!
//! - [`wire`]: frames on a pipe (Core uses the same functions);
//! - [`check_server`]: who is on the other end, decided before anything is sent;
//! - [`connect`]: opens Core's pipe and checks the server;
//! - [`CoreLink`]: what the shell uses: a checked connection per request, Core started when
//!   none runs, and backoff while Core starts or restarts;
//! - [`shell`]: the shell's command surface, what the WebView may ask and how it is checked;
//! - [`diagnostics`]: the diagnostics file `ctl` and the shell write (M7 T7.11);
//! - [`notices`]: what waits for the person, as the tray icon and Windows notifications say it
//!   (M7 T7.12).

pub mod diagnostics;
mod server;
pub mod wire;

#[cfg(windows)]
mod connect;
#[cfg(windows)]
mod link;
#[cfg(windows)]
pub mod notices;
#[cfg(windows)]
pub mod shell;

pub use server::check_server;

#[cfg(windows)]
pub use connect::{ConnectError, connect, pipe_name_file, read_pipe_name};
#[cfg(windows)]
pub use link::{CoreLink, LinkError, holds_workspace};
