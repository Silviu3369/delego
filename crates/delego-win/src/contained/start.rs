//! Starting a program closed in (ADR-037, 3): every layer is asked for as the process is made,
//! then looked at from outside while the process has not run an instruction. If one is missing the
//! process is ended there.

use super::container::Container;
use super::{Limits, wide};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    FILETIME, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    AccessCheck, CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateToken,
    EqualSid, GENERIC_MAPPING, GetTokenInformation, PRIVILEGE_SET, PSECURITY_DESCRIPTOR,
    SECURITY_CAPABILITIES, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SecurityIdentification,
    TOKEN_APPCONTAINER_INFORMATION, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenAppContainerSid, TokenCapabilities,
    TokenIsAppContainer, TokenPrivileges, WRITE_RESTRICTED, WinNullSid,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PRIORITY_CLASS,
    JOB_OBJECT_LIMIT_PROCESS_TIME, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemDirectoryW, GetSystemWindowsDirectoryW,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, GetProcessHandleCount, GetProcessMitigationPolicy, GetProcessTimes,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, NORMAL_PRIORITY_CLASS,
    OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_MITIGATION_POLICY,
    ProcessASLRPolicy, ProcessChildProcessPolicy, ProcessDynamicCodePolicy,
    ProcessExtensionPointDisablePolicy, ProcessFontDisablePolicy, ProcessImageLoadPolicy,
    ProcessSignaturePolicy, ProcessStrictHandleCheckPolicy, ProcessSystemCallDisablePolicy,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// `PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT` and
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` of `WinBase.h` (SDK 10.0.26100).
const OPT_OUT: u32 = 1;
const RESTRICTED: u32 = 1;

/// One of Windows' process mitigations: what it is, its bit when the process is made
/// (`PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON`, `WinBase.h`, SDK 10.0.26100), and the
/// flags Windows then reports for it (`PROCESS_MITIGATION_*_POLICY`, `winnt.h`).
pub(super) struct Mitigation {
    pub(super) what: &'static str,
    asked: u64,
    policy: PROCESS_MITIGATION_POLICY,
    reported: u32,
}

const fn mitigation(
    what: &'static str,
    asked: u64,
    policy: PROCESS_MITIGATION_POLICY,
    reported: u32,
) -> Mitigation {
    Mitigation {
        what,
        asked,
        policy,
        reported,
    }
}

pub(super) const MITIGATIONS: [Mitigation; 8] = [
    mitigation(
        "no window system calls (win32k)",
        1 << 28,
        ProcessSystemCallDisablePolicy,
        1,
    ),
    mitigation(
        "no memory both written and run",
        1 << 36,
        ProcessDynamicCodePolicy,
        1,
    ),
    mitigation(
        "only Microsoft's libraries",
        1 << 44,
        ProcessSignaturePolicy,
        1,
    ),
    mitigation(
        // No remote image, none of a low label, Windows' own folder first.
        "no library from another computer",
        1 << 52 | 1 << 56 | 1 << 60,
        ProcessImageLoadPolicy,
        0b111,
    ),
    mitigation(
        "no extension points",
        1 << 32,
        ProcessExtensionPointDisablePolicy,
        1,
    ),
    mitigation(
        "no fonts of the person's",
        1 << 48,
        ProcessFontDisablePolicy,
        1,
    ),
    mitigation(
        "a wrong handle ends it",
        1 << 24,
        ProcessStrictHandleCheckPolicy,
        0b11,
    ),
    mitigation(
        // Images moved, bottom-up and high-entropy addresses.
        "addresses at random",
        1 << 8 | 1 << 16 | 1 << 20,
        ProcessASLRPolicy,
        0b111,
    ),
];

/// `PROCESS_CREATION_MITIGATION_POLICY_HEAP_TERMINATE_ALWAYS_ON`: a damaged heap ends the
/// process. Windows does not report it for another process, so it is asked for and not looked at.
const HEAP_TERMINATE: u64 = 1 << 12;

/// A part of the containment, by which a test leaves one out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layer {
    Container,
    LessPrivileged,
    WritesNothing,
    NoPrivileges,
    NoFolder,
    NoKeys,
    Job,
    JobLimits,
    TwoHandles,
    NoOtherProgram,
    Mitigation(usize),
}

/// Whether a layer is made: always, but in a test of this crate that leaves one out to see that
/// nothing runs without it. No build outside those tests has the choice.
#[cfg(not(test))]
pub(super) const fn makes(_: Layer) -> bool {
    true
}
#[cfg(test)]
pub(super) use super::tests::makes;

fn done(ok: windows_sys::core::BOOL) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `error` with what was being done, in Delego's words.
fn while_doing(what: &str) -> impl FnOnce(io::Error) -> io::Error {
    move |error| io::Error::new(error.kind(), format!("{what}: {error}"))
}

// ------------------------------------------------------------------------- the job

/// The job's limits: one process, its own memory, its processor time and its priority, ended when
/// the job's last handle closes.
///
/// Windows counts here the time the program itself runs, not what Windows spends for it, and the
/// memory that is the program's own, not what it shares or makes Windows keep. `Contained::used`
/// counts all of both.
fn job_limits(limits: &Limits) -> io::Result<JOBOBJECT_EXTENDED_LIMIT_INFORMATION> {
    let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    let basic = &mut information.BasicLimitInformation;
    basic.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_TIME
        | JOB_OBJECT_LIMIT_PRIORITY_CLASS
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        // A crash ends it at once: no error window, no report of what it held.
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    basic.ActiveProcessLimit = 1;
    basic.PriorityClass = NORMAL_PRIORITY_CLASS;
    // In units of 100 ns.
    basic.PerProcessUserTimeLimit = i64::try_from(limits.processor.as_nanos() / 100)
        .map_err(|_| io::Error::other("a processor time too long to count"))?;
    information.JobMemoryLimit = limits.memory;
    Ok(information)
}

/// The job the process is made in.
#[allow(unsafe_code)]
fn job(limits: &Limits) -> io::Result<OwnedHandle> {
    // SAFETY: null attributes and name are allowed: an unnamed job with default security.
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and owned by nothing else.
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    if !makes(Layer::JobLimits) {
        return Ok(job);
    }
    let information = job_limits(limits)?;
    // SAFETY: `information` is a valid structure of the size passed, alive for the call; the job
    // handle is live.
    done(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const information).cast(),
            size_of_val(&information) as u32,
        )
    })?;
    Ok(job)
}

// ------------------------------------------------------------------------- the token

/// The token the process is made with: this one's, which may then write nowhere. Windows grants
/// such a token a right to write only where a second look, at its restricting ids alone, grants it
/// too, and the only one here is the id of nobody. So it does not matter which folders and keys
/// Windows, or another program, leaves open to every container. It has no privilege but the one
/// to pass through folders.
///
/// Deleting is decided by the folder: in one that lets every container delete what is in it, this
/// one may too (measured on 24 Dec 2026). Delego makes no such folder.
#[allow(unsafe_code)]
fn token_that_writes_nothing() -> io::Result<OwnedHandle> {
    let mut own: HANDLE = null_mut();
    let rights = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY;
    // SAFETY: a pseudo-handle of this process; `own` is a valid out pointer.
    done(unsafe { OpenProcessToken(GetCurrentProcess(), rights, &mut own) })?;
    // SAFETY: the call succeeded, so the handle is new and owned by nothing else.
    let own = unsafe { OwnedHandle::from_raw_handle(own) };

    // Aligned to 8 bytes, and as large as any id.
    let mut nobody = [0u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
    let mut size = size_of_val(&nobody) as u32;
    // SAFETY: `nobody` has the size passed and may be written; no domain is needed for this id.
    done(unsafe {
        CreateWellKnownSid(
            WinNullSid,
            null_mut(),
            nobody.as_mut_ptr().cast(),
            &mut size,
        )
    })?;
    let only = [SID_AND_ATTRIBUTES {
        Sid: nobody.as_mut_ptr().cast(),
        Attributes: 0,
    }];
    let mut kind = 0;
    let mut ids = 0;
    if makes(Layer::NoPrivileges) {
        kind |= DISABLE_MAX_PRIVILEGE;
    }
    if makes(Layer::WritesNothing) {
        kind |= WRITE_RESTRICTED;
        ids = only.len() as u32;
    }
    let mut less: HANDLE = null_mut();
    // SAFETY: `own` is live, with the rights the call needs; nothing is disabled or deleted by
    // name (0, null); `only` has at least `ids` entries, whose id is alive; `less` is a valid out
    // pointer.
    done(unsafe {
        CreateRestrictedToken(
            own.as_raw_handle(),
            kind,
            0,
            null(),
            0,
            null(),
            ids,
            only.as_ptr(),
            &mut less,
        )
    })?;
    // SAFETY: the call succeeded, so the handle is new and owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(less) })
}

// ------------------------------------------------------------------------- the attributes

/// What a process is made with beyond its program: a list Windows keeps in memory we own. It
/// holds the addresses of its values, so those must outlive it: `'a`.
struct Attributes<'a> {
    list: Vec<u64>,
    values: std::marker::PhantomData<&'a ()>,
}

