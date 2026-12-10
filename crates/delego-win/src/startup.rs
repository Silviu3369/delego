//! Starting with Windows (M7 T7.12): one value in the person's own Run key,
//! `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run` (learn.microsoft.com, "Run
//! and RunOnce Registry Keys"), so routines fire after a restart. Off unless the person turns it
//! on in Settings; the value is the only record of the choice.
//!
//! Only `HKEY_CURRENT_USER`: nothing for other users and no administrator rights. The key's path
//! is a parameter so the tests write under a key of their own, never the person's Run key.

use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};

/// The person's Run key, under `HKEY_CURRENT_USER`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The longest command read back, in UTF-16 units: a command line's limit (32,767).
const MAX_COMMAND_UNITS: usize = 32_768;

/// UTF-16 with a terminating NUL; a NUL inside the text would cut it short, so it is refused.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a registry name or command contains NUL",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

fn registry_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

/// An open registry key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegCreateKeyExW and is closed only here.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

/// The command of value `name` under `HKEY_CURRENT_USER\<key>`; `None` when the key or the value
/// does not exist.
#[allow(unsafe_code)]
pub fn read_run_value(key: &str, name: &str) -> io::Result<Option<String>> {
    let (key, name) = (wide(key)?, wide(name)?);
    let mut buffer = vec![0u16; 1024];
    loop {
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: `key` and `name` are NUL-terminated and outlive the call; `buffer` has `size`
        // bytes, and `size` is updated to the bytes written (or needed); RRF_RT_REG_SZ reads only
        // a string value, which Windows ends with a NUL.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match read {
            ERROR_SUCCESS => {
                let units = (size as usize / 2).min(buffer.len());
                let text = &buffer[..units];
                let end = text
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(text.len());
                return Ok(Some(String::from_utf16_lossy(&text[..end])));
            }
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA if buffer.len() < MAX_COMMAND_UNITS => {
                let needed = (size as usize).div_ceil(2) + 1;
                buffer = vec![0u16; needed.min(MAX_COMMAND_UNITS)];
            }
            code => return Err(registry_error(code)),
        }
    }
}

/// Sets value `name` under `HKEY_CURRENT_USER\<key>` to `command`, creating the key if needed.
#[allow(unsafe_code)]
pub fn write_run_value(key: &str, name: &str, command: &str) -> io::Result<()> {
    let (path, name, data) = (wide(key)?, wide(name)?, wide(command)?);
    let mut opened: HKEY = null_mut();
    // SAFETY: `path` is NUL-terminated and outlives the call; no class, no security attributes
    // (the key's inherited ones), no disposition asked; `opened` receives the key on success.
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut opened,
            null_mut(),
        )
    };
    if created != ERROR_SUCCESS {
        return Err(registry_error(created));
    }
    let opened = Key(opened);
    let bytes = u32::try_from(data.len() * 2)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the command is too long"))?;
    // SAFETY: the key is open with KEY_SET_VALUE; `name` is NUL-terminated; `data` holds `bytes`
    // bytes of a NUL-terminated UTF-16 string, as REG_SZ requires; both outlive the call.
    let set = unsafe {
        RegSetValueExW(
            opened.0,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            bytes,
        )
    };
    if set != ERROR_SUCCESS {
        return Err(registry_error(set));
    }
    Ok(())
}

/// Deletes value `name` under `HKEY_CURRENT_USER\<key>`; a value or key that does not exist is
/// already deleted.
#[allow(unsafe_code)]
pub fn delete_run_value(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key)?, wide(name)?);
    // SAFETY: `key` and `name` are NUL-terminated and outlive the call.
    let deleted = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    match deleted {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        code => Err(registry_error(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    /// Removes the tests' own key, which holds no subkey.
    #[allow(unsafe_code)]
    fn remove_key(key: &str) {
        let path = wide(key).expect("wide");
        // SAFETY: `path` is NUL-terminated and outlives the call.
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr());
        }
    }

    #[test]
    fn t712_a_run_value_is_written_read_and_deleted_under_the_tests_own_key() {
        let key = format!(r"Software\Delego-test-t712-{}", std::process::id());
        remove_key(&key);
        assert_eq!(read_run_value(&key, "Delego").expect("no key"), None);
        let command = r#""C:\Program Files\Delego\delego-desktop.exe" --data-dir "C:\Users\x y\Delego" --in-tray"#;
        write_run_value(&key, "Delego", command).expect("written");
        assert_eq!(
            read_run_value(&key, "Delego").expect("read"),
            Some(command.to_string())
        );
        assert_eq!(read_run_value(&key, "Other").expect("no value"), None);
        let long = format!("\"C:\\{}\\delego-desktop.exe\"", "d".repeat(3000));
        write_run_value(&key, "Delego", &long).expect("a long one");
        assert_eq!(read_run_value(&key, "Delego").expect("read"), Some(long));
        delete_run_value(&key, "Delego").expect("deleted");
        assert_eq!(read_run_value(&key, "Delego").expect("gone"), None);
        delete_run_value(&key, "Delego").expect("deleting again is fine");
        assert!(write_run_value(&key, "Delego", "a\0b").is_err());
        remove_key(&key);
    }
}
