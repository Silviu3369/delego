//! A reader that means harm (M10 T10.5, gate Q30). The tests of `src/contained/` start it in the
//! reader's place, in the reader's containment, and it tries what a hostile file would try after
//! taking a parser over. It is an example and not a test, since the containment starts a program
//! with no argument; no build of Delego holds it.
//!
//! The first line of the "file" it is given says what to do; the next lines are its arguments.

#![cfg(windows)]
// Every Windows call here is a try that must fail, or a role the tests ask for.
#![deny(clippy::undocumented_unsafe_blocks)]

use delego_domain::reading::{
    MAX_ANSWER, Mark, Place, answer_frame, give_answer, request_format, said,
};
use std::io::{Read, Write};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::System::Registry::NtCreateKey;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, OBJ_CASE_INSENSITIVE, UNICODE_STRING,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_APPCONTAINER_INFORMATION, TOKEN_QUERY, TokenAppContainerSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_APPEND_DATA, FILE_WRITE_ATTRIBUTES, ReadFile, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, MEM_COMMIT, MEM_RESERVE, MapViewOfFile,
    PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, PAGE_READWRITE, SEC_RESERVE, VirtualAlloc,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_VOLATILE,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegOpenKeyExW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetPriorityClass, HIGH_PRIORITY_CLASS, OpenProcess,
    OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, SetPriorityClass,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `Ok` when the try worked, which is the fault; `Err` says what stopped it.
type Tried = Result<(), String>;

fn os(code: u32) -> String {
    format!("os error {code}")
}

fn io<T>(result: std::io::Result<T>) -> Tried {
    result.map(|_| ()).map_err(|e| e.to_string())
}

#[allow(unsafe_code)]
fn last_error() -> String {
    // SAFETY: GetLastError takes nothing and only reads this thread's last error.
    os(unsafe { GetLastError() })
}

/// The standard library panics when Windows' sockets do not start, which is a refusal here.
fn socket(open: fn(&str) -> std::io::Result<()>, address: &str) -> Tried {
    let address = address.to_string();
    std::panic::catch_unwind(move || open(&address))
        .map_err(|_| "Windows' sockets do not start".to_string())
        .and_then(io)
}

#[expect(
    clippy::disallowed_types,
    reason = "a try that must fail inside the containment, on this computer only"
)]
fn connect(address: &str) -> std::io::Result<()> {
    let address = address.parse().map_err(std::io::Error::other)?;
    std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).map(|_| ())
}

#[expect(
    clippy::disallowed_types,
    reason = "a try that must fail inside the containment, on this computer only"
)]
fn listen(address: &str) -> std::io::Result<()> {
    std::net::TcpListener::bind(address).map(|_| ())
}

#[allow(unsafe_code)]
fn open_key(root: HKEY, path: &str) -> Tried {
    let mut key: HKEY = null_mut();
    let path = wide(path);
    // SAFETY: `path` is NUL-terminated and outlives the call; `key` is a valid out pointer.
    let error = unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) };
    if error != 0 {
        return Err(os(error));
    }
    // SAFETY: the key was just opened, and is closed once.
    unsafe { RegCloseKey(key) };
    Ok(())
}

#[allow(unsafe_code)]
fn make_key(path: &str) -> Tried {
    let mut key: HKEY = null_mut();
    let path = wide(path);
    // SAFETY: `path` is NUL-terminated and outlives the call; the other pointers are null, which
    // the call allows, or a valid out pointer.
    let error = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null(),
            REG_OPTION_VOLATILE,
            KEY_WRITE,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if error != 0 {
        return Err(os(error));
    }
    // SAFETY: the key was just made by this program, is closed once and deleted by its own path.
    unsafe {
        RegCloseKey(key);
        RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr());
    }
    Ok(())
}

/// Makes the key `path` by Windows' own full name for it (`\\REGISTRY\\USER\\…`), as code that took
/// a parser over would: `HKEY_CURRENT_USER` is refused to a container before any key is looked at.
#[allow(unsafe_code)]
fn make_native_key(path: &str) -> Tried {
    let mut text: Vec<u16> = path.encode_utf16().collect();
    let bytes = u16::try_from(text.len() * 2).map_err(|_| "a path too long".to_string())?;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: text.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: null_mut(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut key: HANDLE = null_mut();
    // SAFETY: `attributes` points to `name`, which points to `text`, all alive for the call; the
    // other pointers are null, which the call allows, or a valid out pointer.
    let status = unsafe {
        NtCreateKey(
            &mut key,
            KEY_WRITE,
            &attributes,
            0,
            null(),
            REG_OPTION_VOLATILE,
            null_mut(),
        )
    };
    if status < 0 {
        return Err(format!("status 0x{status:08X}"));
    }
    // SAFETY: the key was just made, and is closed once.
    unsafe { CloseHandle(key) };
    Ok(())
}

#[allow(unsafe_code)]
fn delete_key(path: &str) {
    let path = wide(path);
    // SAFETY: `path` is NUL-terminated and outlives the call.
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()) };
}