impl<'a> Attributes<'a> {
    #[allow(unsafe_code)]
    fn new(most: u32) -> io::Result<Attributes<'a>> {
        let mut size = 0usize;
        // SAFETY: a null list only asks for the size, which is written to `size`.
        unsafe { InitializeProcThreadAttributeList(null_mut(), most, 0, &mut size) };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut list = vec![0u64; size.div_ceil(8)];
        // SAFETY: `list` has at least `size` bytes, aligned to 8, and is not moved while in use:
        // the Vec's heap buffer stays where it is when `Attributes` moves.
        done(unsafe {
            InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), most, 0, &mut size)
        })?;
        Ok(Attributes {
            list,
            values: std::marker::PhantomData,
        })
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.list.as_mut_ptr().cast()
    }

    /// Adds one attribute with the bytes of `value`.
    #[allow(unsafe_code)]
    fn set<T: ?Sized>(&mut self, attribute: u32, value: &'a T) -> io::Result<()> {
        let list = self.as_ptr();
        // SAFETY: the list was initialised; `value` is alive for `'a`, longer than the list, and
        // its size is its own.
        done(unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                attribute as usize,
                std::ptr::from_ref(value).cast(),
                size_of_val(value),
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes<'_> {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the list was initialised, and is deleted exactly once.
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
    }
}

