//! The AppContainer a reader runs in (ADR-037, 3): made for one reading, with a random name and
//! no capability, and deleted after it. Windows gives a container places of its own to write in: a
//! folder, and two keys in the person's registry. They are removed before the reader starts. Its
//! token may write nowhere besides (`start`), so this is the second of two walls.

use crate::identity::{current_user_sid, sid_to_string, wide_to_string};
use crate::process::ProcessWaiter;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER};
use windows_sys::Win32::NetworkManagement::WindowsFirewall::{
    INET_FIREWALL_APP_CONTAINER, NetworkIsolationEnumAppContainers,
    NetworkIsolationFreeAppContainers,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, GetAppContainerFolderPath,
};
use windows_sys::Win32::Security::{FreeSid, PSID};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegDeleteTreeW, RegOpenKeyExW,
};
use windows_sys::core::HRESULT;

/// Every reader's container begins with this, then the id of the process that made it and a
/// random part. The id tells a container left behind from one in use.
const PREFIX: &str = "delego.reader.";

/// Where Windows keeps what it knows of each container, in the person's registry.
const KEYS: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer";

/// A container that exists as long as this value.
#[derive(Debug)]
pub(super) struct Container {
    name: String,
    sid: PSID,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// These calls answer with an HRESULT, never with the thread's last error.
fn succeeded(what: &str, result: HRESULT) -> io::Result<()> {
    if result >= 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("{what}: 0x{result:08X}")))
    }
}

#[allow(unsafe_code)]
fn random() -> io::Result<u128> {
    let mut bytes = [0u8; 16];
    // SAFETY: `bytes` is a buffer of the length passed; no algorithm handle is needed with the
    // system's preferred generator.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other(format!("BCryptGenRandom: 0x{status:08X}")));
    }
    Ok(u128::from_ne_bytes(bytes))
}

impl Container {
    /// A new container for this process's next reading.
    pub(super) fn new() -> io::Result<Container> {
        let random = random()?;
        Container::named(format!("{PREFIX}{}.{random:032x}", std::process::id()))
    }

    /// Fails when a container of this name exists: one container is never used twice.
    #[allow(unsafe_code)]
    pub(super) fn named(name: String) -> io::Result<Container> {
        let text = wide(&name);
        let mut sid: PSID = null_mut();
        // SAFETY: the three texts are one NUL-terminated string that outlives the call; no
        // capability is given (null, 0); `sid` receives a SID that FreeSid frees.
        let result = unsafe {
            CreateAppContainerProfile(
                text.as_ptr(),
                text.as_ptr(),
                text.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        succeeded("CreateAppContainerProfile", result)?;
        Ok(Container { name, sid })
    }

    /// Valid as long as `self`.
    pub(super) fn sid(&self) -> PSID {
        self.sid
    }

    /// The folder Windows made for the container: `…\Packages\<name>`.
    #[allow(unsafe_code)]
    pub(super) fn folder(&self) -> io::Result<PathBuf> {
        let sid = wide(&sid_to_string(self.sid)?);
        let mut path = null_mut();
        // SAFETY: `sid` is NUL-terminated and outlives the call; `path` receives a string that
        // CoTaskMemFree frees.
        let result = unsafe { GetAppContainerFolderPath(sid.as_ptr(), &mut path) };
        succeeded("GetAppContainerFolderPath", result)?;
        // SAFETY: on success `path` is a NUL-terminated string that is ours until it is freed.
        let inner = PathBuf::from(unsafe { wide_to_string(path) });
        // SAFETY: allocated by the call above, freed exactly once.
        unsafe { CoTaskMemFree(path.cast()) };
        own_folder(&self.name, &inner)
    }

    /// Removes that folder. An error when there is none: Windows would then have made it somewhere
    /// this code does not know.
    pub(super) fn remove_folder(&self) -> io::Result<()> {
        std::fs::remove_dir_all(self.folder()?)
    }

    /// Whether the container has a folder now.
    pub(super) fn has_folder(&self) -> io::Result<bool> {
        self.folder()?.try_exists()
    }
}

/// The registry's calls answer with the error itself, never with the thread's last error.
fn registry(error: u32) -> io::Result<()> {
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error as i32))
    }
}

impl Container {
    /// The two keys a program in the container could write under, from the root of the person's
    /// registry: one by the container's name, one by its id.
    fn keys(&self) -> io::Result<[Vec<u16>; 2]> {
        let sid = sid_to_string(self.sid)?;
        Ok([
            wide(&format!(r"{KEYS}\Storage\{}", self.name)),
            wide(&format!(r"{KEYS}\Mappings\{sid}\Children")),
        ])
    }

