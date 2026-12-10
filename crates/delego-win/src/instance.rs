//! One desktop per data folder (M7 T7.12). Closing the window can leave Delego in the tray, and
//! Windows can start it at sign-in, so the person may start it again while it runs: the second
//! desktop then brings the first one's window forward and ends, and no second tray icon or
//! second set of notifications appears.
//!
//! A named event in the person's own Windows session (`Local\`) does it: the first desktop
//! creates it and waits on it; a second one finds it, signals it and ends. The event is created
//! with no security attributes, so its access is the default of this user's token.
//!
//! The invariant: a desktop ends in favour of another only when the event it found was made by
//! this person at Medium integrity or above: its owner is this user or the owner this desktop's
//! own token gives what it creates, and its label is at least Medium. An elevated
//! administrator's token makes the Administrators group that owner (CI run 48635223076); only
//! an elevated administrator can make an object it owns, and a desktop that does not run
//! elevated does not count such an event.
//! Any program may create names in the session's namespace, a sandboxed one at Low integrity
//! included; its event would otherwise keep Delego's window from ever opening on that folder.
//! An event made by anything else is refused, and the desktop runs alone. A program of the same
//! person at Medium integrity can still signal the event (bringing the window forward) or make
//! it first; it could stop a desktop anyway, and same-user code is out of scope (security.md §1).

use crate::identity::{canonical_sid, current_default_owner_sid, current_user_sid, wide_to_string};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows_sys::core::PWSTR;

/// Whether this desktop is the first on its data folder.
pub enum Instance {
    /// The first: it keeps the event and waits on it for another desktop.
    First(FirstInstance),
    /// Another desktop runs on the folder; it was signalled to bring its window forward.
    Another,
}

/// The event of the first desktop on a data folder.
pub struct FirstInstance(OwnedHandle);

/// Creates the event `name`, or signals it when another desktop created it first.
#[allow(unsafe_code)]
pub fn claim_instance(name: &str) -> io::Result<Instance> {
    let wide = wide(name)?;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; null security
    // attributes are allowed (the token's default); an auto-reset event (FALSE), not signalled
    // (FALSE). It returns null on failure.
    let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
    // SAFETY: GetLastError takes nothing; read at once, before any other call can change it.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and owned by nothing else.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle) };
    if !existed {
        return Ok(Instance::First(FirstInstance(owned)));
    }
    let made_by = owner_and_label(owned.as_raw_handle())?;
    let (user, own) = (current_user_sid()?, current_default_owner_sid()?);
    if !made_by_this_person(&made_by, &[&user, &own]) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the desktop's event was made by another program, not by a Delego of this person",
        ));
    }
    // SAFETY: the handle is open and owned by `owned`; CreateEventW opened the existing event
    // with EVENT_ALL_ACCESS, which includes EVENT_MODIFY_STATE.
    let set = unsafe { SetEvent(owned.as_raw_handle()) };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Instance::Another)
}