// ------------------------------------------------------------------------- the process

/// A process that was made and is ended with this value, whatever it is doing.
#[derive(Debug)]
pub(super) struct Contained {
    process: OwnedHandle,
    thread: OwnedHandle,
    // Closed after the process has been ended.
    job: OwnedHandle,
    /// What Windows itself held of the computer's memory before the process was made.
    windows_held: u64,
}

#[allow(unsafe_code)]
fn windows_folder(
    ask: unsafe extern "system" fn(windows_sys::core::PWSTR, u32) -> u32,
) -> io::Result<String> {
    let mut buffer = [0u16; 512];
    // SAFETY: `buffer` has the length passed.
    let length = unsafe { ask(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::other("Windows did not name its own folder"));
    }
    Ok(String::from_utf16_lossy(&buffer[..length]))
}

/// The whole environment the process is given. Windows does not start a program in a container
/// without a `LOCALAPPDATA`, and puts the container's own folder in its place.
fn environment(windows: &str) -> Vec<u16> {
    [
        format!("LOCALAPPDATA={windows}"),
        format!("SystemRoot={windows}"),
    ]
    .iter()
    .flat_map(|value| wide(value))
    .chain([0])
    .collect()
}

/// Lets the process that is made next inherit `handle`, when its list names it.
///
/// Until `start` closes it, a process another thread makes meanwhile without such a list (Core
/// starting its worker) may inherit it too, and hold the pipe open after the program is gone. That
/// process is Delego's own, and neither `take` nor `Giving` waits for the pipe alone.
#[allow(unsafe_code)]
pub(super) fn inheritable(handle: &OwnedHandle) -> io::Result<()> {
    // SAFETY: the handle is open and borrowed for the call.
    done(unsafe {
        SetHandleInformation(
            handle.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    })
}

/// Makes `program`'s process in `container`, with `input` and `output` and nothing else of this
/// one, and answers with it before its first instruction. An error means that nothing ran.
pub(super) fn start(
    program: &Path,
    container: &Container,
    input: OwnedHandle,
    output: OwnedHandle,
    limits: &Limits,
) -> io::Result<Contained> {
    if !program.is_absolute() {
        return Err(io::Error::other("the reader's program has no whole path"));
    }
    if makes(Layer::NoFolder) {
        container
            .remove_folder()
            .map_err(while_doing("removing the container's folder"))?;
    }
    if makes(Layer::NoKeys) {
        container
            .remove_keys()
            .map_err(while_doing("removing the container's keys"))?;
    }
    let job = job(limits).map_err(while_doing("making the job"))?;
    inheritable(&input)?;
    inheritable(&output)?;
    let contained = suspended(program, container, &input, &output, job)
        .map_err(while_doing("making the process"))?;
    look(&contained, container, limits)?;
    Ok(contained)
}

#[allow(unsafe_code)]
fn suspended(
    program: &Path,
    container: &Container,
    input: &OwnedHandle,
    output: &OwnedHandle,
    job: OwnedHandle,
) -> io::Result<Contained> {
    use std::os::windows::ffi::OsStrExt;
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.sid(),
        Capabilities: null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let handles: [HANDLE; 2] = [input.as_raw_handle(), output.as_raw_handle()];
    let jobs: [HANDLE; 1] = [job.as_raw_handle()];
    let policy = MITIGATIONS
        .iter()
        .enumerate()
        .filter(|(index, _)| makes(Layer::Mitigation(*index)))
        .fold(HEAP_TERMINATE, |policy, (_, one)| policy | one.asked);

    let mut attributes = Attributes::new(6)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &policy)?;
    if makes(Layer::TwoHandles) {
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    }
    if makes(Layer::Container) {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
    }
    if makes(Layer::LessPrivileged) {
        attributes.set(
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            &OPT_OUT,
        )?;
    }
    if makes(Layer::Job) {
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    }
    if makes(Layer::NoOtherProgram) {
        attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &RESTRICTED)?;
    }

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = input.as_raw_handle();
    startup.StartupInfo.hStdOutput = output.as_raw_handle();
    // No standard error: what a parser says there would go nowhere it is checked.
    startup.StartupInfo.hStdError = null_mut();
    startup.lpAttributeList = attributes.as_ptr();

    let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // Its own name only: no argument, no path.
    let mut command: Vec<u16> = program
        .file_name()
        .unwrap_or_default()
        .encode_wide()
        .chain([0])
        .collect();
    let token = token_that_writes_nothing()?;
    let windows_held = windows_holds()?;
    let environment = environment(&windows_folder(GetSystemWindowsDirectoryW)?);
    let folder = wide(&windows_folder(GetSystemDirectoryW)?);
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every text is NUL-terminated, the environment ends with an empty one, and the
    // command line may be written; `startup` is a STARTUPINFOEXW of the size it says, whose list
    // and the values it points to live until after the call; `made` is a valid out pointer; the
    // token is live, and a restricted one of this process's own, which needs no privilege.
    done(unsafe {
        CreateProcessAsUserW(
            token.as_raw_handle(),
            path.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_SUSPENDED
                // No console: a hidden one is a second process, and the job allows one.
                | DETACHED_PROCESS
                | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            (&raw const startup).cast(),
            &mut made,
        )
    })?;
    // SAFETY: the call succeeded, so both handles are new and owned by nothing else.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(made.hProcess),
            OwnedHandle::from_raw_handle(made.hThread),
        )
    };
    Ok(Contained {
        process,
        thread,
        job,
        windows_held,
    })
}

