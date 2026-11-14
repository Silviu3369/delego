//! Windows Credential Manager, generic credentials (ADR-021 spike, M2 T2.1).
//!
//! Delego writes generic credentials that persist on this computer only
//! (`CRED_PERSIST_LOCAL_MACHINE`): visible to the same user's logon sessions here, never to
//! other users and never roamed to other computers. The secret is stored as UTF-16LE text, the
//! format the Windows "Add a generic credential" dialog and `cmdkey` use, so a key added by hand
//! in Windows is read the same way. Windows limits a credential to 2,560 bytes.

use std::io;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_ENTERPRISE, CRED_PERSIST_LOCAL_MACHINE,
    CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

/// The largest secret a generic credential holds, in bytes (UTF-16LE: half as many characters).
pub const MAX_CREDENTIAL_BYTES: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;

/// Where Windows keeps a credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Persistence {
    /// Only this logon session.
    Session,
    /// This computer, this user.
    LocalMachine,
    /// This user, roamed to other computers with a roaming profile (what `cmdkey` writes).
    Enterprise,
    Other(u32),
}

/// A credential as read: its text and where it is kept. The text is the secret: never log it.
pub struct StoredCredential {
    pub secret: String,
    pub persistence: Persistence,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Reads the generic credential `target`; `None` if there is none.
#[allow(unsafe_code)]
pub fn read_credential(target: &str) -> io::Result<Option<StoredCredential>> {
    let name = wide(target);
    let mut found: *mut CREDENTIALW = null_mut();
    // SAFETY: `name` is NUL-terminated and outlives the call; `found` receives a buffer that
    // Windows allocated and that is freed below with CredFree.
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
        // SAFETY: reads the calling thread's last error; no pointer involved.
        let error = unsafe { GetLastError() };
        return if error == ERROR_NOT_FOUND {
            Ok(None)
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        };
    }
    // SAFETY: on success `found` points to a valid CREDENTIALW until CredFree.
    let credential = unsafe { &*found };
    let size = credential.CredentialBlobSize as usize;
    let units: Vec<u16> = if size == 0 || credential.CredentialBlob.is_null() {
        Vec::new()
    } else {
        // SAFETY: the blob holds `size` bytes; it is read as bytes, so its alignment does not
        // matter, then paired into UTF-16 units.
        let bytes = unsafe { std::slice::from_raw_parts(credential.CredentialBlob, size) };
        let (pairs, _) = bytes.as_chunks::<2>();
        pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
    };
    let persistence = match credential.Persist {
        CRED_PERSIST_SESSION => Persistence::Session,
        CRED_PERSIST_LOCAL_MACHINE => Persistence::LocalMachine,
        CRED_PERSIST_ENTERPRISE => Persistence::Enterprise,
        other => Persistence::Other(other),
    };
    let odd = !size.is_multiple_of(2);
    // SAFETY: frees the buffer CredReadW allocated, exactly once; nothing points into it after.
    unsafe { CredFree(found.cast()) };
    if odd {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the credential is not UTF-16 text",
        ));
    }
    let secret = String::from_utf16(&units).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the credential is not UTF-16 text",
        )
    })?;
    Ok(Some(StoredCredential {
        secret,
        persistence,
    }))
}

/// Writes (or replaces) the generic credential `target`, kept on this computer only.
#[allow(unsafe_code)]
pub fn write_credential(target: &str, secret: &str) -> io::Result<()> {
    let mut blob: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
    if blob.len() > MAX_CREDENTIAL_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a credential holds at most {MAX_CREDENTIAL_BYTES} bytes"),
        ));
    }
    let mut name = wide(target);
    let mut user = wide("delego");
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: user.as_mut_ptr(),
        ..CREDENTIALW::default()
    };
    // SAFETY: every pointer in `credential` points into a buffer of this function that outlives
    // the call (`name`, `user`, `blob`), with the size given; Windows copies them.
    let ok = unsafe { CredWriteW(&credential, 0) };
    blob.fill(0);
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Deletes the generic credential `target`; `false` if there was none.
#[allow(unsafe_code)]
pub fn delete_credential(target: &str) -> io::Result<bool> {
    let name = wide(target);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        // SAFETY: reads the calling thread's last error.
        let error = unsafe { GetLastError() };
        return if error == ERROR_NOT_FOUND {
            Ok(false)
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        };
    }
    Ok(true)
}

