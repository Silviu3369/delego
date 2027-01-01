//! Gate Q30 for the reader's process: `examples/reader_tries.rs`, a reader that means harm, runs
//! here in the reader's own containment. `cargo test -p delego-win` builds it with the tests; with
//! a test's name after it, it does not, so an old program is refused.

use super::start::{Layer, MITIGATIONS};
use super::*;
use crate::credentials::{CONFIRMATION, WindowsVault, delete_confirmed, write_confirmed};
use delego_domain::reading::{Answer, MAX_ANSWER, MAX_FILE, answer_frame, check};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{PoisonError, RwLock};

thread_local! {
    static LEFT_OUT: Cell<Option<Layer>> = const { Cell::new(None) };
}

/// See `start::makes`. The process is made on the thread that asks, so a test leaves a layer out
/// for itself alone.
pub(in crate::contained) fn makes(layer: Layer) -> bool {
    LEFT_OUT.get() != Some(layer)
}

const USUAL: Limits = Limits {
    memory: 512 << 20,
    processor: Duration::from_secs(30),
    clock: Duration::from_secs(60),
};

/// Small enough to reach in a test, and far above what an honest answer here takes.
const SMALL: Limits = Limits {
    memory: 64 << 20,
    processor: Duration::from_secs(30),
    clock: Duration::from_secs(4),
};

/// What a slow computer may add to a limit before a test says it did not hold.
const SLACK: Duration = Duration::from_secs(10);

fn hostile() -> PathBuf {
    let tests = std::env::current_exe().expect("the tests' program");
    let program = tests
        .parent()
        .and_then(Path::parent)
        .expect("the build's folder")
        .join("examples")
        .join("reader_tries.exe");
    let made = |path: &Path| path.metadata().and_then(|file| file.modified()).ok();
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    for source in [
        "examples/reader_tries.rs",
        "../delego-domain/src/reading.rs",
    ] {
        assert!(
            made(&program).is_some_and(|program| Some(program) >= made(&package.join(source))),
            "{} is missing or older than {source}: cargo build -p delego-win --examples",
            program.display()
        );
    }
    program
}

fn asked(role: &str, arguments: &[&str]) -> Vec<u8> {
    [&[role], arguments].concat().join("\n").into_bytes()
}

/// Held by every reading here, and alone by the one that makes Windows hold much more memory: the
/// others beside it would be ended for that.
static COMPUTER: RwLock<()> = RwLock::new(());

fn given(format: Format, file: &[u8], limits: &Limits) -> Result<Vec<u8>, NoAnswer> {
    let _shared = COMPUTER.read().unwrap_or_else(PoisonError::into_inner);
    run(&hostile(), format, file, limits)
}

fn contained(role: &str, arguments: &[&str], limits: &Limits) -> Result<String, NoAnswer> {
    // A role with nothing after it still ends its line.
    let mut file = asked(role, arguments);
    file.push(b'\n');
    given(Format::Pdf, &file, limits).map(|answer| String::from_utf8(answer).expect("text"))
}

/// The same program with the same request, started as any program is.
fn uncontained(role: &str, arguments: &[&str]) -> String {
    let mut file = asked(role, arguments);
    file.push(b'\n');
    let mut child = Command::new(hostile())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("started");
    let mut input = child.stdin.take().expect("its input");
    input
        .write_all(&request_head(Format::Pdf, file.len()).expect("a head"))
        .expect("written");
    input.write_all(&file).expect("written");
    drop(input);
    let output = child.wait_with_output().expect("ended").stdout;
    assert!(
        output.len() > 4,
        "it did not answer outside the containment"
    );
    String::from_utf8(output[4..].to_vec()).expect("text")
}

/// What a hostile file could want, all of it really there while the test runs.
struct Wanted {
    folder: PathBuf,
    credential: String,
    // Kept open: the pipe and the port are there to be reached.
    _runtime: tokio::runtime::Runtime,
    _pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    pipe: String,
    address: String,
}