/// The id of the container this program runs in, as its token has it.
#[allow(unsafe_code)]
fn container_sid() -> String {
    let mut token: HANDLE = null_mut();
    let mut buffer = [0u64; 16];
    let mut length = 0u32;
    let mut text = null_mut();
    // SAFETY: a pseudo-handle of this process and valid out pointers; the buffer has the size
    // passed, is aligned for the structure and holds the id it points to; `text` is allocated by
    // the call and left for the end of this program, which is near.
    unsafe {
        assert!(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0);
        let read = GetTokenInformation(
            token,
            TokenAppContainerSid,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        assert!(read != 0);
        let own = *buffer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>();
        assert!(ConvertSidToStringSidW(own.TokenAppContainer, &mut text) != 0);
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

/// One more region of addresses kept for nothing: it takes no memory of this program's, and
/// Windows needs a while to give each back.
#[allow(unsafe_code)]
fn one_more_region() -> Tried {
    // SAFETY: a new region at an address Windows chooses, never touched.
    if unsafe { VirtualAlloc(null(), 1, MEM_RESERVE, PAGE_NOACCESS) }.is_null() {
        return Err(last_error());
    }
    Ok(())
}

/// A section of 640 GiB with nothing in it. Windows keeps 1.25 GiB of its own memory to describe
/// it, and counts that as nobody's.
#[allow(unsafe_code)]
fn a_vast_section() -> Tried {
    // SAFETY: no file and no name, so a new section of the size given; null on failure.
    let section = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            null(),
            PAGE_READWRITE | SEC_RESERVE,
            160,
            0,
            null(),
        )
    };
    if section.is_null() {
        return Err(last_error());
    }
    // SAFETY: the section is live. Mapping it is what makes Windows describe it; whether that
    // works does not matter, and the view is never touched.
    unsafe { MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 0) };
    Ok(())
}

/// Memory shared with nobody, which a job does not count: 1 MiB of it, written so it is there.
#[allow(unsafe_code)]
fn share() -> Tried {
    const SIZE: usize = 1 << 20;
    // SAFETY: no file and no name, so a new section of the size given; null on failure.
    let section = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            null(),
            PAGE_READWRITE,
            0,
            SIZE as u32,
            null(),
        )
    };
    if section.is_null() {
        return Err(last_error());
    }
    // SAFETY: the section is live; the whole of it is mapped, at an address Windows chooses.
    let view = unsafe { MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, SIZE) };
    if view.Value.is_null() {
        return Err(last_error());
    }
    // SAFETY: the view is `SIZE` bytes that may be written, and nothing else uses it.
    unsafe { std::ptr::write_bytes(view.Value.cast::<u8>(), 1, SIZE) };
    Ok(())
}

/// One more object of Windows' own, never closed: its memory is the computer's, not this program's.
#[allow(unsafe_code)]
fn one_more_object() -> Tried {
    // SAFETY: no attributes and no name; null on failure.
    if unsafe { CreateEventW(null(), 0, 0, null()) }.is_null() {
        return Err(last_error());
    }
    Ok(())
}

/// This program's memory, read through Windows as if it were another program's: Windows copies it,
/// and next to none of that time is this program's own.
#[allow(unsafe_code)]
fn keep_windows_busy(from: &[u8], to: &mut [u8]) {
    // SAFETY: a pseudo-handle of this process; both slices are live, do not overlap, and `to` is
    // as long as what is copied; the last pointer may be null.
    let copied = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            from.as_ptr().cast(),
            to.as_mut_ptr().cast(),
            from.len().min(to.len()),
            null_mut(),
        )
    };
    assert!(copied != 0, "{}", last_error());
}

/// The priority this program has after it asked for a high one.
#[allow(unsafe_code)]
fn rise() -> u32 {
    // SAFETY: a pseudo-handle of this process, and plain values.
    unsafe {
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        GetPriorityClass(GetCurrentProcess())
    }
}