// --- Confirmed changes (M5 T5.2, `ideas.md` I-11, ADR-021 as amended). ---
//
// Measured on 14 Nov 2026 (`docs/milestones/M5-spikes.md` §2): with changes made at the same time
// by several threads or processes, Windows Credential Manager loses or undoes about one change
// in 25,000 to 165,000 (a write that succeeded is never visible; a delete that succeeded leaves
// the credential), and a change can become visible only after up to about 70 ms. With one
// writer nothing was lost. Other programs can change credentials at any moment, so every
// change Delego makes is confirmed by reading it back.

/// The three operations a confirmed change runs on. Windows Credential Manager is
/// [`WindowsVault`]; a test gives one that loses or undoes changes.
pub trait Vault {
    fn write(&self, target: &str, secret: &str) -> io::Result<()>;
    /// Whether `target` now reads as `expected` (`None`: absent). Never hands the secret out.
    fn reads_as(&self, target: &str, expected: Option<&str>) -> io::Result<bool>;
    /// `false` if there was nothing to delete.
    fn delete(&self, target: &str) -> io::Result<bool>;
}

/// Windows Credential Manager, through this module's functions.
pub struct WindowsVault;

impl Vault for WindowsVault {
    fn write(&self, target: &str, secret: &str) -> io::Result<()> {
        write_credential(target, secret)
    }

    fn reads_as(&self, target: &str, expected: Option<&str>) -> io::Result<bool> {
        match (read_credential(target)?, expected) {
            (None, None) => Ok(true),
            (Some(stored), Some(expected)) => {
                let same = stored.secret == expected;
                // The copy read back is the secret: overwritten before it is dropped.
                let mut bytes = stored.secret.into_bytes();
                bytes.fill(0);
                Ok(same)
            }
            (Some(stored), None) => {
                let mut bytes = stored.secret.into_bytes();
                bytes.fill(0);
                Ok(false)
            }
            (None, Some(_)) => Ok(false),
        }
    }

    fn delete(&self, target: &str) -> io::Result<bool> {
        delete_credential(target)
    }
}

/// How a change is confirmed: it must read back as made `in_a_row` times in a row, read every
/// `poll`, within `within` of the change.
#[derive(Clone, Copy, Debug)]
pub struct Confirmation {
    pub within: Duration,
    pub poll: Duration,
    pub in_a_row: u32,
}

/// What Delego uses: about four times the slowest change seen to become visible (about 70 ms).
pub const CONFIRMATION: Confirmation = Confirmation {
    within: Duration::from_millis(250),
    poll: Duration::from_millis(10),
    in_a_row: 3,
};

/// The two tries a change gets: made, and if it does not read back, made once more.
const TRIES: u32 = 2;

/// Writes `secret` as `target` and confirms it.
///
/// Invariant: `Ok` only when the credential then reads back as `secret`, `in_a_row` times in a
/// row. A write that does not read back is made once more; still not, it is an error, so the
/// person is told the key was not stored. The error never contains the secret.
pub fn write_confirmed(
    vault: &dyn Vault,
    target: &str,
    secret: &str,
    how: &Confirmation,
) -> io::Result<()> {
    for _ in 0..TRIES {
        vault.write(target, secret)?;
        if settles(vault, target, Some(secret), how)? {
            return Ok(());
        }
    }
    Err(io::Error::other(
        "Windows did not keep it: it did not read back as written, even when written again; \
         nothing is in use, so try again",
    ))
}

