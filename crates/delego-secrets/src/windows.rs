//! The Windows backend (ADR-021): generic credentials in Windows Credential Manager.

use crate::{CredentialError, CredentialRef, CredentialStore, Secret};
use std::time::Duration;

/// How often a "not found" is retried, and how long apart: a read during a replacement can find
/// the credential missing for a moment (measured in the ADR-021 spike). About 250 ms in all,
/// since a change was seen to become visible only after up to about 70 ms while others were
/// changing credentials (M5 T5.2, `docs/milestones/M5-spikes.md` §2).
const ATTEMPTS: u32 = 13;
const PAUSE: Duration = Duration::from_millis(20);

/// Resolves references in Windows Credential Manager, as the current user.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsCredentials;

impl CredentialStore for WindowsCredentials {
    fn resolve(&self, reference: &CredentialRef) -> Result<Secret, CredentialError> {
        for attempt in 1..=ATTEMPTS {
            match delego_win::credentials::read_credential(reference.name()) {
                Ok(Some(stored)) => return Ok(Secret::new(stored.secret)),
                Ok(None) if attempt < ATTEMPTS => std::thread::sleep(PAUSE),
                Ok(None) => return Err(CredentialError::NotFound),
                // The OS error never contains the secret.
                Err(error) => return Err(CredentialError::Unavailable(error.to_string())),
            }
        }
        Err(CredentialError::NotFound)
    }

    /// Deleted only if it then reads as absent (M5 T5.2, `ideas.md` I-11): an account's removal
    /// says its token is deleted only when it is gone.
    fn delete(&self, reference: &CredentialRef) -> Result<bool, CredentialError> {
        use delego_win::credentials::{CONFIRMATION, WindowsVault, delete_confirmed};
        // The OS error never contains the secret.
        delete_confirmed(&WindowsVault, reference.name(), &CONFIRMATION)
            .map_err(|error| CredentialError::Unavailable(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_win::credentials::{delete_credential, write_credential};
    use std::sync::{Mutex, MutexGuard};

    /// While another credential is written, a read can briefly return the state from before a
    /// completed write (ADR-021 spike results): these tests write, so they run one at a time.
    fn one_at_a_time() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn a_stored_credential_resolves_and_a_missing_one_is_not_found() {
        let _serial = one_at_a_time();
        let name = format!("delego/test/secrets-{}", std::process::id());
        write_credential(&name, "test-key-123").expect("write");
        let secret = WindowsCredentials
            .resolve(&CredentialRef::new(&name))
            .expect("resolve");
        assert_eq!(secret.expose(), "test-key-123");
        delete_credential(&name).expect("delete");
        assert_eq!(
            WindowsCredentials.resolve(&CredentialRef::new(&name)).err(),
            Some(CredentialError::NotFound)
        );
    }

    #[test]
    fn a_deleted_credential_is_gone_and_deleting_a_missing_one_says_so() {
        let _serial = one_at_a_time();
        let name = format!("delego/test/secrets-delete-{}", std::process::id());
        write_credential(&name, "test-key-456").expect("write");
        let reference = CredentialRef::new(&name);
        assert_eq!(WindowsCredentials.delete(&reference), Ok(true));
        assert_eq!(
            WindowsCredentials.resolve(&reference).err(),
            Some(CredentialError::NotFound)
        );
        assert_eq!(WindowsCredentials.delete(&reference), Ok(false));
    }

    #[test]
    fn resolving_during_a_replacement_waits_instead_of_failing() {
        let _serial = one_at_a_time();
        let name = format!("delego/test/secrets-rotation-{}", std::process::id());
        write_credential(&name, "old").expect("write");
        let writer = {
            let name = name.clone();
            std::thread::spawn(move || {
                for round in 0..200 {
                    write_credential(&name, if round % 2 == 0 { "new" } else { "old" })
                        .expect("rotate");
                }
            })
        };
        for _ in 0..200 {
            let secret = WindowsCredentials
                .resolve(&CredentialRef::new(&name))
                .expect("found despite the rotation");
            assert!(matches!(secret.expose(), "old" | "new"));
        }
        writer.join().expect("writer");
        delete_credential(&name).expect("delete");
    }
}