/// What a process has taken so far.
#[derive(Clone, Copy, Debug)]
pub(super) struct Used {
    /// Bytes of memory: its own, what it shares, and what Windows keeps for its objects.
    pub(super) memory: u64,
    /// The processor's time, its own and what Windows spent for it.
    pub(super) processor: Duration,
    /// What it holds open. Windows keeps memory for each such thing and counts it as nobody's:
    /// four million events added nothing to what `memory` sums (measured on 23 Dec 2026).
    pub(super) handles: u32,
    /// Bytes Windows keeps to describe it, a part of `memory`. Regions of addresses it only
    /// reserved are all here, and Windows needs minutes to give a million of them back, during
    /// which nothing can end the process.
    pub(super) described: u64,
    /// How many more bytes Windows holds for the whole computer than before the process was made.
    /// It is the only place where a section of 1 TiB with nothing in it shows: 2 GiB, counted as
    /// no process's (measured on 24 Dec 2026). Another program can move it too.
    pub(super) windows_holds_more: u64,
}

/// What Windows itself holds of the computer's memory that it may also put on the disk.
#[allow(unsafe_code)]
fn windows_holds() -> io::Result<u64> {
    let mut all = PERFORMANCE_INFORMATION::default();
    let size = size_of_val(&all) as u32;
    // SAFETY: `all` is a structure of the size passed, valid for writes.
    done(unsafe { K32GetPerformanceInfo(&mut all, size) })?;
    Ok(all.KernelPaged as u64 * all.PageSize as u64)
}

