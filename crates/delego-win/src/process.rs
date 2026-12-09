//! Waiting for a process to end (M7 T7.8): the shell waits for Core to stop before it starts an
//! update's installer, which replaces Core's executable.
//!
//! The process is opened by its id while it is known to run (the shell is connected to it), so
//! the handle names that process and no other, even if the id is later used again; waiting on
//! the handle ends when the process has ended, its executable no longer in use.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};

/// A handle to one process that can only be waited for and asked for its executable.
pub struct ProcessWaiter(OwnedHandle);

impl ProcessWaiter {
    /// Opens process `pid` with only `SYNCHRONIZE` and `PROCESS_QUERY_LIMITED_INFORMATION`.
    #[allow(unsafe_code)]
    pub fn open(pid: u32) -> io::Result<ProcessWaiter> {
        // SAFETY: OpenProcess takes plain values; it returns null on failure.
        let handle = unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is new and owned by nothing else.
        Ok(ProcessWaiter(unsafe {
            OwnedHandle::from_raw_handle(handle)
        }))
    }

    /// The full path of the process's executable, to check the handle names the process the
    /// caller expects.
    #[allow(unsafe_code)]
    pub fn image_path(&self) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        // SAFETY: the handle is open and owned by `self`; `buffer` has `size` UTF-16 units, and
        // `size` is updated to the length written.
        let ok = unsafe {
            QueryFullProcessImageNameW(
                self.0.as_raw_handle(),
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(PathBuf::from(OsString::from_wide(&buffer[..size as usize])))
    }

    /// Waits at most `within` for the process to end: `true` when it has.
    #[allow(unsafe_code)]
    pub fn wait(&self, within: Duration) -> io::Result<bool> {
        // At most just under INFINITE (u32::MAX), which would wait for ever.
        let milliseconds = u32::try_from(within.as_millis()).unwrap_or(u32::MAX - 1);
        let milliseconds = milliseconds.min(u32::MAX - 1);
        // SAFETY: the handle is open, owned by `self` and has SYNCHRONIZE access.
        let waited = unsafe { WaitForSingleObject(self.0.as_raw_handle(), milliseconds) };
        match waited {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            other => Err(io::Error::other(format!(
                "waiting for the process returned {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// A process that runs until it is killed: `cmd` reading a line nobody writes.
    fn waiting_process() -> std::process::Child {
        Command::new("cmd.exe")
            .args(["/d", "/c", "set /p line="])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("cmd starts")
    }

    #[test]
    fn a_running_process_is_waited_for_until_it_ends() {
        let mut child = waiting_process();
        let waiter = ProcessWaiter::open(child.id()).expect("opened");
        let image = waiter.image_path().expect("image");
        assert!(
            image
                .to_string_lossy()
                .to_lowercase()
                .ends_with("\\cmd.exe"),
            "{}",
            image.display()
        );
        assert!(!waiter.wait(Duration::from_millis(100)).expect("waited"));
        child.kill().expect("killed");
        assert!(waiter.wait(Duration::from_secs(10)).expect("waited"));
        let _ = child.wait();
    }

    #[test]
    fn a_process_that_does_not_exist_cannot_be_opened() {
        // Id 0 names no process that can be opened (`ERROR_INVALID_PARAMETER`). An id that is
        // not a multiple of 4 would not do: Windows ignores an id's two low bits, so 7 names
        // System, which an administrator may open (independent review of T7.8).
        assert!(ProcessWaiter::open(0).is_err());
    }
}
