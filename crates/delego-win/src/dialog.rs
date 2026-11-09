//! The desktop shell's native confirmation (ADR-012, security.md §5.3; M3 T3.4): a Windows task
//! dialog, outside the WebView, that the WebView cannot draw over, fill in or press.
//!
//! Only the desktop enables this module (cargo feature `dialogs`): `TaskDialogIndirect` exists
//! only in Common Controls 6, which only the desktop's application manifest asks for
//! (sources.md, T3.0). A binary without that manifest would stop at start if it imported the
//! function.
//!
//! Invariant: [`confirm`] returns `Ok(true)` only when the user pressed the confirm button.
//! Cancel, Escape, Alt+F4, the close button and every failure give `false` or an error; the
//! default button is cancel, so pressing Enter by reflex does not approve.

use std::io;
use windows_sys::Win32::Foundation::{HWND, S_OK};
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TD_WARNING_ICON, TDCBF_CANCEL_BUTTON,
    TDF_POSITION_RELATIVE_TO_WINDOW, TaskDialogIndirect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IDCANCEL;

/// The id of the one button that confirms. Any other result is "not confirmed".
// The real-window tests press this button by its id (`tests/integration`, `confirmation_button_id`).
const CONFIRM_BUTTON: i32 = 1000;

/// What the dialog says. Every text is shown as plain text; the caller renders it from Core's
/// own record and removes control characters first.
pub struct Confirmation<'a> {
    pub title: &'a str,
    pub instruction: &'a str,
    pub content: &'a str,
    pub confirm_label: &'a str,
}

/// UTF-16 with a terminating NUL; a NUL inside the text would cut it short, so it is refused.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the text of a confirmation contains NUL",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

/// Shows the confirmation, modal to `owner` (a window handle as an integer; 0 for none), and
/// waits for the user. Returns whether the confirm button was pressed.
#[allow(unsafe_code)]
pub fn confirm(owner: isize, confirmation: &Confirmation<'_>) -> io::Result<bool> {
    let title = wide(confirmation.title)?;
    let instruction = wide(confirmation.instruction)?;
    let content = wide(confirmation.content)?;
    let confirm_label = wide(confirmation.confirm_label)?;
    let buttons = [TASKDIALOG_BUTTON {
        nButtonID: CONFIRM_BUTTON,
        pszButtonText: confirm_label.as_ptr(),
    }];
    let mut config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner as HWND,
        dwFlags: TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: instruction.as_ptr(),
        pszContent: content.as_ptr(),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDCANCEL,
        ..Default::default()
    };
    config.Anonymous1.pszMainIcon = TD_WARNING_ICON;
    let mut pressed: i32 = 0;
    // SAFETY: `config` and everything it points to (`title`, `instruction`, `content`,
    // `confirm_label`, `buttons`) live on this stack frame until the call returns, which is when
    // the dialog has closed; each text is NUL-terminated UTF-16 (`wide`). `pressed` is a valid
    // place for the result; the radio-button and check-box results are not asked for (null).
    let result = unsafe {
        TaskDialogIndirect(
            &config,
            &mut pressed,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result != S_OK {
        return Err(io::Error::other(format!(
            "the confirmation could not be shown (HRESULT {result:#010x})"
        )));
    }
    Ok(pressed == CONFIRM_BUTTON)
}