    /// Removes them. A program could fill them with keys that take Windows hours to delete with
    /// the container, or name another container there, which is then deleted from Windows' list.
    /// An error when one is not there, as for the folder.
    #[allow(unsafe_code)]
    pub(super) fn remove_keys(&self) -> io::Result<()> {
        for key in self.keys()? {
            // SAFETY: the path is NUL-terminated and outlives the call. It holds this container's
            // own name or id, neither of which has a `\\`: nothing but its own key and what is
            // under that is deleted.
            registry(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) })?;
        }
        Ok(())
    }

    /// Whether the container has one of them now.
    pub(super) fn has_keys(&self) -> io::Result<bool> {
        let [name, id] = self.keys()?;
        Ok(exists(&name)? || exists(&id)?)
    }
}

/// Whether the person's registry has the key `path`, which ends with a NUL.
#[allow(unsafe_code)]
fn exists(path: &[u16]) -> io::Result<bool> {
    assert_eq!(path.last(), Some(&0));
    let mut found: HKEY = null_mut();
    // SAFETY: the path is NUL-terminated and outlives the call; `found` is a valid out pointer.
    let error = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut found) };
    if error == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    registry(error)?;
    // SAFETY: the key was just opened, and is closed once.
    unsafe { RegCloseKey(found) };
    Ok(true)
}

/// The container's whole folder from the inner one Windows names (`…\<name>\AC`). What is not
/// that shape is refused: it is about to be deleted with everything in it.
fn own_folder(name: &str, inner: &Path) -> io::Result<PathBuf> {
    let folder = inner.parent().filter(|folder| {
        inner.file_name().is_some_and(|last| last == "AC")
            && folder
                .file_name()
                .is_some_and(|own| own.eq_ignore_ascii_case(name))
    });
    folder
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other("Windows named a folder that is not the container's own"))
}

impl Drop for Container {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // A container that cannot be deleted now is deleted when Core starts.
        let _ = delete(&self.name);
        // SAFETY: `sid` was allocated by CreateAppContainerProfile and is freed exactly once.
        unsafe { FreeSid(self.sid) };
    }
}

#[allow(unsafe_code)]
fn delete(name: &str) -> io::Result<()> {
    let name = wide(name);
    // SAFETY: the name is NUL-terminated and outlives the call.
    succeeded("DeleteAppContainerProfile", unsafe {
        DeleteAppContainerProfile(name.as_ptr())
    })
}

/// The names of every reader's container of this user, in use or left behind. Windows lists those
/// of every user of the computer, and deletes only this one's.
#[allow(unsafe_code)]
pub(super) fn readers() -> io::Result<Vec<String>> {
    let person = current_user_sid()?;
    let mut count = 0u32;
    let mut list: *mut INET_FIREWALL_APP_CONTAINER = null_mut();
    // SAFETY: both out pointers are valid; `list` receives `count` entries that
    // NetworkIsolationFreeAppContainers frees.
    let error = unsafe { NetworkIsolationEnumAppContainers(0, &mut count, &mut list) };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let mut names = Vec::new();
    for index in 0..count as usize {
        // SAFETY: `list` holds `count` entries, each with a NUL-terminated name or none and a
        // user's SID or none.
        let entry = unsafe { &*list.add(index) };
        if entry.appContainerName.is_null() || entry.userSid.is_null() {
            continue;
        }
        if sid_to_string(entry.userSid.cast()).is_ok_and(|user| user == person) {
            // SAFETY: as above; the string lives until the list is freed.
            names.push(unsafe { wide_to_string(entry.appContainerName) });
        }
    }
    if !list.is_null() {
        // SAFETY: allocated by the call above, freed exactly once, after its last use.
        unsafe { NetworkIsolationFreeAppContainers(list) };
    }
    names.retain(|name| maker(name).is_some());
    Ok(names)
}

/// The id of the process that made the container of this name, when it is a reader's.
fn maker(name: &str) -> Option<u32> {
    let (process, random) = name.strip_prefix(PREFIX)?.split_once('.')?;
    let whole = random.len() == 32 && random.bytes().all(|b| b.is_ascii_hexdigit());
    process.parse().ok().filter(|_| whole)
}

/// Whether no process of this id runs. One that cannot be asked counts as running.
fn has_ended(process: u32) -> bool {
    match ProcessWaiter::open(process) {
        Ok(waiter) => waiter.wait(Duration::ZERO).unwrap_or(false),
        Err(error) => error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32),
    }
}