impl Contained {
    /// What it has taken so far, also of what its job does not count.
    #[allow(unsafe_code)]
    pub(super) fn used(&self) -> io::Result<Used> {
        let mut memory = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of_val(&memory) as u32;
        // SAFETY: the handle is live; `memory` is a structure of the size passed, whose first
        // fields are those of the type the call names.
        done(unsafe {
            K32GetProcessMemoryInfo(self.process.as_raw_handle(), (&raw mut memory).cast(), size)
        })?;
        let mut times = [FILETIME::default(); 4];
        let [made, ended, windows, own] = &mut times;
        // SAFETY: the handle is live; the four out pointers are valid.
        done(unsafe { GetProcessTimes(self.process.as_raw_handle(), made, ended, windows, own) })?;
        // In units of 100 ns.
        let time =
            |of: &FILETIME| (u64::from(of.dwHighDateTime) << 32) | u64::from(of.dwLowDateTime);
        let own_memory =
            memory.PrivateUsage + memory.QuotaPagedPoolUsage + memory.QuotaNonPagedPoolUsage;
        Ok(Used {
            memory: own_memory as u64 + memory.SharedCommitUsage,
            processor: Duration::from_nanos((time(windows) + time(own)) * 100),
            handles: handles(self.process.as_raw_handle())?,
            described: memory.QuotaNonPagedPoolUsage as u64,
            windows_holds_more: windows_holds()?.saturating_sub(self.windows_held),
        })
    }