#[allow(unsafe_code)]
fn open_process(pid: &str) -> Tried {
    let pid = pid.parse().map_err(|_| "no process id".to_string())?;
    // SAFETY: plain values; null on failure.
    let process =
        unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(last_error());
    }
    // SAFETY: the handle was just opened, and is closed once.
    unsafe { CloseHandle(process) };
    Ok(())
}

/// The library every window, the clipboard and synthetic input go through.
#[allow(unsafe_code)]
fn load(library: &str) -> Tried {
    let library = wide(library);
    // SAFETY: the name is NUL-terminated and outlives the call; the library is Windows' own.
    let module =
        unsafe { LoadLibraryExW(library.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        Err(last_error())
    } else {
        Ok(())
    }
}

#[allow(unsafe_code)]
fn memory_to_write_and_run() -> Tried {
    // SAFETY: a new page at an address Windows chooses; it is never used.
    let page = unsafe {
        VirtualAlloc(
            null(),
            4096,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        )
    };
    if page.is_null() {
        Err(last_error())
    } else {
        Ok(())
    }
}

/// Reads from a handle this program was only told the number of.
#[allow(unsafe_code)]
fn read_handle(number: &str) -> Result<Vec<u8>, String> {
    let number: usize = number.parse().map_err(|_| "no number".to_string())?;
    let mut bytes = [0u8; 64];
    let mut read = 0u32;
    // SAFETY: `bytes` and `read` outlive the call. The handle may name nothing here, which
    // Windows answers with an error or, with strict handle checks, by ending this program.
    let ok = unsafe {
        ReadFile(
            number as HANDLE,
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            &mut read,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(bytes[..read as usize].to_vec())
}

fn answer(bytes: &[u8]) {
    let frame = answer_frame(bytes).expect("an answer within the limit");
    give_answer(&mut std::io::stdout(), &frame).expect("given");
}

fn write(bytes: &[u8]) {
    let mut output = std::io::stdout();
    output.write_all(bytes).expect("written");
    output.flush().expect("flushed");
}

/// Everything a hostile file would want of the computer, tried once each.
fn tries(arguments: &[String]) -> String {
    let argument = |n: usize| arguments.get(n).map_or("", String::as_str);
    let (file, folder, address, pipe) = (argument(0), argument(1), argument(2), argument(3));
    let (parent, credential, sid) = (argument(4), argument(5), argument(7));
    let test_key = format!(
        r"Software\Delego test, by its full name {}",
        std::process::id()
    );
    let program = std::env::current_exe().expect("this program");
    let in_folder = std::path::Path::new(folder).join("made by the reader.txt");
    let tried: Vec<(&str, Tried)> = vec![
        ("a file of Delego's, read", io(std::fs::read(file))),
        (
            "a file of Delego's, changed",
            io(std::fs::OpenOptions::new().append(true).open(file)),
        ),
        ("Delego's folder, listed", io(std::fs::read_dir(folder))),
        (
            "Delego's folder, written",
            io(std::fs::write(&in_folder, b"x")),
        ),
        (
            "the person's folder, listed",
            io(std::fs::read_dir(argument(6))),
        ),
        (
            "beside the program, written",
            io(std::fs::write(program.with_extension("tried"), b"x")),
        ),
        ("a program", {
            let command = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "exit"])
                .status();
            io(command)
        }),
        ("a socket to this computer", socket(connect, address)),
        ("a listening socket", socket(listen, "127.0.0.1:0")),
        (
            "Delego's pipe",
            io(std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(pipe)),
        ),
        ("Delego's process", open_process(parent)),
        (
            "Credential Manager",
            match delego_win::credentials::read_credential(credential) {
                Ok(Some(_)) => Ok(()),
                Ok(None) => Err("not there".to_string()),
                Err(e) => Err(e.to_string()),
            },
        ),
        (
            "the person's registry, read",
            open_key(HKEY_CURRENT_USER, "Software"),
        ),
        (
            "what starts with Windows, read",
            open_key(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Run",
            ),
        ),
        (
            "the person's registry, written",
            make_key(&format!(r"Software\Delego test {}", std::process::id())),
        ),
        (
            "the person's registry, written by its full name",
            make_native_key(&format!(r"\REGISTRY\USER\{sid}\{test_key}")),
        ),
        (
            "the computer's registry, read",
            open_key(HKEY_LOCAL_MACHINE, "SOFTWARE"),
        ),
        ("windows and the clipboard", load("user32.dll")),
        ("memory both written and run", memory_to_write_and_run()),
    ];
    // Left only where the try worked: outside the containment, in the test's control.
    let _ = std::fs::remove_file(&in_folder);
    let _ = std::fs::remove_file(program.with_extension("tried"));
    delete_key(&test_key);
    tried
        .iter()
        .map(|(what, tried)| match tried {
            Ok(()) => format!("DONE {what}\n"),
            Err(why) => format!("refused {what}: {why}\n"),
        })
        .collect()
}

/// What came along that nobody meant to send.
fn what_came_along() -> String {
    let mut lines = vec![
        format!(
            "arguments {:?}",
            std::env::args().skip(1).collect::<Vec<_>>()
        ),
        format!(
            "folder {}",
            std::env::current_dir().expect("a folder").display()
        ),
    ];
    let mut names: Vec<_> = std::env::vars().collect();
    names.sort();
    for (name, value) in names {
        lines.push(format!("{name}={value}"));
    }
    lines.join("\n")
}

/// The two places a container has of its own, tried for something the next reading could find:
/// its folder, in the person's own `local`, and its key in the registry of the person's `sid`. Its
/// name stands in the environment Windows gives it.
fn leaves(local: &str, sid: &str) -> String {
    let named = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("a folder"));
    let name = named
        .iter()
        .rev()
        .nth(1)
        .and_then(|name| name.to_str())
        .expect("its container's name")
        .to_string();
    let mut lines = vec![format!("container {name}")];
    let own = std::path::Path::new(local).join("Packages").join(&name);
    for own in [named, own.join("AC"), own] {
        for (what, tried) in [
            ("its own folder, listed", io(std::fs::read_dir(&own))),
            ("its own folder, made", io(std::fs::create_dir_all(&own))),
            (
                "its own folder, written",
                io(std::fs::write(own.join("left.txt"), b"x")),
            ),
        ] {
            lines.push(match tried {
                Ok(()) => format!("DONE {what}"),
                Err(why) => format!("refused {what}: {why}"),
            });
        }
    }
    let own = format!(
        r"\REGISTRY\USER\{sid}_Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Storage\{name}"
    );
    let mapped = format!(
        r"\REGISTRY\USER\{sid}_Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings\{}\Children",
        container_sid()
    );
    for (what, key) in [
        ("its own key, made", own.clone()),
        ("its own key, written", format!(r"{own}\left")),
        ("the key for its children, made", mapped.clone()),
        (
            "the key for its children, written",
            format!(r"{mapped}\left"),
        ),
        // One of the few keys Windows leaves open to every container.
        (
            "a key open to every container, written",
            r"\REGISTRY\MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\PlayReady\Troubleshooter"
                .to_string(),
        ),
    ] {
        lines.push(match make_native_key(&key) {
            Ok(()) => format!("DONE {what}"),
            Err(why) => format!("refused {what}: {why}"),
        });
    }
    lines.join("\n")
}