/// The owner and the integrity label of the object behind `handle`, as SDDL, for example
/// `O:S-1-5-21-…S:(ML;;NW;;;LW)`; an object with no label has no `S:` part.
#[allow(unsafe_code)]
fn owner_and_label(handle: HANDLE) -> io::Result<String> {
    let what = OWNER_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the handle is open, with EVENT_ALL_ACCESS, which includes READ_CONTROL (enough for
    // the owner and the label); only the descriptor out pointer is requested, the others are
    // null as allowed.
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            what,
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
            what,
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

/// The integrity levels a Delego desktop runs at, as SDDL writes them: Medium, Medium Plus, High
/// and System, by alias or by SID.
const TRUSTED_LABELS: [&str; 8] = [
    "ME",
    "MP",
    "HI",
    "SI",
    "S-1-16-8192",
    "S-1-16-8448",
    "S-1-16-12288",
    "S-1-16-16384",
];

/// Whether an object whose owner and label are `sddl` (from [`owner_and_label`]) was made at
/// Medium integrity or above by one of `owners` (SIDs as `S-1-…`): this user, and the owner this
/// desktop's own objects get. SDDL may write the owner as an alias (`BA`), so it is compared in
/// its `S-1-…` form; one that is no SID means another program. No label means Medium, as Windows
/// treats it; any label below Medium, or one this cannot read, means another program made it.
fn made_by_this_person(sddl: &str, owners: &[&str]) -> bool {
    let Some(rest) = sddl.strip_prefix("O:") else {
        return false;
    };
    // A SID never holds ':', so "S:" starts the label part.
    let (owner, label) = match rest.find("S:") {
        Some(at) => (&rest[..at], &rest[at + 2..]),
        None => (rest, ""),
    };
    let Ok(owner) = canonical_sid(owner) else {
        return false;
    };
    if !owners.contains(&owner.as_str()) {
        return false;
    }
    label
        .split('(')
        .skip(1)
        .map(|ace| ace.split(')').next().unwrap_or(""))
        .all(|ace| {
            let fields: Vec<&str> = ace.split(';').collect();
            fields.first() != Some(&"ML")
                || fields
                    .get(5)
                    .is_some_and(|sid| TRUSTED_LABELS.contains(sid))
        })
}

/// UTF-16 with a terminating NUL; a NUL inside the name would cut it short, so it is refused.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the name of the desktop's event contains NUL",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

impl FirstInstance {
    /// Waits until another desktop on the same folder signals the event.
    #[allow(unsafe_code)]
    pub fn wait_for_another(&self) -> io::Result<()> {
        // SAFETY: the handle is open and owned by `self`, with SYNCHRONIZE access.
        let waited = unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) };
        match waited {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            other => Err(io::Error::other(format!(
                "waiting for another desktop returned {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn t712_the_second_desktop_on_a_folder_signals_the_first_and_another_folder_does_not() {
        let name = format!("Local\\Delego.desktop.test-{}", std::process::id());
        let Instance::First(first) = claim_instance(&name).expect("first") else {
            panic!("the first claim found another desktop");
        };
        let (done, waited) = mpsc::channel();
        std::thread::spawn(move || {
            done.send(first.wait_for_another().is_ok()).expect("send");
        });
        let other = format!("Local\\Delego.desktop.test-other-{}", std::process::id());
        assert!(matches!(
            claim_instance(&other).expect("other"),
            Instance::First(_)
        ));
        assert!(
            waited.recv_timeout(Duration::from_millis(300)).is_err(),
            "another folder's desktop signalled this one"
        );
        assert!(matches!(
            claim_instance(&name).expect("second"),
            Instance::Another
        ));
        assert_eq!(waited.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    #[test]
    fn t712_a_name_with_a_nul_is_refused() {
        assert!(claim_instance("Local\\Delego\0x").is_err());
    }

    /// The independent review of T7.12 (finding 1): a program at Low integrity made the event
    /// first. The desktop refuses it and runs alone, and signals nothing.
    #[test]
    #[allow(unsafe_code)]
    fn t712_an_event_made_at_low_integrity_does_not_stop_the_desktop() {
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

        let name = format!("Local\\Delego.desktop.test-low-{}", std::process::id());
        let low: Vec<u16> = "S:(ML;;NW;;;LW)".encode_utf16().chain([0]).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `low` is NUL-terminated and outlives the call; `descriptor` is a valid out
        // pointer; the size out pointer may be null.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                low.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        assert_ne!(ok, 0, "{}", io::Error::last_os_error());
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let wide = wide(&name).expect("name");
        // SAFETY: `attributes` and its descriptor and `wide` outlive the call; it returns null on
        // failure. A process may give an object a label lower than its own.
        let squatter = unsafe { CreateEventW(&attributes, 0, 0, wide.as_ptr()) };
        assert!(!squatter.is_null(), "{}", io::Error::last_os_error());
        // SAFETY: the handle is new and owned by nothing else.
        let squatter = unsafe { OwnedHandle::from_raw_handle(squatter) };
        // SAFETY: allocated by the conversion, freed exactly once; the event keeps its own copy.
        unsafe { LocalFree(descriptor) };

        let refused = claim_instance(&name)
            .err()
            .expect("an event made at Low is refused");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        // SAFETY: the handle is open and owned by `squatter`, with SYNCHRONIZE access.
        let signalled = unsafe { WaitForSingleObject(squatter.as_raw_handle(), 0) };
        assert_eq!(signalled, WAIT_TIMEOUT, "the Low event was signalled");
    }

    #[test]
    fn t712_only_this_persons_event_at_medium_or_above_counts_as_a_desktop() {
        let user = "S-1-5-21-1-2-3-1001";
        assert!(made_by_this_person(&format!("O:{user}"), &[user]));
        assert!(made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;;ME)"),
            &[user]
        ));
        assert!(made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;;HI)"),
            &[user]
        ));
        assert!(made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;;S-1-16-8192)"),
            &[user]
        ));
        assert!(!made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;;LW)"),
            &[user]
        ));
        assert!(!made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;;S-1-16-0)"),
            &[user]
        ));
        assert!(!made_by_this_person(
            &format!("O:{user}S:(ML;;NW;;)"),
            &[user]
        ));
        assert!(!made_by_this_person("O:S-1-5-21-9-9-9-1002", &[user]));
        assert!(!made_by_this_person("O:BAS:(ML;;NW;;;ME)", &[user]));
        assert!(!made_by_this_person("", &[user]));
    }

    /// CI run 48635223076: an elevated administrator's token makes the Administrators group the
    /// owner of what it creates, so the event the first desktop made was refused by the second.
    /// An event owned as this desktop's own objects are counts; one owned by the Administrators
    /// group still does not for a desktop whose token does not own as them.
    #[test]
    fn t712_an_event_owned_as_this_desktops_own_objects_counts() {
        let user = "S-1-5-21-1-2-3-1001";
        let administrators = "S-1-5-32-544";
        assert!(made_by_this_person("O:BA", &[user, administrators]));
        assert!(made_by_this_person(
            "O:S-1-5-32-544S:(ML;;NW;;;HI)",
            &[user, administrators]
        ));
        assert!(!made_by_this_person(
            "O:BAS:(ML;;NW;;;LW)",
            &[user, administrators]
        ));
        assert!(!made_by_this_person("O:BA", &[user]));
        assert!(!made_by_this_person("O:not-a-sid", &[user, administrators]));
    }

    /// The event this process makes is owned by its token's default owner, elevated or not.
    #[test]
    fn t712_the_event_this_desktop_makes_is_owned_by_its_default_owner() {
        let name = format!("Local\\Delego.desktop.test-owner-{}", std::process::id());
        let Instance::First(first) = claim_instance(&name).expect("first") else {
            panic!("the first claim found another desktop");
        };
        let sddl = owner_and_label(first.0.as_raw_handle()).expect("owner");
        let owner = sddl
            .strip_prefix("O:")
            .and_then(|rest| rest.split("S:").next())
            .expect("an owner");
        assert_eq!(
            canonical_sid(owner).expect("a SID"),
            current_default_owner_sid().expect("the default owner")
        );
    }
}
