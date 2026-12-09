//! Job objects: the worker never outlives Core, and Core outlives its launcher when it can
//! (architecture.md §5.1, §5.2).

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

/// A job that kills every process in it when its last handle closes, so when Core exits, by
/// any means, its worker goes with it.
#[derive(Debug)]
pub struct KillOnCloseJob(OwnedHandle);

impl KillOnCloseJob {
    /// Core's job for its worker uses `allow_breakaway: false`. `true` makes a job like the
    /// launchers that let children leave, for the lifetime tests.
    #[allow(unsafe_code)]
    pub fn new(allow_breakaway: bool) -> io::Result<Self> {
        // SAFETY: null attributes and name are allowed: an unnamed job with default security.
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is new and owned by nothing else.
        let job = KillOnCloseJob(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | if allow_breakaway {
                JOB_OBJECT_LIMIT_BREAKAWAY_OK
            } else {
                0
            };
        // SAFETY: `limits` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION of the size passed,
        // alive for the call; the job handle is live.
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Puts `child` in the job. Call it right after spawning.
    #[allow(unsafe_code)]
    pub fn assign(&self, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are live: the job is owned by `self`, the process by `child`.
        let ok = unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Whether a process started by [`spawn_detached`] left its launcher's job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detachment {
    /// Outside the launcher's job (or there was none): it survives the launcher closing it.
    Detached,
    /// The launcher's job forbids leaving it; the process stops when that job closes, and the
    /// window says so (decided by Silviu on 1 Nov 2026).
    InsideLauncherJob,
}

/// Starts `command` so that it leaves the launcher's job if the job allows it
/// (`CREATE_BREAKAWAY_FROM_JOB`); otherwise starts it inside the job and says so.
///
/// The process gets no console window (`CREATE_NO_WINDOW`): Core is a console program started
/// by the desktop shell, which has no console of its own, so Windows would otherwise open one.
pub fn spawn_detached(command: &mut Command) -> io::Result<(Child, Detachment)> {
    match command
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => Ok((child, Detachment::Detached)),
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            let child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
            Ok((child, Detachment::InsideLauncherJob))
        }
        Err(error) => Err(error),
    }
}

/// Starts `command` outside the launcher's job (`CREATE_BREAKAWAY_FROM_JOB`), or not at all: an
/// update's installer (M7 T7.8). Inside a job the shell cannot leave, closing that job would stop
/// the installer half way through the install, so a job that forbids leaving it refuses the
/// start (independent review of T7.8). Like [`spawn_detached`], with no console window.
pub fn spawn_outside_job(command: &mut Command) -> io::Result<Child> {
    match command
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => Ok(child),
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Windows refused to start it outside the job Delego runs in (access denied)",
            ))
        }
        Err(error) => Err(error),
    }
}