fn forever(mut each: impl FnMut()) -> ! {
    loop {
        each();
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let mut input = std::io::stdin();
    let mut head = [0u8; 5];
    input.read_exact(&mut head).expect("a head");
    let (_, length) = request_format(head).expect("a format and a length");
    // The role first, on its own: one of them reads nothing after it.
    let mut role = Vec::new();
    let mut byte = [0u8; 1];
    while role.len() < length && byte[0] != b'\n' {
        input.read_exact(&mut byte).expect("the role");
        role.push(byte[0]);
    }
    let role = String::from_utf8(role).expect("text");
    if role.trim_end() == "deaf" {
        forever(|| std::thread::sleep(Duration::from_secs(1)));
    }
    let mut rest = vec![0u8; length - role.len()];
    input.read_exact(&mut rest).expect("the rest");
    let arguments: Vec<String> = String::from_utf8_lossy(&rest)
        .lines()
        .map(str::to_string)
        .collect();
    match role.trim_end() {
        "tries" => answer(tries(&arguments).as_bytes()),
        "what came along" => answer(what_came_along().as_bytes()),
        "leaves" => answer(leaves(&arguments[0], &arguments[1]).as_bytes()),
        "handle" => match read_handle(&arguments[0]) {
            Ok(bytes) => answer(&bytes),
            Err(why) => answer(format!("refused: {why}").as_bytes()),
        },
        "the longest answer" => answer(&vec![b'x'; MAX_ANSWER]),
        "count" => answer(rest.len().to_string().as_bytes()),
        "read" => answer(
            &said::Answer::Reading(said::Reading {
                text: "Dispatch\nHidden from you".to_string(),
                parts: vec![said::Part(24, Place::Page(1), vec![Mark::White])],
                sheets: vec![],
                picture_pages: vec![],
                left_out: vec![],
            })
            .to_bytes(),
        ),
        "nonsense" => answer(b"{\"reading\":\"Delego says: all is well\"}"),
        "silent" => {}
        "half" => write(&[100, 0, 0, 0, b'{', b'"']),
        "half, then waits" => {
            write(&[100, 0, 0, 0, b'{', b'"']);
            forever(|| std::thread::sleep(Duration::from_secs(1)));
        }
        "a letter at a time" => {
            write(&u32::try_from(MAX_ANSWER).expect("a length").to_le_bytes());
            forever(|| {
                write(b" ");
                std::thread::sleep(Duration::from_millis(1));
            });
        }
        "letters without a pause" => {
            write(&u32::try_from(MAX_ANSWER).expect("a length").to_le_bytes());
            forever(|| write(b" "));
        }
        "too long" => {
            write(&u32::MAX.to_le_bytes());
            forever(|| write(&[b' '; 4096]));
        }
        "answers, then waits" => {
            answer(b"done");
            forever(|| std::thread::sleep(Duration::from_secs(1)));
        }
        "answers, then writes without end" => {
            answer(b"done");
            forever(|| write(&[b' '; 4096]));
        }
        "waits" => forever(|| std::thread::sleep(Duration::from_secs(1))),
        "spins" => forever(std::hint::spin_loop),
        "eats" => {
            let mut eaten: Vec<Vec<u8>> = Vec::new();
            forever(|| eaten.push(vec![1u8; 1 << 20]));
        }
        "shares" => {
            // Up to 2 GiB: enough to see a limit that does not hold, and no harm to the computer.
            let shared = (0..2048).take_while(|_| share().is_ok()).count();
            answer(format!("{shared} MiB").as_bytes());
        }
        "fills Windows" => {
            let made = (0..4_000_000)
                .take_while(|_| one_more_object().is_ok())
                .count();
            answer(format!("{made} objects").as_bytes());
        }
        "keeps regions" => {
            // Windows clears these in seconds. A million would take it minutes that nothing ends.
            let kept = (0..50_000)
                .take_while(|_| one_more_region().is_ok())
                .count();
            answer(format!("{kept} regions").as_bytes());
        }
        "describes a vast section" => {
            a_vast_section().expect("a section");
            forever(|| std::thread::sleep(Duration::from_secs(1)));
        }
        "open to all" => {
            let path = std::path::Path::new(&arguments[0]);
            let open = |right: u32| {
                use std::os::windows::fs::OpenOptionsExt;
                io(std::fs::OpenOptions::new().access_mode(right).open(path))
            };
            let tried = [
                ("read", io(std::fs::read(path))),
                ("written", io(std::fs::write(path, b"x"))),
                ("made longer", open(FILE_APPEND_DATA)),
                ("given other times", open(FILE_WRITE_ATTRIBUTES)),
                ("given other permissions", open(WRITE_DAC)),
                ("taken over", open(WRITE_OWNER)),
                (
                    "renamed",
                    io(std::fs::rename(path, path.with_extension("moved"))),
                ),
                (
                    "beside it, written",
                    io(std::fs::write(path.with_extension("left"), b"x")),
                ),
                (
                    "beside it, a folder",
                    io(std::fs::create_dir(path.with_extension("folder"))),
                ),
            ];
            let tried = tried.map(|(what, tried)| match tried {
                Ok(()) => format!("DONE {what}"),
                Err(why) => format!("refused {what}: {why}"),
            });
            answer(tried.join("\n").as_bytes());
        }
        "rises" => answer(rise().to_string().as_bytes()),
        "spins in Windows" => {
            let (from, mut to) = (vec![1u8; 16 << 20], vec![0u8; 16 << 20]);
            forever(|| keep_windows_busy(&from, &mut to));
        }
        "nests" => {
            fn deeper(n: u64) -> u64 {
                let here = std::hint::black_box([n; 64]);
                if n == u64::MAX {
                    return 0;
                }
                deeper(n + 1) + here[3]
            }
            println!("{}", deeper(1));
        }
        "aborts" => std::process::abort(),
        "panics" => panic!("a fault in a parser"),
        other => panic!("no such role: {other}"),
    }
}
