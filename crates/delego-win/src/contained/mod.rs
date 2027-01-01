//! Running a program that is not trusted with what it is given (ADR-037, 3 and 5): closed in by
//! every layer or not started, given its bytes, asked for one answer within its limits, and ended.
//!
//! `container` is the AppContainer, `start` the process and the look at its layers. What comes
//! back from [`run`] is the program's word: `crate::reader` checks it.

mod container;
mod start;
#[cfg(test)]
mod tests;

use container::Container;
use delego_domain::reading::{Format, answer_length, request_head};
use start::{Contained, Used};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, HANDLE};
use windows_sys::Win32::System::IO::CancelSynchronousIo;
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};

/// What one run may use.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Bytes of memory.
    pub(crate) memory: usize,
    /// The processor's time, the program's own and what Windows spends for it.
    pub(crate) processor: Duration,
    /// The clock's, from the start to the whole answer.
    pub(crate) clock: Duration,
}

/// Why there is no answer, with what happened in Delego's own words.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// A layer could not be made or was not there: the program never ran.
    NotContained(String),
    /// It ran, and was stopped by a limit, ended, or did not answer as agreed.
    Failed(String),
    /// It was stopped because Windows held much more of the whole computer's memory while it ran,
    /// which another program may have brought about.
    Crowded(String),
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Gives `file` to `program`, closed in, and answers with what it says.
pub(crate) fn run(
    program: &Path,
    format: Format,
    file: &[u8],
    limits: &Limits,
) -> Result<Vec<u8>, NoAnswer> {
    let not_contained = |error: io::Error| NoAnswer::NotContained(error.to_string());
    let head = request_head(format, file.len())
        .ok_or_else(|| NoAnswer::Failed("the file is above the limit".to_string()))?;
    // Dropped in the other order: the process is ended, then the thread that gives it the file,
    // then its container is deleted.
    let container = Container::new().map_err(not_contained)?;
    let (theirs, input) = pipe().map_err(not_contained)?;
    let (output, theirs_out) = pipe().map_err(not_contained)?;
    // Waits until the program is let run and reads.
    let _giving = Giving::start(input, [head.as_slice(), file].concat()).map_err(not_contained)?;
    let contained =
        start::start(program, &container, theirs, theirs_out, limits).map_err(not_contained)?;

    let started = Instant::now();
    contained.resume().map_err(not_contained)?;
    let answer = take(&contained, File::from(output), started, limits);
    if !contained.end() {
        // Nothing of a program that would not go is taken.
        return Err(NoAnswer::Failed("it could not be ended".to_string()));
    }
    answer
}

/// The most a pipe holds before a writer waits for the reader. Windows takes one write whole, so
/// it may hold as much more as the writer's last one.
const PIPE: u32 = 1 << 20;