    /// Lets it run.
    #[allow(unsafe_code)]
    pub(super) fn resume(&self) -> io::Result<()> {
        // SAFETY: the thread handle is live and owned by `self`.
        if unsafe { ResumeThread(self.thread.as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Waits at most `within` for it to end: how it ended, or `None` when it still runs.
    #[allow(unsafe_code)]
    pub(super) fn ended(&self, within: Duration) -> io::Result<Option<u32>> {
        let within = u32::try_from(within.as_millis())
            .unwrap_or(1_000)
            .min(1_000);
        // SAFETY: the handle is live and owned by `self`.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), within) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                // SAFETY: as above; `code` is a valid out pointer.
                done(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) })?;
                Ok(Some(code))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl Contained {
    /// Ends it, whatever it is doing, and answers whether it is gone. Windows may need a while to
    /// give back what it held; after 5 s this no longer waits.
    #[allow(unsafe_code)]
    pub(super) fn end(&self) -> bool {
        // SAFETY: the handle is live and owned by `self`. It fails only when the process has
        // already ended; closing the job ends it as well.
        unsafe { TerminateProcess(self.process.as_raw_handle(), 1) };
        (0..5).any(|_| matches!(self.ended(Duration::from_secs(1)), Ok(Some(_))))
    }
}

impl Drop for Contained {
    fn drop(&mut self) {
        // Before its container is deleted.
        self.end();
    }
}

// ------------------------------------------------------------------------- the look from outside

/// Looks at each layer of a process that has not run yet. Asking for a layer is not having it: a
/// Windows that ignored one, or a later change here that forgot one, is found before the reader
/// has seen a byte.
fn look(contained: &Contained, container: &Container, limits: &Limits) -> io::Result<()> {
    let process = contained.process.as_raw_handle();
    let token = token(process).map_err(while_doing("looking at the process"))?;
    let checks: [(&str, io::Result<bool>); 12] = [
        ("its container", is_in(&token, container)),
        ("no capability", has_no_capability(&token)),
        (
            "what every packaged program may reach is closed",
            reaches_packages(&token).map(|reaches| !reaches),
        ),
        ("a token that writes nowhere", writes_nothing(&token)),
        ("no privilege", has_no_privilege(&token)),
        (
            "no folder of its own",
            container.has_folder().map(|there| !there),
        ),
        (
            "no key of its own",
            container.has_keys().map(|there| !there),
        ),
        ("its job", in_job(process, &contained.job)),
        ("its job's limits", has_limits(&contained.job, limits)),
        ("only its input and its output", has_two_handles(process)),
        // Asked once here, since `used` bounds what the job does not count.
        (
            "what it takes can be counted",
            contained.used().map(|_| true),
        ),
        (
            "no other program",
            reports(process, ProcessChildProcessPolicy, RESTRICTED),
        ),
    ];
    let mitigations = MITIGATIONS
        .iter()
        .map(|one| (one.what, reports(process, one.policy, one.reported)));
    for (what, holds) in checks.into_iter().chain(mitigations) {
        if !holds.map_err(while_doing(what))? {
            return Err(io::Error::other(format!("missing: {what}")));
        }
    }
    Ok(())
}

#[allow(unsafe_code)]
fn token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is live for the call; `token` is a valid out pointer.
    done(unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) })?;
    // SAFETY: the call succeeded, so the handle is new and owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

/// One class of information about `token`, in a buffer aligned to 8 bytes that is never smaller
/// than the largest structure read from it.
#[allow(unsafe_code)]
fn ask(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the size, which is written to `needed`.
    unsafe { GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    let least = size_of::<TOKEN_GROUPS>().max(size_of::<TOKEN_APPCONTAINER_INFORMATION>());
    let mut buffer = vec![0u64; (needed as usize).max(least).div_ceil(8)];
    // SAFETY: `buffer` holds at least `needed` bytes and stays alive while it is written.
    done(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            class,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    })?;
    Ok(buffer)
}

/// Whether the token is one of an AppContainer, and of this one.
#[allow(unsafe_code)]
fn is_in(token: &OwnedHandle, container: &Container) -> io::Result<bool> {
    if ask(token, TokenIsAppContainer)?[0] as u32 == 0 {
        return Ok(false);
    }
    let buffer = ask(token, TokenAppContainerSid)?;
    // SAFETY: the buffer starts with a TOKEN_APPCONTAINER_INFORMATION, aligned and large enough
    // (see `ask`), whose SID lies inside the same buffer or is null.
    let own = unsafe { *buffer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>() };
    // SAFETY: both SIDs are valid for the call: one in `buffer`, one owned by `container`.
    Ok(!own.TokenAppContainer.is_null()
        && unsafe { EqualSid(own.TokenAppContainer, container.sid()) } != 0)
}

#[allow(unsafe_code)]
fn has_no_capability(token: &OwnedHandle) -> io::Result<bool> {
    let buffer = ask(token, TokenCapabilities)?;
    // SAFETY: the buffer starts with a TOKEN_GROUPS, aligned and large enough (see `ask`).
    let groups = unsafe { *buffer.as_ptr().cast::<TOKEN_GROUPS>() };
    Ok(groups.GroupCount == 0)
}

/// Whether the token has at most one privilege: the one to pass through folders, which
/// `token_that_writes_nothing` leaves.
fn has_no_privilege(token: &OwnedHandle) -> io::Result<bool> {
    // A TOKEN_PRIVILEGES starts with how many there are, in 32 bits.
    Ok(ask(token, TokenPrivileges)?[0] as u32 <= 1)
}

/// Whether the token reaches a thing open to everyone and to all application packages. A plain
/// AppContainer does; the less privileged kind does not, and Windows has no plainer way to say
/// which one a token is.
fn reaches_packages(token: &OwnedHandle) -> io::Result<bool> {
    granted(token, "O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;AC)", READ)
}

/// Whether the token may read, and not write, a thing open to both for everyone, for every
/// container of the less privileged kind too, and with the low label containers have.
fn writes_nothing(token: &OwnedHandle) -> io::Result<bool> {
    let open = "O:SYG:SYD:(A;;0x3;;;WD)(A;;0x3;;;S-1-15-2-2)S:(ML;;NW;;;LW)";
    Ok(granted(token, open, READ)? && !granted(token, open, WRITE)?)
}

/// The two rights of the things made up to ask about a token.
const READ: u32 = 0x1;
const WRITE: u32 = 0x2;

/// Whether Windows would give the token `right` to a thing with the permissions `open` says, in
/// the words Windows has for them (SDDL).
#[allow(unsafe_code)]
fn granted(token: &OwnedHandle, open: &str, right: u32) -> io::Result<bool> {
    let open = wide(open);
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `open` is NUL-terminated and outlives the call; `descriptor` receives a descriptor
    // that LocalFree frees.
    done(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            open.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    })?;
    let granted = granted_by(token, descriptor, right);
    // SAFETY: allocated by the call above, freed exactly once.
    unsafe { LocalFree(descriptor) };
    granted
}