/// Deletes `target` and confirms it is gone; `Ok(false)` if there was nothing to delete.
///
/// Invariant: `Ok` only when the credential then reads as absent, `in_a_row` times in a row. A
/// delete that leaves it is made once more; still there, it is an error, so the person is told
/// to delete it in Credential Manager.
pub fn delete_confirmed(vault: &dyn Vault, target: &str, how: &Confirmation) -> io::Result<bool> {
    let mut deleted = false;
    for _ in 0..TRIES {
        deleted |= vault.delete(target)?;
        if settles(vault, target, None, how)? {
            return Ok(deleted);
        }
    }
    Err(io::Error::other(
        "Windows still has it after it was deleted twice; delete it in Credential Manager",
    ))
}

/// Whether `target` reads as `expected` `how.in_a_row` times in a row within `how.within`.
fn settles(
    vault: &dyn Vault,
    target: &str,
    expected: Option<&str>,
    how: &Confirmation,
) -> io::Result<bool> {
    let deadline = Instant::now() + how.within;
    let mut in_a_row = 0;
    loop {
        if vault.reads_as(target, expected)? {
            in_a_row += 1;
            if in_a_row >= how.in_a_row {
                return Ok(true);
            }
        } else {
            in_a_row = 0;
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(how.poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    fn target(name: &str) -> String {
        format!("delego/test/{name}-{}", std::process::id())
    }

    /// Found on 2 and 6 Nov 2026: while other credentials of the same user are being written, a
    /// read can return the state from just before a completed write of this one (the old value,
    /// or nothing after a first write) for 10 to 100 ms; the new value then stays (about one run
    /// in 60 of these tests when they ran in parallel; never a lost write). On 14 Nov 2026 (M4
    /// T4.8) more was seen with several threads or processes writing and deleting at once:
    /// deletes that had succeeded undone, and one process's credentials missing for 25 s
    /// (`ideas.md` I-11). The tests that check
    /// what a sequence of calls reads therefore run one at a time; the rotation test below
    /// covers concurrent access itself.
    fn one_at_a_time() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Deletes the test credential even when the test fails half-way.
    struct Cleanup<'a>(&'a str);

    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = delete_credential(self.0);
        }
    }

    #[test]
    fn a_credential_round_trips_on_this_computer_only() {
        let _serial = one_at_a_time();
        let name = target("round-trip");
        let _cleanup = Cleanup(&name);
        let _ = delete_credential(&name);
        assert!(read_credential(&name).expect("read").is_none());
        write_credential(&name, "sk-test-ăîș-🔑").expect("write");
        let stored = read_credential(&name).expect("read").expect("present");
        assert_eq!(stored.secret, "sk-test-ăîș-🔑");
        assert_eq!(stored.persistence, Persistence::LocalMachine);
        write_credential(&name, "rotated").expect("replace");
        assert_eq!(
            read_credential(&name)
                .expect("read")
                .expect("present")
                .secret,
            "rotated"
        );
        assert!(delete_credential(&name).expect("delete"));
        assert!(!delete_credential(&name).expect("delete again"));
        assert!(read_credential(&name).expect("read").is_none());
    }

    /// Found by this spike: while a credential is being replaced, a concurrent read can find
    /// it missing for a moment. It never returns a mix of the old and the new value.
    #[test]
    fn concurrent_readers_see_whole_values_or_briefly_nothing_while_it_is_rotated() {
        let _serial = one_at_a_time();
        let name = target("concurrent");
        let _cleanup = Cleanup(&name);
        let values = ["first-value-aaaaaaaa", "second-value-bbbbbbbbbbbbbbbb"];
        write_credential(&name, values[0]).expect("write");
        let readers: Vec<_> = (0..4)
            .map(|_| {
                let name = name.clone();
                std::thread::spawn(move || {
                    let (mut whole, mut missing) = (0, 0);
                    for _ in 0..200 {
                        match read_credential(&name).expect("read") {
                            Some(seen) => {
                                assert!(values.contains(&seen.secret.as_str()), "a torn value");
                                whole += 1;
                            }
                            None => missing += 1,
                        }
                    }
                    (whole, missing)
                })
            })
            .collect();
        for round in 0..200 {
            write_credential(&name, values[round % 2]).expect("rotate");
        }
        let (mut whole, mut missing) = (0, 0);
        for reader in readers {
            let (w, m) = reader.join().expect("reader");
            whole += w;
            missing += m;
        }
        println!("credential reads during rotation: {whole} whole, {missing} missing");
        assert!(whole > 0);
        delete_credential(&name).expect("clean up");
    }

    #[test]
    fn the_windows_size_limit_holds() {
        let _serial = one_at_a_time();
        let name = target("size");
        let _cleanup = Cleanup(&name);
        let largest = "k".repeat(MAX_CREDENTIAL_BYTES / 2);
        write_credential(&name, &largest).expect("the largest credential fits");
        assert_eq!(
            read_credential(&name)
                .expect("read")
                .expect("present")
                .secret,
            largest
        );
        let too_large = "k".repeat(MAX_CREDENTIAL_BYTES / 2 + 1);
        assert!(write_credential(&name, &too_large).is_err());
        delete_credential(&name).expect("clean up");
    }

    // --- M5 T5.2 (ideas.md I-11, ADR-021 as amended): changes confirmed by reading back. ---

    /// A vault that misbehaves as Windows was seen to under concurrent changes (M5-spikes.md
    /// §2), counted in calls rather than time so the tests are exact: the first `lose_writes`
    /// writes are lost; the first `undo_deletes` deletes succeed but the credential stays; after
    /// each change, the first `stale_reads` reads still show the state before it.
    #[derive(Default)]
    struct Flaky {
        value: Mutex<Option<String>>,
        before: Mutex<Option<String>>,
        lose_writes: Mutex<u32>,
        undo_deletes: Mutex<u32>,
        stale_reads: u32,
        stale_left: Mutex<u32>,
        writes: Mutex<u32>,
        deletes: Mutex<u32>,
    }

    impl Flaky {
        fn with(value: Option<&str>) -> Flaky {
            Flaky {
                value: Mutex::new(value.map(str::to_string)),
                ..Flaky::default()
            }
        }
        fn count(cell: &Mutex<u32>) -> u32 {
            *cell.lock().expect("count")
        }
        fn take(cell: &Mutex<u32>) -> bool {
            let mut left = cell.lock().expect("left");
            if *left > 0 {
                *left -= 1;
                true
            } else {
                false
            }
        }
        fn changed(&self, before: Option<String>) {
            *self.before.lock().expect("before") = before;
            *self.stale_left.lock().expect("stale") = self.stale_reads;
        }
    }

    impl Vault for Flaky {
        fn write(&self, _target: &str, secret: &str) -> io::Result<()> {
            *self.writes.lock().expect("writes") += 1;
            let before = self.value.lock().expect("value").clone();
            if !Flaky::take(&self.lose_writes) {
                *self.value.lock().expect("value") = Some(secret.to_string());
            }
            self.changed(before);
            Ok(())
        }
        fn reads_as(&self, _target: &str, expected: Option<&str>) -> io::Result<bool> {
            let seen = if Flaky::take(&self.stale_left) {
                self.before.lock().expect("before").clone()
            } else {
                self.value.lock().expect("value").clone()
            };
            Ok(seen.as_deref() == expected)
        }
        fn delete(&self, _target: &str) -> io::Result<bool> {
            *self.deletes.lock().expect("deletes") += 1;
            let before = self.value.lock().expect("value").clone();
            if !Flaky::take(&self.undo_deletes) {
                *self.value.lock().expect("value") = None;
            }
            self.changed(before.clone());
            Ok(before.is_some())
        }
    }

    /// Fast enough for tests, long enough for every scripted stale read.
    const QUICK: Confirmation = Confirmation {
        within: Duration::from_millis(500),
        poll: Duration::from_millis(1),
        in_a_row: 3,
    };

    #[test]
    fn a_write_windows_keeps_is_confirmed_with_one_write_even_if_shown_late() {
        let vault = Flaky {
            stale_reads: 20,
            ..Flaky::with(Some("old"))
        };
        write_confirmed(&vault, "t", "new", &QUICK).expect("confirmed");
        assert_eq!(Flaky::count(&vault.writes), 1);
        assert_eq!(vault.value.lock().expect("value").as_deref(), Some("new"));
    }

    #[test]
    fn a_lost_write_is_written_again_and_then_confirmed() {
        let vault = Flaky {
            lose_writes: Mutex::new(1),
            ..Flaky::with(None)
        };
        write_confirmed(&vault, "t", "new", &QUICK).expect("confirmed");
        assert_eq!(Flaky::count(&vault.writes), 2);
    }

    #[test]
    fn a_write_windows_never_keeps_is_an_error_after_two_tries() {
        let vault = Flaky {
            lose_writes: Mutex::new(u32::MAX),
            ..Flaky::with(Some("old"))
        };
        let error = write_confirmed(&vault, "t", "new", &QUICK).expect_err("not kept");
        assert!(error.to_string().contains("did not keep"), "{error}");
        assert!(
            !error.to_string().contains("new"),
            "never the secret: {error}"
        );
        assert_eq!(Flaky::count(&vault.writes), 2);
    }

    #[test]
    fn a_value_must_read_back_several_times_in_a_row() {
        // The first two reads after the write still show the old value; only the three good
        // reads in a row after them confirm it, with no second write.
        let vault = Flaky {
            stale_reads: 2,
            ..Flaky::with(Some("old"))
        };
        write_confirmed(&vault, "t", "new", &QUICK).expect("confirmed");
        assert_eq!(Flaky::count(&vault.writes), 1);
    }

    #[test]
    fn a_delete_is_confirmed_absent_and_an_undone_one_is_done_again() {
        let kept = Flaky::with(Some("token"));
        assert!(delete_confirmed(&kept, "t", &QUICK).expect("deleted"));
        assert_eq!(Flaky::count(&kept.deletes), 1);

        let undone = Flaky {
            undo_deletes: Mutex::new(1),
            ..Flaky::with(Some("token"))
        };
        assert!(delete_confirmed(&undone, "t", &QUICK).expect("deleted"));
        assert_eq!(Flaky::count(&undone.deletes), 2);
        assert!(undone.value.lock().expect("value").is_none());

        let absent = Flaky::with(None);
        assert!(!delete_confirmed(&absent, "t", &QUICK).expect("nothing to delete"));
    }

    #[test]
    fn a_delete_windows_never_keeps_is_an_error_after_two_tries() {
        let vault = Flaky {
            undo_deletes: Mutex::new(u32::MAX),
            ..Flaky::with(Some("token"))
        };
        let error = delete_confirmed(&vault, "t", &QUICK).expect_err("still there");
        assert!(error.to_string().contains("still has"), "{error}");
        assert_eq!(Flaky::count(&vault.deletes), 2);
    }

    #[test]
    fn confirmed_changes_round_trip_in_credential_manager() {
        let _serial = one_at_a_time();
        let name = target("confirmed");
        let _cleanup = Cleanup(&name);
        let _ = delete_credential(&name);
        write_confirmed(&WindowsVault, &name, "confirmed-value-1", &CONFIRMATION).expect("write");
        assert!(
            WindowsVault
                .reads_as(&name, Some("confirmed-value-1"))
                .expect("read")
        );
        write_confirmed(&WindowsVault, &name, "confirmed-value-2", &CONFIRMATION).expect("replace");
        assert!(delete_confirmed(&WindowsVault, &name, &CONFIRMATION).expect("delete"));
        assert!(!delete_confirmed(&WindowsVault, &name, &CONFIRMATION).expect("delete again"));
        assert!(WindowsVault.reads_as(&name, None).expect("read"));
    }
}
