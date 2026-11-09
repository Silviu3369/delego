//! The desktop shell's prompt for a provider's key (M3 T3.8): the Windows credential prompt
//! (`CredUIPromptForWindowsCredentialsW` with `CREDUIWIN_GENERIC`), outside the WebView, modal
//! to the shell's window. Microsoft: the function "does not save credentials"; the shell stores
//! the key itself with [`crate::credentials::write_credential`].
//!
//! Only the desktop enables this module (cargo feature `dialogs`).
//!
//! Invariants:
//! - The key leaves this module only inside a [`PromptedKey`], whose memory is overwritten with
//!   zeros when it is dropped.
//! - The prompt's output buffer is overwritten with zeros and then freed with `CoTaskMemFree`,
//!   as Microsoft documents, on every path; so are the user name and domain the prompt returns,
//!   which Delego does not use.
//! - Cancel gives `Ok(None)`; every failure is an error, and no key comes out.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_CANCELLED, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, GetLastError, HWND,
};
use windows_sys::Win32::Security::Credentials::{
    CREDUI_INFOW, CREDUIWIN_GENERIC, CredUIPromptForWindowsCredentialsW,
    CredUnPackAuthenticationBufferW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;

/// The longest key: Credential Manager holds at most 2,560 bytes, 1,280 UTF-16 units.
pub const MAX_KEY_UNITS: usize = 1280;
/// Room for the user name and domain the prompt returns (CREDUI_MAX_USERNAME_LENGTH and
/// CREDUI_MAX_DOMAIN_TARGET_LENGTH, plus the terminating NUL).
const USER_UNITS: usize = 514;
const DOMAIN_UNITS: usize = 338;

/// A key the person typed in the prompt, as UTF-16. Its memory is zeroed when it is dropped.
pub struct PromptedKey {
    units: Vec<u16>,
}

impl PromptedKey {
    /// The key's UTF-16 units: read, never log or show them.
    pub fn units(&self) -> &[u16] {
        &self.units
    }
}

impl Drop for PromptedKey {
    fn drop(&mut self) {
        zero_units(&mut self.units);
    }
}

/// Overwrites `units` with zeros through volatile writes, which the compiler may not remove
/// (what `SecureZeroMemory` guarantees in C).
#[allow(unsafe_code)]
fn zero_units(units: &mut [u16]) {
    for unit in units.iter_mut() {
        // SAFETY: `unit` is a valid, aligned, exclusive reference into the slice.
        unsafe { std::ptr::write_volatile(unit, 0) };
    }
}

/// Overwrites `size` bytes at `buffer` with zeros through volatile writes, then frees it with
/// `CoTaskMemFree`.
///
/// # Safety
/// `buffer` must be the output buffer of `CredUIPromptForWindowsCredentialsW`, `size` bytes
/// long, not yet freed, and not used after this call.
#[allow(unsafe_code)]
unsafe fn clear_and_free(buffer: *mut c_void, size: u32) {
    let bytes = buffer.cast::<u8>();
    for offset in 0..size as usize {
        // SAFETY: the caller guarantees `size` writable bytes at `buffer`.
        unsafe { std::ptr::write_volatile(bytes.add(offset), 0) };
    }
    // SAFETY: the caller guarantees the buffer came from the prompt (COM task memory) and is
    // freed exactly once, here.
    unsafe { CoTaskMemFree(buffer.cast_const()) };
}

/// UTF-16 with a terminating NUL; a NUL inside the text would cut it short, so it is refused.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the text of the prompt contains NUL",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

/// The password the prompt packed into `buffer`, unpacked into buffers of this function; the
/// user name and domain are zeroed and dropped.
#[allow(unsafe_code)]
fn unpack(buffer: *mut c_void, size: u32) -> io::Result<PromptedKey> {
    let mut user = vec![0u16; USER_UNITS];
    let mut domain = vec![0u16; DOMAIN_UNITS];
    let mut password = vec![0u16; MAX_KEY_UNITS + 1];
    let mut user_len = USER_UNITS as u32;
    let mut domain_len = DOMAIN_UNITS as u32;
    let mut password_len = (MAX_KEY_UNITS + 1) as u32;
    // SAFETY: `buffer` is the prompt's output of `size` bytes, alive until the caller frees it;
    // each output buffer is ours, of the length given in characters; flags 0: the buffer of a
    // generic credential needs no decryption.
    let ok = unsafe {
        CredUnPackAuthenticationBufferW(
            0,
            buffer.cast_const(),
            size,
            user.as_mut_ptr(),
            &mut user_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            password.as_mut_ptr(),
            &mut password_len,
        )
    };
    // SAFETY: reads the calling thread's last error; no pointer involved.
    let error = if ok == 0 {
        unsafe { GetLastError() }
    } else {
        0
    };
    zero_units(&mut user);
    zero_units(&mut domain);
    if ok == 0 {
        zero_units(&mut password);
        return Err(if error == ERROR_INSUFFICIENT_BUFFER {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "the key is longer than a credential can hold ({MAX_KEY_UNITS} characters)"
                ),
            )
        } else {
            io::Error::from_raw_os_error(error as i32)
        });
    }
    let end = password
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(password.len());
    // Shortening keeps the buffer: what lies past `end` is the NUL and the zeros it started with.
    password.truncate(end);
    Ok(PromptedKey { units: password })
}

/// Shows the Windows credential prompt, modal to `owner` (a window handle as an integer; 0 for
/// none), with `caption` and `message`, and waits. Returns the password the person typed, or
/// `None` when they cancelled. The user name box is not used.
#[allow(unsafe_code)]
pub fn prompt_for_key(
    owner: isize,
    caption: &str,
    message: &str,
) -> io::Result<Option<PromptedKey>> {
    let caption = wide(caption)?;
    let message = wide(message)?;
    let info = CREDUI_INFOW {
        cbSize: std::mem::size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner as HWND,
        pszMessageText: message.as_ptr(),
        pszCaptionText: caption.as_ptr(),
        hbmBanner: null_mut(),
    };
    let mut package: u32 = 0;
    let mut out: *mut c_void = null_mut();
    let mut out_size: u32 = 0;
    // SAFETY: `info` and the texts it points to live until the call returns, which is when the
    // prompt has closed; no input credential (null, 0); `out` and `out_size` receive the output
    // buffer, which is cleared and freed below; the Save box is not used (null).
    let result = unsafe {
        CredUIPromptForWindowsCredentialsW(
            &info,
            0,
            &mut package,
            null(),
            0,
            &mut out,
            &mut out_size,
            null_mut(),
            CREDUIWIN_GENERIC,
        )
    };
    if result == ERROR_CANCELLED {
        return Ok(None);
    }
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    if out.is_null() {
        return Err(io::Error::other("the prompt returned no credential"));
    }
    let unpacked = unpack(out, out_size);
    // SAFETY: `out` is the prompt's output buffer of `out_size` bytes, freed exactly once here
    // and not used after.
    unsafe { clear_and_free(out, out_size) };
    unpacked.map(Some)
}
