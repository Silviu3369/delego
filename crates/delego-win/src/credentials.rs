//! Windows Credential Manager, generic credentials (ADR-021 spike, M2 T2.1).
//!
//! Delego writes generic credentials that persist on this computer only
//! (`CRED_PERSIST_LOCAL_MACHINE`): visible to the same user's logon sessions here, never to
//! other users and never roamed to other computers. The secret is stored as UTF-16LE text, the
//! format the Windows "Add a generic credential" dialog and `cmdkey` use, so a key added by hand
//! in Windows is read the same way. Windows limits a credential to 2,560 bytes.

use std::io;
use std::ptr::null_mut;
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
}
