//! The named pipe between Core and its clients (security.md §6).
//!
//! The server end is created with an explicit security descriptor: an explicit deny for the
//! NETWORK SID and full access for the current user's SID, nothing else, not inherited. Without
//! one, Windows grants read access to Everyone and the anonymous account. Remote clients are
//! rejected, and the first instance claims the name, so a squatter that created it first makes
//! creation fail instead of silently sharing it.

use crate::identity::{current_user_sid, wide_to_string};
use std::io;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::ptr::null_mut;
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{LocalFree, WIN32_ERROR};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::core::PWSTR;

/// The DACL of the pipe: deny NETWORK, allow the user. `P`: not inherited from anywhere.
fn pipe_sddl(user_sid: &str) -> String {
    format!("D:P(D;;GA;;;NU)(A;;GA;;;{user_sid})")
}

/// Creates one server instance of pipe `name` (`\\.\pipe\…`). With `first_instance`, creation
/// fails if any process already created the name.
#[allow(unsafe_code)]
pub fn create_pipe_server(name: &str, first_instance: bool) -> io::Result<NamedPipeServer> {
    let sddl: Vec<u16> = pipe_sddl(&current_user_sid()?)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `sddl` is NUL-terminated and outlives the call; `descriptor` is a valid out
    // pointer that receives a LocalAlloc'ed descriptor.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first_instance)
        .reject_remote_clients(true);
    // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES whose descriptor stays allocated
    // until after the call; Tokio passes the pointer to CreateNamedPipeW, which copies it.
    let result = unsafe {
        options.create_with_security_attributes_raw(
            name,
            (&mut attributes as *mut SECURITY_ATTRIBUTES).cast(),
        )
    };
    // SAFETY: `descriptor` was allocated by the conversion above and is freed exactly once.
    unsafe { LocalFree(descriptor) };
    result
}

#[allow(unsafe_code)]
fn pipe_process_id(
    handle: RawHandle,
    query: unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32,
) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: `handle` is a live pipe handle borrowed from its owner for this call; `pid` is a
    // valid out pointer.
    if unsafe { query(handle, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// The process id of the client connected to this server instance.
pub fn pipe_client_process_id(server: &NamedPipeServer) -> io::Result<u32> {
    pipe_process_id(server.as_raw_handle(), GetNamedPipeClientProcessId)
}

/// The process id of the server this client is connected to.
pub fn pipe_server_process_id(client: &NamedPipeClient) -> io::Result<u32> {
    pipe_process_id(client.as_raw_handle(), GetNamedPipeServerProcessId)
}

/// The DACL of the pipe behind `client`, as SDDL, for checking what Windows actually applied.
#[allow(unsafe_code)]
pub fn pipe_dacl_sddl(client: &NamedPipeClient) -> io::Result<String> {
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the client handle is live and was opened for reading, which includes READ_CONTROL;
    // only the descriptor out pointer is requested, the others are null as allowed.
    let status: WIN32_ERROR = unsafe {
        GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let mut text: PWSTR = null_mut();
    // SAFETY: `descriptor` is valid (allocated by GetSecurityInfo); `text` receives a
    // LocalAlloc'ed string; the length out pointer may be null.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            null_mut(),
        )
    };
    let result = if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: on success `text` is a NUL-terminated string owned by us until LocalFree.
        let sddl = unsafe { wide_to_string(text) };
        // SAFETY: allocated by the conversion, freed exactly once.
        unsafe { LocalFree(text.cast()) };
        Ok(sddl)
    };
    // SAFETY: allocated by GetSecurityInfo, freed exactly once.
    unsafe { LocalFree(descriptor) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_denies_the_network_and_allows_only_the_user() {
        assert_eq!(
            pipe_sddl("S-1-5-21-1-2-3-1001"),
            "D:P(D;;GA;;;NU)(A;;GA;;;S-1-5-21-1-2-3-1001)"
        );
    }
}