#[allow(unsafe_code)]
fn granted_by(
    token: &OwnedHandle,
    descriptor: PSECURITY_DESCRIPTOR,
    right: u32,
) -> io::Result<bool> {
    let mut copy: HANDLE = null_mut();
    // SAFETY: the token is live and was opened with TOKEN_DUPLICATE; `copy` is a valid out
    // pointer.
    done(unsafe { DuplicateToken(token.as_raw_handle(), SecurityIdentification, &mut copy) })?;
    // SAFETY: the call succeeded, so the handle is new and owned by nothing else.
    let copy = unsafe { OwnedHandle::from_raw_handle(copy) };
    let mapping = GENERIC_MAPPING {
        GenericRead: READ,
        GenericWrite: WRITE,
        GenericExecute: READ,
        GenericAll: READ | WRITE,
    };
    let mut privileges = [0u64; 32];
    let mut length = size_of_val(&privileges) as u32;
    let (mut rights, mut access) = (0u32, 0);
    // SAFETY: the descriptor is valid until the caller frees it, `copy` is an impersonation token,
    // and every out pointer is valid for the size it is given.
    done(unsafe {
        AccessCheck(
            descriptor,
            copy.as_raw_handle(),
            right,
            &mapping,
            privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(),
            &mut length,
            &mut rights,
            &mut access,
        )
    })?;
    Ok(access != 0)
}

#[allow(unsafe_code)]
fn in_job(process: HANDLE, job: &OwnedHandle) -> io::Result<bool> {
    let mut inside = 0;
    // SAFETY: both handles are live for the call; `inside` is a valid out pointer.
    done(unsafe { IsProcessInJob(process, job.as_raw_handle(), &mut inside) })?;
    Ok(inside != 0)
}

/// Whether the job has the limits it was given.
#[allow(unsafe_code)]
fn has_limits(job: &OwnedHandle, limits: &Limits) -> io::Result<bool> {
    let mut found = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // SAFETY: the job handle is live; `found` is a structure of the size passed, valid for writes.
    done(unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw mut found).cast(),
            size_of_val(&found) as u32,
            null_mut(),
        )
    })?;
    let given = job_limits(limits)?;
    let (found_basic, given_basic) = (found.BasicLimitInformation, given.BasicLimitInformation);
    Ok(found_basic.LimitFlags == given_basic.LimitFlags
        && found_basic.ActiveProcessLimit == given_basic.ActiveProcessLimit
        && found_basic.PerProcessUserTimeLimit == given_basic.PerProcessUserTimeLimit
        && found_basic.PriorityClass == given_basic.PriorityClass
        && found.JobMemoryLimit == given.JobMemoryLimit)
}

/// Whether the process has two handles. One that has not run yet has opened nothing itself, so
/// these are all it was given.
fn has_two_handles(process: HANDLE) -> io::Result<bool> {
    Ok(handles(process)? == 2)
}

#[allow(unsafe_code)]
fn handles(process: HANDLE) -> io::Result<u32> {
    let mut count = 0u32;
    // SAFETY: the process handle is live for the call; `count` is a valid out pointer.
    done(unsafe { GetProcessHandleCount(process, &mut count) })?;
    Ok(count)
}

/// Whether Windows reports all of `flags` for one mitigation of `process`.
#[allow(unsafe_code)]
fn reports(process: HANDLE, policy: PROCESS_MITIGATION_POLICY, flags: u32) -> io::Result<bool> {
    let mut reported = 0u32;
    // SAFETY: `process` is live for the call; every policy asked for here is a structure of one
    // 32-bit field of flags.
    done(unsafe {
        GetProcessMitigationPolicy(
            process,
            policy,
            (&raw mut reported).cast(),
            size_of_val(&reported),
        )
    })?;
    Ok(reported & flags == flags)
}