/// A pipe's reading end and writing end. Neither is inherited by any process until `start` says so
/// for the program's own end.
#[allow(unsafe_code)]
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: both out pointers are valid; null attributes make handles that are not inherited.
    if unsafe { CreatePipe(&mut read, &mut write, null(), PIPE) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so both handles are new and owned by nothing else.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

/// The thread that writes the request, since a program that does not read makes a writer wait. It
/// ends with this value, also when it waits for a pipe that somebody else still holds open.
struct Giving(Option<JoinHandle<()>>);

impl Giving {
    fn start(input: OwnedHandle, request: Vec<u8>) -> io::Result<Giving> {
        let thread = std::thread::Builder::new().spawn(move || {
            // A program that ended early leaves a broken pipe; `take` says how it ended.
            let _ = File::from(input).write_all(&request);
        })?;
        Ok(Giving(Some(thread)))
    }
}

impl Drop for Giving {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        let Some(thread) = self.0.take() else {
            return;
        };
        while !thread.is_finished() {
            // SAFETY: the thread's handle is live until `thread` is joined. The call only makes a
            // write that waits return with an error, which ends the thread; it finds none when the
            // thread is not inside its write yet, so it is asked again.
            unsafe { CancelSynchronousIo(thread.as_raw_handle()) };
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = thread.join();
    }
}

/// How many bytes the pipe holds now, or `None` when its other end is closed and it is empty.
#[allow(unsafe_code)]
fn waiting(output: &File) -> io::Result<Option<usize>> {
    let mut bytes = 0u32;
    // SAFETY: the handle is live and borrowed; nothing is copied out (null, 0), and `bytes` is a
    // valid out pointer.
    let ok = unsafe {
        PeekNamedPipe(
            output.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut bytes,
            null_mut(),
        )
    };
    if ok != 0 {
        return Ok(Some(bytes as usize));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
        Ok(None)
    } else {
        Err(error)
    }
}

/// Reads one answer: its length, then as many bytes, and nothing after them. It never waits for
/// more than the pipe holds, so neither silence nor a letter at a time outlasts the clock, and it
/// looks at what the program has taken each time around.
fn take(
    contained: &Contained,
    mut output: File,
    started: Instant,
    limits: &Limits,
) -> Result<Vec<u8>, NoAnswer> {
    const HEAD: usize = 4;
    /// Between two looks, each of which takes about 40 µs: they are 1.6 ms apart (measured on
    /// 24 Dec 2026). Waiting for the process instead of sleeping makes that 15 ms.
    const PAUSE: Duration = Duration::from_millis(1);
    let failed = |how: &str| NoAnswer::Failed(how.to_string());
    let broken = |error: io::Error| failed(&format!("its output could not be read: {error}"));
    let mut answer: Vec<u8> = Vec::new();
    let mut head: Option<[u8; HEAD]> = None;
    let mut wanted = HEAD;
    loop {
        if started.elapsed() >= limits.clock {
            return Err(failed("it did not answer in time"));
        }
        within(contained.used().map_err(broken)?, limits)?;
        // Asked before the pipe: what it wrote before it ended is still there to be read.
        let ended = contained.ended(Duration::ZERO).map_err(broken)?;
        let there = waiting(&output).map_err(broken)?;
        match there {
            Some(bytes) if bytes > 0 => {
                let from = answer.len();
                answer.resize(from + bytes.min(wanted - from), 0);
                output.read_exact(&mut answer[from..]).map_err(broken)?;
            }
            _ => {
                if let Some(code) = ended {
                    let how = format!("it ended before it answered, with code 0x{code:X}");
                    return Err(failed(&how));
                }
                std::thread::sleep(PAUSE);
                continue;
            }
        }
        if answer.len() < wanted {
            continue;
        }
        if head.is_some() {
            return Ok(answer);
        }
        let mut said = [0u8; HEAD];
        said.copy_from_slice(&answer);
        head = Some(said);
        wanted = answer_length(said)
            .ok_or_else(|| failed("it said its answer has a length no answer has"))?;
        answer.clear();
    }
}

/// The most a reader may hold open at once. It opens nothing after Windows has loaded it, which
/// takes a few tens.
const MAX_HANDLES: u32 = 1_000;

/// The most Windows may keep to describe a reader: its answer while it waits in the pipe, which
/// Windows counts as the writer's, and 1 MiB. An honest one gives its answer in small writes
/// (`give_answer`), so little more than `PIPE` waits. One that uses all its memory as an honest program
/// does stays below 100 KiB. 15,000 regions of addresses take 2 MiB, and Windows 1.1 s to clear
/// away (measured on 24 Dec 2026).
const MAX_DESCRIBED: u64 = PIPE as u64 + (1 << 20);

/// How much more Windows may hold for the whole computer while a reader runs. No other program
/// makes it hold this much more in a minute; if one does, a document is refused and may be tried
/// again.
const MAX_WINDOWS_HOLDS_MORE: u64 = 1 << 30;

/// The limits a job holds only in part, or not at all. A program can go past them for the moment
/// between two looks, no longer.
fn within(used: Used, limits: &Limits) -> Result<(), NoAnswer> {
    let over = |how: &str| Err(NoAnswer::Failed(how.to_string()));
    if used.processor >= limits.processor {
        return over("it used up its processor time");
    }
    if used.memory > limits.memory as u64 {
        return over("it took more memory than it may");
    }
    if used.described > MAX_DESCRIBED {
        return over("it took more of Windows' memory than it may");
    }
    if used.windows_holds_more > MAX_WINDOWS_HOLDS_MORE {
        return Err(NoAnswer::Crowded(
            "Windows held much more of the computer's memory while it ran".to_string(),
        ));
    }
    if used.handles > MAX_HANDLES {
        return over("it held more open than it may");
    }
    Ok(())
}

/// See `container::remove_left_behind`.
pub(crate) fn remove_left_behind() -> io::Result<usize> {
    container::remove_left_behind()
}
