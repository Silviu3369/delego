//! Who runs a process, and which executable it is (security.md §6).

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSID, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
#[cfg(feature = "tray")]
use windows_sys::Win32::Security::{TOKEN_OWNER, TokenOwner};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::core::PWSTR;

/// Reads a NUL-terminated UTF-16 string.
///
/// # Safety
/// `text` must point to a NUL-terminated UTF-16 string that stays valid during the call.
#[allow(unsafe_code)]
pub(crate) unsafe fn wide_to_string(text: PWSTR) -> String {
    let mut len = 0;
    // SAFETY: the caller guarantees a NUL-terminated string, so every index up to the NUL is
    // inside it.
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` elements before the NUL were just read, so the slice is in bounds.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
}

/// The SID as text (`S-1-5-21-…`).
#[allow(unsafe_code)]
pub(crate) fn sid_to_string(sid: PSID) -> io::Result<String> {
    let mut text: PWSTR = null_mut();
    // SAFETY: every caller passes a valid SID that outlives the call: one inside a live
    // TOKEN_USER or TOKEN_OWNER buffer, or one LocalAlloc'ed by ConvertStringSidToSidW or made
    // by CreateAppContainerProfile and not freed yet; `text` is a valid out pointer that receives a LocalAlloc'ed string.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success `text` is a NUL-terminated string owned by us until LocalFree.
    let result = unsafe { wide_to_string(text) };
    // SAFETY: `text` was allocated by ConvertSidToStringSidW and is freed exactly once.
    unsafe { LocalFree(text.cast()) };
    Ok(result)
}

/// A SID as SDDL writes it, either `S-1-…` or a well-known alias such as `LA` (the local
/// administrator) or `NU` (network logon), in its canonical `S-1-…` form.
#[allow(unsafe_code)]
pub fn canonical_sid(text: &str) -> io::Result<String> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut sid: PSID = null_mut();
    // SAFETY: `wide` is NUL-terminated and outlives the call; `sid` receives a LocalAlloc'ed SID.
    if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = sid_to_string(sid);
    // SAFETY: allocated by ConvertStringSidToSidW, freed exactly once.
    unsafe { LocalFree(sid) };
    result
}

/// One class of information about the token of `process` (a handle with at least
/// PROCESS_QUERY_LIMITED_INFORMATION), in a buffer of u64 elements: 8-byte aligned, enough for
/// TOKEN_USER and TOKEN_OWNER.
#[allow(unsafe_code)]
fn token_information(process: HANDLE, class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut raw_token: HANDLE = null_mut();
    // SAFETY: `process` is a valid process handle for the duration of the call; `raw_token` is
    // a valid out pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw_token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so `raw_token` is a new handle that nothing else owns.
    let token = unsafe { OwnedHandle::from_raw_handle(raw_token) };
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the size, which is written to `needed`.
    unsafe { GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buffer` holds at least `needed` bytes and stays alive while it is written.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            class,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(buffer)
}

/// The user SID in the token of `process`.
#[allow(unsafe_code)]
fn token_user_sid(process: HANDLE) -> io::Result<String> {
    let buffer = token_information(process, TokenUser)?;
    // SAFETY: the buffer starts with a TOKEN_USER (aligned, see `token_information`), and its
    // SID pointer points inside the same buffer, which outlives the read.
    let user: TOKEN_USER = unsafe { *buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_to_string(user.User.Sid)
}

/// The SID that owns what this process creates without naming an owner: its token's default
/// owner. That is the user, except in an elevated administrator's token, where Windows makes it
/// the Administrators group (S-1-5-32-544) unless a local policy says otherwise. Only the
/// desktop's single-instance check needs it.
#[cfg(feature = "tray")]
#[allow(unsafe_code)]
pub fn current_default_owner_sid() -> io::Result<String> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing and is always valid.
    let process = unsafe { GetCurrentProcess() };
    let buffer = token_information(process, TokenOwner)?;
    // SAFETY: the buffer starts with a TOKEN_OWNER (aligned, see `token_information`), and its
    // SID pointer points inside the same buffer, which outlives the read.
    let owner: TOKEN_OWNER = unsafe { *buffer.as_ptr().cast::<TOKEN_OWNER>() };
    sid_to_string(owner.Owner)
}

/// The SID of the user this process runs as.
#[allow(unsafe_code)]
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing and is always valid.
    let process = unsafe { GetCurrentProcess() };
    token_user_sid(process)
}

#[allow(unsafe_code)]
fn open_for_query(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: OpenProcess takes plain values; it returns null on failure.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The SID of the user process `pid` runs as. Fails if the token cannot be read; callers treat
/// that as "not verified".
pub fn process_user_sid(pid: u32) -> io::Result<String> {
    let process = open_for_query(pid)?;
    token_user_sid(process.as_raw_handle())
}

/// The full path of the executable of process `pid`.
#[allow(unsafe_code)]
pub fn process_image_path(pid: u32) -> io::Result<PathBuf> {
    let process = open_for_query(pid)?;
    let mut buffer = vec![0u16; 32_768];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` has `size` UTF-16 units; `size` is updated to the length written.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..size as usize])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_runs_as_the_current_user_from_this_executable() {
        let sid = current_user_sid().expect("sid");
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        assert_eq!(process_user_sid(std::process::id()).expect("own sid"), sid);
        let image = process_image_path(std::process::id()).expect("image");
        let expected = std::env::current_exe().expect("exe");
        assert_eq!(
            image.canonicalize().expect("canonical"),
            expected.canonicalize().expect("canonical")
        );
    }

    #[test]
    fn sddl_aliases_and_sid_strings_become_canonical_sids() {
        assert_eq!(canonical_sid("NU").expect("alias"), "S-1-5-2");
        assert_eq!(canonical_sid("S-1-5-2").expect("sid"), "S-1-5-2");
        let own = current_user_sid().expect("sid");
        assert_eq!(canonical_sid(&own).expect("own"), own);
        assert!(canonical_sid("not a sid").is_err());
    }

    #[test]
    fn a_process_that_does_not_exist_is_an_error() {
        // Process ids are multiples of 4; an odd id never names a process.
        assert!(process_user_sid(7).is_err());
        assert!(process_image_path(7).is_err());
    }
}