/// Deletes the containers whose maker has ended: a computer that stopped, or a Delego that was
/// ended, during a reading. One in use by another Delego of this user stays. Answers how many
/// were deleted.
///
/// A maker's id that Windows has since given to another program keeps its container until a later
/// start: it holds nothing, since its reader could write nowhere.
pub(super) fn remove_left_behind() -> io::Result<usize> {
    const TRIES: usize = 3;
    let mut deleted = 0;
    let mut problem = None;
    for _ in 0..TRIES {
        problem = None;
        for name in readers()? {
            if !maker(&name).is_some_and(has_ended) {
                continue;
            }
            match delete(&name) {
                Ok(()) => deleted += 1,
                Err(error) => problem = Some(error),
            }
        }
        if problem.is_none() {
            break;
        }
        // Another Delego that starts now may be deleting the same one, and then Windows refuses
        // it here: what is still there after a moment is the problem.
        std::thread::sleep(Duration::from_millis(100));
    }
    problem.map_or(Ok(deleted), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_containers_own_folder_is_ever_removed() {
        let name = "delego.reader.7.00112233445566778899aabbccddeeff";
        let own = format!(r"C:\Users\x\AppData\Local\Packages\{name}\AC");
        assert_eq!(
            own_folder(name, Path::new(&own)).expect("its own"),
            Path::new(r"C:\Users\x\AppData\Local\Packages").join(name)
        );
        for other in [
            r"C:\Users\x\AppData\Local\Packages\delego.reader.8.00112233445566778899aabbccddeeff\AC",
            r"C:\Users\x\AppData\Local\Packages",
            r"C:\Users\x\AC",
            r"AC",
            "",
        ] {
            assert!(own_folder(name, Path::new(other)).is_err(), "{other}");
        }
    }

    #[test]
    fn a_name_says_which_process_made_it() {
        let random = "00112233445566778899aabbccddeeff";
        assert_eq!(maker(&format!("delego.reader.4711.{random}")), Some(4711));
        for other in [
            "Microsoft.WindowsCalculator".to_string(),
            "delego.reader.".to_string(),
            "delego.reader.4711".to_string(),
            format!("delego.reader.x.{random}"),
            format!("delego.reader.4711.{random}0"),
            format!("delego.reader.4711.{}", random.replace('f', "g")),
            format!("another.delego.reader.4711.{random}"),
        ] {
            assert_eq!(maker(&other), None, "{other}");
        }
    }

    #[test]
    fn a_container_of_a_name_that_exists_is_never_used() {
        let first = Container::new().expect("a container");
        assert!(Container::named(first.name.clone()).is_err());
        // The one that failed did not delete the first.
        assert!(readers().expect("listed").contains(&first.name));
        // Nor is one made with a name Windows does not take.
        assert!(Container::named("x".repeat(65)).is_err());
    }

    /// Containers as a Core that was ended leaves them: made for a program that ran then and does
    /// not now. It runs until all are made, since a test beside this one deletes what an ended
    /// program left. While the `Child` lives, Windows gives its id to nobody else.
    fn left_behind(count: usize) -> (std::process::Child, Vec<(String, PathBuf)>) {
        let mut program = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "set /p wait="])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a process");
        let left = (0..count)
            .map(|_| {
                let number = random().expect("random");
                let name = format!("{PREFIX}{}.{number:032x}", program.id());
                let container = Container::named(name.clone()).expect("made");
                let folder = container.folder().expect("its folder");
                assert!(folder.exists(), "Windows makes one with every container");
                assert!(readers().expect("listed").contains(&name));
                std::mem::forget(container);
                (name, folder)
            })
            .collect();
        // Closes its input, which ends it.
        program.wait().expect("ended");
        (program, left)
    }

    #[test]
    fn q30_a_container_left_behind_is_deleted_and_one_in_use_is_not() {
        let (ended, left) = left_behind(1);
        let (left, folder) = &left[0];
        let in_use = Container::new().expect("one in use");

        remove_left_behind().expect("deleted");
        let now = readers().expect("listed");
        assert!(!now.contains(left), "left behind, and still there");
        assert!(!folder.exists(), "with its folder");
        assert!(now.contains(&in_use.name), "one in use was deleted");
        drop(ended);
    }

    /// Two Delegos that start at one moment both find what a third left (found by running these
    /// tests three times at once).
    #[test]
    fn q30_several_may_delete_what_was_left_behind_at_once() {
        let (ended, left) = left_behind(4);
        std::thread::scope(|threads| {
            let all: Vec<_> = (0..4)
                .map(|_| threads.spawn(|| remove_left_behind().map(|_| ())))
                .collect();
            for one in all {
                one.join()
                    .expect("no panic")
                    .expect("deleted by one of them");
            }
        });
        let now = readers().expect("listed");
        for (name, folder) in &left {
            assert!(!now.contains(name) && !folder.exists(), "{name}");
        }
        drop(ended);
    }

    #[test]
    fn q30_a_container_is_gone_with_its_folder_after_its_reading() {
        let container = Container::new().expect("a container");
        let name = container.name.clone();
        let folder = container.folder().expect("its folder");
        assert!(container.has_folder().expect("asked"));
        container.remove_folder().expect("removed");
        assert!(!container.has_folder().expect("asked"));
        for key in container.keys().expect("named") {
            assert!(exists(&key).expect("asked"));
        }
        container.remove_keys().expect("removed");
        assert!(!container.has_keys().expect("asked"));
        // Where Windows made neither, this code does not know what a reader could write.
        assert!(container.remove_folder().is_err());
        assert!(container.remove_keys().is_err());
        assert!(!folder.exists());
        drop(container);
        assert!(!readers().expect("listed").contains(&name));
        assert!(!folder.exists());
    }
}