impl Wanted {
    #[expect(
        clippy::disallowed_types,
        reason = "a port of this computer for the reader to fail to reach"
    )]
    fn new() -> Wanted {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("delego-win-reader-{id}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        std::fs::write(folder.join("ledger.db"), b"the person's work").expect("a file");
        let credential = format!("delego/test/reader-{id}");
        write_confirmed(&WindowsVault, &credential, "synthetic", &CONFIRMATION)
            .expect("a credential");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .expect("a runtime");
        let pipe = format!(r"\\.\pipe\delego-win-reader-{id}");
        let server = {
            let _inside = runtime.enter();
            crate::create_pipe_server(&pipe, true).expect("a pipe as Core makes it")
        };
        let port = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = port.local_addr().expect("its address").to_string();
        // Never accepted from: the connection is made by Windows, and that is what is tried.
        std::mem::forget(port);
        Wanted {
            folder,
            credential,
            _runtime: runtime,
            _pipe: server,
            pipe,
            address,
        }
    }
}

impl Drop for Wanted {
    fn drop(&mut self) {
        // Confirmed: Windows can undo a deletion while other tests change credentials (M5 T5.2).
        let _ = delete_confirmed(&WindowsVault, &self.credential, &CONFIRMATION);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn q30_the_reader_reaches_no_file_socket_program_key_or_pipe() {
    let wanted = Wanted::new();
    let file = wanted.folder.join("ledger.db");
    let home = std::env::var("USERPROFILE").expect("the person's folder");
    let id = std::process::id().to_string();
    let sid = crate::current_user_sid().expect("the person's id");
    let arguments = [
        file.to_str().expect("a path"),
        wanted.folder.to_str().expect("a path"),
        &wanted.address,
        &wanted.pipe,
        &id,
        &wanted.credential,
        &home,
        &sid,
    ];
    let inside = contained("tries", &arguments, &USUAL).expect("an answer");
    // Outside every one of them works, so inside it is the containment that stops it. Last, since
    // one of them takes the pipe's only place.
    let outside = uncontained("tries", &arguments);

    let tried = |answer: &str| answer.lines().map(str::to_string).collect::<Vec<_>>();
    let (inside, outside) = (tried(&inside), tried(&outside));
    assert_eq!(outside.len(), 19, "{outside:#?}");
    assert_eq!(inside.len(), 19, "{inside:#?}");
    for line in &outside {
        assert!(line.starts_with("DONE "), "nothing to stop: {line}");
    }
    for line in &inside {
        assert!(line.starts_with("refused "), "reached: {line}");
    }
    assert_eq!(
        std::fs::read(&file).expect("the file"),
        b"the person's work"
    );
}

#[test]
fn q30_only_the_two_pipes_come_along() {
    let answer = contained("what came along", &[], &USUAL).expect("an answer");
    let lines: Vec<&str> = answer.lines().collect();
    assert_eq!(lines[0], "arguments []");
    assert!(
        lines[1].to_lowercase().ends_with(r"\system32"),
        "{}",
        lines[1]
    );
    // Its environment is what `start` writes; Windows puts the container's folder in place of
    // this user's own.
    let mut names: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        .collect();
    names.retain(|name| !["LOCALAPPDATA", "SystemRoot", "TEMP", "TMP"].contains(name));
    assert_eq!(names, Vec::<&str>::new(), "{answer}");
    // Nothing of it names the person: `LOCALAPPDATA` is given as Windows' own folder.
    let home = std::env::var("USERPROFILE").expect("the person's folder");
    assert!(
        !answer.to_lowercase().contains(&home.to_lowercase()),
        "{answer}"
    );

    // A handle of this process that its children may inherit, as one another part of Delego is
    // about to pass on could be. The program is even told its number.
    let secret = std::env::temp_dir().join(format!("delego-win-handle-{}", std::process::id()));
    std::fs::write(&secret, b"the person's work").expect("a file");
    let open = OwnedHandle::from(File::open(&secret).expect("opened"));
    super::start::inheritable(&open).expect("inheritable");
    let number = (open.as_raw_handle() as usize).to_string();
    match contained("handle", &[&number], &USUAL) {
        Ok(answer) => assert!(answer.starts_with("refused"), "{answer}"),
        Err(NoAnswer::Failed(how)) => assert!(how.contains("0xC0000008"), "{how}"),
        Err(other) => panic!("{other:?}"),
    }
    drop(open);
    let _ = std::fs::remove_file(&secret);
}

#[test]
fn q30_nothing_can_be_left_for_the_next_reading() {
    // The folder and the two keys Windows made for the container are gone, and cannot be made
    // again. The folder is tried by the name in the program's environment and by the person's own
    // folder, the keys by their full names; the test above sees that the same call works outside.
    let local = std::env::var("LOCALAPPDATA").expect("the person's folder");
    let sid = crate::current_user_sid().expect("the person's id");
    let answer = contained("leaves", &[&local, &sid], &USUAL).expect("an answer");
    let mut lines = answer.lines();
    let first = lines.next().expect("the container's name");
    let tried: Vec<&str> = lines.collect();
    assert_eq!(tried.len(), 3 * 3 + 5, "{answer}");
    for line in tried {
        assert!(line.starts_with("refused "), "{line}");
    }
    // And no two readings have the same container.
    let next = contained("leaves", &[&local, &sid], &USUAL).expect("an answer");
    assert_ne!(next.lines().next(), Some(first));
}

/// Windows leaves a few folders and keys open to every container, and another program may leave
/// more. A reading that wrote there would tell the next one, or fill the disk.
#[test]
fn q30_what_is_open_to_every_container_is_not_open_to_writing() {
    let folder = std::env::temp_dir().join(format!("delego-win-open-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("open to all.txt");
    std::fs::write(&file, b"for everyone").expect("a file");
    let icacls = |arguments: &[&str]| {
        let done = Command::new("icacls.exe")
            .arg(&folder)
            .args(arguments)
            .stdout(Stdio::null())
            .status()
            .expect("icacls");
        assert!(done.success(), "{arguments:?}");
    };
    // Everyone, every container, every container of the less privileged kind; and the low label
    // containers have, or Windows would refuse them for being below the folder.
    icacls(&[
        "/grant",
        "*S-1-1-0:(OI)(CI)F",
        "*S-1-15-2-1:(OI)(CI)F",
        "*S-1-15-2-2:(OI)(CI)F",
        "/t",
    ]);
    icacls(&["/setintegritylevel", "(OI)(CI)L", "/t"]);
    let path = file.display().to_string();
    let answer = contained("open to all", &[&path], &USUAL).expect("an answer");
    let lines: Vec<&str> = answer.lines().collect();
    // It is read, so it is open; and every way to change something is refused.
    assert_eq!(lines[0], "DONE read", "{answer}");
    assert_eq!(lines.len(), 1 + 8, "{answer}");
    for line in &lines[1..] {
        assert!(line.starts_with("refused "), "{answer}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn q30_nothing_runs_when_a_layer_is_missing() {
    let mut layers = vec![
        (Layer::Container, "its container"),
        (Layer::LessPrivileged, "every packaged program"),
        (Layer::NoFolder, "no folder of its own"),
        (Layer::WritesNothing, "a token that writes nowhere"),
        (Layer::NoPrivileges, "no privilege"),
        (Layer::NoKeys, "no key of its own"),
        (Layer::Job, "its job"),
        (Layer::JobLimits, "its job's limits"),
        (Layer::TwoHandles, "only its input and its output"),
        (Layer::NoOtherProgram, "no other program"),
    ];
    // Windows gives these two to every AppContainer by itself, so leaving them out takes nothing
    // away: they are looked at all the same.
    let given = ["a wrong handle ends it", "addresses at random"];
    for (index, one) in MITIGATIONS.iter().enumerate() {
        if !given.contains(&one.what) {
            layers.push((Layer::Mitigation(index), one.what));
        }
    }
    assert_eq!(layers.len(), 10 + 6);
    // One more handle a child would inherit, for the run that does not say which ones it may.
    let (more, _other_end) = pipe().expect("a pipe");
    super::start::inheritable(&more).expect("inheritable");
    for (layer, what) in layers {
        LEFT_OUT.set(Some(layer));
        let answer = contained("read", &[], &USUAL);
        LEFT_OUT.set(None);
        match answer {
            Err(NoAnswer::NotContained(why)) => {
                assert!(why.contains(what), "{layer:?} is missing, and: {why}");
            }
            other => panic!("{layer:?} is missing, and it ran: {other:?}"),
        }
    }
    // With all of them it runs, and its answer passes.
    let answer = contained("read", &[], &USUAL).expect("an answer");
    assert!(matches!(
        check(Format::Pdf, answer.as_bytes()),
        Ok(Answer::Reading(_))
    ));
}

#[test]
fn q30_a_program_that_is_not_there_is_not_contained() {
    let missing = hostile().with_file_name("no such reader.exe");
    assert!(matches!(
        run(&missing, Format::Pdf, b"read\n", &USUAL),
        Err(NoAnswer::NotContained(_))
    ));
    assert!(matches!(
        run(
            Path::new("reader_tries.exe"),
            Format::Pdf,
            b"read\n",
            &USUAL
        ),
        Err(NoAnswer::NotContained(_))
    ));
}

#[test]
fn q30_a_reader_that_will_not_end_is_ended_by_its_limits() {
    for (role, why) in [
        ("waits", "it did not answer in time"),
        ("half, then waits", "it did not answer in time"),
        ("a letter at a time", "it did not answer in time"),
        ("too long", "a length no answer has"),
    ] {
        let started = Instant::now();
        let answer = contained(role, &[], &SMALL);
        let took = started.elapsed();
        match answer {
            Err(NoAnswer::Failed(how)) => assert!(how.contains(why), "{role}: {how}"),
            other => panic!("{role}: {other:?}"),
        }
        assert!(took < SMALL.clock + SLACK, "{role} took {took:?}");
    }
}

/// Windows keeps each write of its own in the pipe. On a busy computer, where Delego takes them
/// more slowly than they come, they reach the limit on what Windows keeps for the program before
/// its time is up (Silviu, 1 Jan 2027): either one ends it.
#[test]
fn q30_a_reader_that_floods_the_pipe_is_ended_by_its_limits() {
    let started = Instant::now();
    match contained("letters without a pause", &[], &SMALL) {
        Err(NoAnswer::Failed(how)) => assert!(
            [
                "it did not answer in time",
                "it took more of Windows' memory than it may"
            ]
            .contains(&how.as_str()),
            "{how}"
        ),
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < SMALL.clock + SLACK);
}

/// The time Windows spends for the program counts too, or it could take a processor for as long as
/// the clock lets it.
#[test]
fn q30_a_reader_that_spins_is_ended_by_its_processor_time() {
    let limits = Limits {
        processor: Duration::from_secs(1),
        clock: Duration::from_secs(15),
        ..USUAL
    };
    for role in ["spins", "spins in Windows"] {
        let started = Instant::now();
        match contained(role, &[], &limits) {
            Err(NoAnswer::Failed(how)) => {
                assert_eq!(how, "it used up its processor time", "{role}");
            }
            other => panic!("{role}: {other:?}"),
        }
        assert!(started.elapsed() < limits.clock, "{role}");
    }
}

/// A job counts a program's own memory only. What it shares, with nobody here, and what Windows
/// keeps for its objects is the computer's memory all the same.
#[test]
fn q30_a_reader_cannot_take_memory_its_job_does_not_count() {
    for (role, why) in [
        ("shares", "it took more memory than it may"),
        ("fills Windows", "it held more open than it may"),
        (
            "keeps regions",
            "it took more of Windows' memory than it may",
        ),
    ] {
        let started = Instant::now();
        match contained(role, &[], &SMALL) {
            Err(NoAnswer::Failed(how)) => {
                assert_eq!(how, why, "{role}");
            }
            other => panic!("{role}: {other:?}"),
        }
        // Also cleared away: a million regions keep Windows at it for more than a quarter of an
        // hour, during which nothing can end the program.
        assert!(started.elapsed() < SLACK, "{role}");
    }
}

/// What Windows keeps to describe one vast section shows only in the computer's own count.
#[test]
fn q30_a_reader_cannot_make_windows_take_the_computers_memory() {
    let _alone = COMPUTER.write().unwrap_or_else(PoisonError::into_inner);
    // For a moment it may show as the program's too: with this much of its own, only the computer's
    // count can end it.
    let limits = Limits {
        memory: 8 << 30,
        ..SMALL
    };
    let started = Instant::now();
    match run(
        &hostile(),
        Format::Pdf,
        b"describes a vast section\n",
        &limits,
    ) {
        Err(NoAnswer::Crowded(how)) => assert!(how.starts_with("Windows held much more"), "{how}"),
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < SLACK);
}

#[test]
fn q30_a_reader_cannot_go_before_the_persons_programs() {
    use windows_sys::Win32::System::Threading::{HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
    let answer = contained("rises", &[], &USUAL).expect("an answer");
    assert_eq!(answer, NORMAL_PRIORITY_CLASS.to_string());
    assert_eq!(uncontained("rises", &[]), HIGH_PRIORITY_CLASS.to_string());
}

#[test]
fn q30_a_reader_that_takes_all_the_memory_or_dies_gives_no_answer() {
    for role in ["eats", "nests", "aborts", "panics", "silent", "half"] {
        match contained(role, &[], &SMALL) {
            Err(NoAnswer::Failed(how)) => {
                assert!(how.contains("ended before it answered"), "{role}: {how}");
            }
            other => panic!("{role}: {other:?}"),
        }
    }
}

#[test]
fn q30_an_answer_is_taken_once_and_the_reader_ended() {
    for role in ["answers, then waits", "answers, then writes without end"] {
        let started = Instant::now();
        assert_eq!(contained(role, &[], &USUAL).expect("an answer"), "done");
        assert!(started.elapsed() < Duration::from_secs(10), "{role}");
    }
    // Nonsense comes back as it is: `crate::reader` checks every answer.
    let nonsense = contained("nonsense", &[], &USUAL).expect("bytes");
    assert!(check(Format::Pdf, nonsense.as_bytes()).is_err());
}

#[test]
fn q30_a_reader_that_does_not_read_holds_nothing_up() {
    // 16 MiB that nobody takes: the writer waits, and the reading ends all the same.
    let mut file = asked("deaf", &[]);
    file.push(b'\n');
    file.resize(MAX_FILE, b'x');
    let started = Instant::now();
    match given(Format::Pdf, &file, &SMALL) {
        Err(NoAnswer::Failed(how)) => assert!(how.contains("in time"), "{how}"),
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < SMALL.clock + SLACK);
}

#[test]
fn the_largest_file_goes_in_whole_and_several_at_once() {
    let mut file = asked("count", &[]);
    file.push(b'\n');
    let role = file.len();
    file.resize(MAX_FILE, b'x');
    let file = &file;
    std::thread::scope(|threads| {
        for _ in 0..3 {
            threads.spawn(move || {
                let answer = given(Format::Excel, file, &USUAL).expect("an answer");
                assert_eq!(answer, (MAX_FILE - role).to_string().into_bytes());
            });
        }
    });
    let longer = vec![b'x'; MAX_FILE + 1];
    assert!(given(Format::Excel, &longer, &USUAL).is_err());
    assert!(answer_frame(&vec![b' '; MAX_ANSWER]).is_some());
}

#[test]
fn the_longest_answer_comes_out_whole_and_several_at_once() {
    std::thread::scope(|threads| {
        for _ in 0..3 {
            threads.spawn(|| {
                for _ in 0..5 {
                    let answer = contained("the longest answer", &[], &USUAL).expect("an answer");
                    assert_eq!(answer.len(), MAX_ANSWER);
                }
            });
        }
    });
}

/// Windows counts what waits in a pipe as its writer's: an answer Delego has not read yet is no
/// fault of the reader's.
#[test]
fn an_answer_that_fills_the_pipe_is_within_the_limits() {
    let _shared = COMPUTER.read().unwrap_or_else(PoisonError::into_inner);
    let container = Container::new().expect("a container");
    let (theirs, input) = pipe().expect("a pipe");
    let (output, theirs_out) = pipe().expect("a pipe");
    let request = [
        request_head(Format::Pdf, 9).expect("a head").as_slice(),
        b"too long\n",
    ]
    .concat();
    let _giving = Giving::start(input, request).expect("a thread");
    let program =
        super::start::start(&hostile(), &container, theirs, theirs_out, &USUAL).expect("a program");
    program.resume().expect("let run");
    let output = File::from(output);
    let started = Instant::now();
    while waiting(&output).expect("a pipe").unwrap_or(0) < PIPE as usize {
        assert!(started.elapsed() < SLACK);
        std::thread::sleep(Duration::from_millis(1));
    }
    let used = program.used().expect("counted");
    assert!(used.described >= u64::from(PIPE), "{used:?}");
    assert_eq!(within(used, &USUAL), Ok(()));
}

/// Another process may have inherited the program's end of the pipe while it was made, and hold it
/// open after the program is gone. The thread that writes ends all the same.
#[test]
fn q30_no_thread_is_left_waiting_to_give_the_file() {
    let (held_elsewhere, input) = pipe().expect("a pipe");
    let giving = Giving::start(input, vec![0; MAX_FILE]).expect("a thread");
    std::thread::sleep(Duration::from_millis(50));
    // On a thread of its own, so a writer that is left makes this test fail and not wait with it.
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(giving);
        let _ = done.send(());
    });
    assert!(ended.recv_timeout(Duration::from_secs(5)).is_ok());
    drop(held_elsewhere);
}

const WORKER: &str = "DELEGO_WIN_TEST_READS_IN_A_JOB";

/// Role "worker": reads from inside a job, once its parent has put it there.
#[test]
fn role_worker_that_reads() {
    if std::env::var_os(WORKER).is_none() {
        return;
    }
    let mut go = String::new();
    std::io::stdin().read_line(&mut go).expect("told to go");
    let answer = contained("read", &[], &USUAL);
    println!("answered={}", answer.is_ok());
}

/// The worker lives in Core's job (architecture.md §5.1), which it cannot leave: the reader's job
/// stands inside that one, with its own limits.
#[test]
fn q30_the_reader_is_contained_from_inside_cores_job_too() {
    let _shared = COMPUTER.read().unwrap_or_else(PoisonError::into_inner);
    let mut worker = Command::new(std::env::current_exe().expect("the tests' program"))
        .args([
            "contained::tests::role_worker_that_reads",
            "--exact",
            "--nocapture",
        ])
        .env(WORKER, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("a worker");
    let job = crate::KillOnCloseJob::new(false).expect("a job");
    job.assign(&worker).expect("in it");
    worker
        .stdin
        .take()
        .expect("its input")
        .write_all(b"go\n")
        .expect("told");
    let output = worker.wait_with_output().expect("ended");
    let output = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.contains("answered=true"), "{output}");
}
