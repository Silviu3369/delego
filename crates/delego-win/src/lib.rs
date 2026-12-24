//! Windows APIs: named-pipe security, process identity, job objects, waiting for a process, the
//! containment of the reader of PDF, Word and Excel files. The only crate allowed
//! `unsafe` (architecture.md §6).
//!
//! Every `unsafe` block is as small as the call it wraps and says, in a `// SAFETY:` comment,
//! why the pointers and handles it passes are valid. Handles are owned by `OwnedHandle` as soon
//! as they exist, so every path closes them.

#[cfg(windows)]
mod contained;
#[cfg(windows)]
pub mod credentials;
#[cfg(all(windows, feature = "dialogs"))]
pub mod dialog;
#[cfg(windows)]
pub mod dpapi;
#[cfg(all(windows, feature = "dialogs"))]
pub mod files;
#[cfg(windows)]
mod identity;
#[cfg(all(windows, feature = "tray"))]
pub mod instance;
#[cfg(windows)]
mod job;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod process;
#[cfg(all(windows, feature = "dialogs"))]
pub mod prompt;
#[cfg(windows)]
pub mod reader;
#[cfg(all(windows, feature = "tray"))]
pub mod startup;
#[cfg(all(windows, feature = "tray"))]
pub mod toast;

#[cfg(windows)]
pub use identity::{canonical_sid, current_user_sid, process_image_path, process_user_sid};
#[cfg(windows)]
pub use job::{Detachment, KillOnCloseJob, spawn_detached, spawn_outside_job};
#[cfg(windows)]
pub use pipe::{
    create_pipe_server, pipe_client_process_id, pipe_dacl_sddl, pipe_server_process_id,
};
#[cfg(windows)]
pub use process::ProcessWaiter;
