//! DPAPI (`CryptProtectData`): encryption bound to the current user on this computer
//! (ADR-021 spike, opaque provider state at rest, M2 T2.1).
//!
//! Never with `CRYPTPROTECT_LOCAL_MACHINE`, which would let any user of the computer decrypt.
//! The optional entropy binds a blob to its purpose: a blob made for one purpose does not
//! decrypt for another. DPAPI adds a keyed integrity check over the encrypted data: a changed
//! blob either fails to decrypt or, when the change is in a header field DPAPI does not use
//! (found in T2.1: its provider id), yields the original data. It never yields other data.

use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        // DPAPI only reads input blobs; the cast to `*mut` is what the structure requires.
        pbData: data.as_ptr().cast_mut(),
    }
}

/// Copies an output blob and frees it.
///
/// # Safety
/// `output` must have been filled by a successful DPAPI call, so that `pbData` points to
/// `cbData` bytes allocated with LocalAlloc.
#[allow(unsafe_code)]
unsafe fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let bytes = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: guaranteed by the caller: `cbData` bytes at `pbData`.
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    // SAFETY: the buffer was allocated by DPAPI with LocalAlloc and is freed exactly once.
    unsafe { LocalFree(output.pbData.cast()) };
    bytes
}

/// Encrypts `data` for the current user on this computer, bound to `purpose`.
#[allow(unsafe_code)]
pub fn protect(data: &[u8], purpose: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(data);
    let entropy = blob(purpose);
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` and `entropy` point to live slices of the given sizes; no description,
    // no prompt; `output` receives a LocalAlloc'ed buffer taken below.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so `output` is a DPAPI-allocated buffer.
    Ok(unsafe { take(output) })
}

/// Decrypts a blob made by [`protect`] for the same purpose, user and computer.
#[allow(unsafe_code)]
pub fn unprotect(sealed: &[u8], purpose: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(sealed);
    let entropy = blob(purpose);
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`; the description out pointer is not requested.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so `output` is a DPAPI-allocated buffer.
    Ok(unsafe { take(output) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_round_trips_and_is_not_stored_in_clear() {
        let secret = b"reasoning item: opaque provider state";
        let sealed = protect(secret, b"delego.provider-state.v1").expect("protect");
        assert!(!sealed.windows(secret.len()).any(|w| w == secret));
        assert_eq!(
            unprotect(&sealed, b"delego.provider-state.v1").expect("unprotect"),
            secret
        );
    }

    #[test]
    fn another_purpose_does_not_decrypt() {
        let sealed = protect(b"state", b"delego.provider-state.v1").expect("protect");
        assert!(unprotect(&sealed, b"delego.credential.v1").is_err());
        assert!(unprotect(&[], b"delego.provider-state.v1").is_err());
    }

    #[test]
    fn a_change_anywhere_in_a_blob_never_yields_other_data() {
        let plain = b"opaque provider state";
        let sealed = protect(plain, b"p").expect("protect");
        let mut refused = 0;
        for position in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[position] ^= 0x01;
            match unprotect(&changed, b"p") {
                Err(_) => refused += 1,
                Ok(opened) => assert_eq!(opened, plain, "byte {position} changed the data"),
            }
        }
        assert!(
            refused > sealed.len() / 2,
            "most changes are refused: {refused}/{}",
            sealed.len()
        );
        let last = sealed.len() - 1;
        let mut signature = sealed;
        signature[last] ^= 0x01;
        assert!(
            unprotect(&signature, b"p").is_err(),
            "a changed signature is refused"
        );
    }

    #[test]
    fn large_blobs_work() {
        let large = vec![0x5au8; 1 << 20];
        let sealed = protect(&large, b"p").expect("protect");
        assert_eq!(unprotect(&sealed, b"p").expect("unprotect"), large);
    }
}
