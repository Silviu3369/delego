//! The desktop shell's native confirmation (ADR-012, security.md §5.3; M3 T3.4): a Windows task
//! dialog, outside the WebView, that the WebView cannot draw over, fill in or press.
//!
//! Only the desktop enables this module (cargo feature `dialogs`): `TaskDialogIndirect` exists
//! only in Common Controls 6, which only the desktop's application manifest asks for
//! (sources.md, T3.0). A binary without that manifest would stop at start if it imported the
//! function.
//!
//! Invariant: [`confirm`] returns `Ok(true)` only when the user ticked the box and, at least
//! [`HOLD`] later, pressed the confirm button. "Not now" (the default button), Escape, Alt+F4,
//! the close button and every failure give `false` or an error.
//!
//! Stray typing cannot approve (`ideas.md` I-9, M4 T4.1). The confirm button starts disabled and
//! is enabled only [`HOLD`] after the box is ticked; unticking disables it again. So Tab then
//! Enter reaches only "Not now", and a burst of keys that ticks the box by chance ends before
//! the button can be pressed. The callback refuses the confirm button while it is not enabled,
//! so a press that reaches it anyway (a message sent to the dialog, a race with the timer) does
//! not close the dialog. A `&` in a label is doubled, so text from Core's record cannot give a
//! button or the box an access key.

use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TD_WARNING_ICON, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_CALLBACK_TIMER, TDF_POSITION_RELATIVE_TO_WINDOW, TDM_ENABLE_BUTTON, TDN_BUTTON_CLICKED,
    TDN_CREATED, TDN_TIMER, TDN_VERIFICATION_CLICKED, TaskDialogIndirect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IDCANCEL, SendMessageW};
use windows_sys::core::{BOOL, HRESULT};

/// The id of the one button that confirms. Any other result is "not confirmed".
// The real-window tests press this button by its id (`tests/integration`, `confirmation_button_id`).
const CONFIRM_BUTTON: i32 = 1000;
/// The safe button, "Not now": the default. Escape, Alt+F4 and the close button give the same
/// id (`TDF_ALLOW_DIALOG_CANCELLATION`).
const CANCEL_BUTTON: i32 = IDCANCEL;

/// How long the confirm button stays disabled after the box is ticked.
pub const HOLD: Duration = Duration::from_secs(1);

/// What the dialog says. Every text is shown as plain text; the caller renders it from Core's
/// own record and removes control characters first.
pub struct Confirmation<'a> {
    pub title: &'a str,
    pub instruction: &'a str,
    pub content: &'a str,
    /// The confirm button; it names the action.
    pub confirm_label: &'a str,
    /// The safe button.
    pub cancel_label: &'a str,
    /// The box to tick before the confirm button is enabled.
    pub verification: &'a str,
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

/// A button's or the box's text: `&` doubled, so it shows as itself and makes no access key.
fn control_text(text: &str) -> io::Result<Vec<u16>> {
    wide(&text.replace('&', "&&"))
}

/// What the confirm button is to become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Enable,
    Disable,
}

/// The confirm button's state, decided apart from the Windows calls so it can be tested.
/// Invariant: `enabled` is true only while the box is ticked and [`HOLD`] has passed since it
/// was ticked. Cells, because the dialog's callback reaches it through a shared pointer.
#[derive(Debug, Default)]
struct Gate {
    /// When the box was ticked; `None` while it is not.
    ticked_at: Cell<Option<Instant>>,
    enabled: Cell<bool>,
}

impl Gate {
    /// The box was ticked (`checked`) or unticked at `now`.
    fn verification(&self, checked: bool, now: Instant) -> Option<Change> {
        if checked {
            // Ticked again while ticked keeps the first time.
            if self.ticked_at.get().is_none() {
                self.ticked_at.set(Some(now));
            }
            return None;
        }
        self.ticked_at.set(None);
        if self.enabled.get() {
            self.enabled.set(false);
            return Some(Change::Disable);
        }
        None
    }

    /// The dialog's timer fired at `now`.
    fn timer(&self, now: Instant) -> Option<Change> {
        // Not ticked: nothing to enable.
        let ticked_at = self.ticked_at.get()?;
        if self.enabled.get() || now.saturating_duration_since(ticked_at) < HOLD {
            return None;
        }
        self.enabled.set(true);
        Some(Change::Enable)
    }

    /// Whether pressing `button` may close the dialog: any button but the confirm one, and the
    /// confirm one only while it is enabled.
    fn may_close(&self, button: i32) -> bool {
        button != CONFIRM_BUTTON || self.enabled.get()
    }

    /// Whether the dialog's result is a confirmation: the confirm button closed it, the box was
    /// ticked when it closed, and the button was enabled.
    fn confirmed(&self, pressed: i32, ticked: bool) -> bool {
        pressed == CONFIRM_BUTTON && ticked && self.enabled.get()
    }
}

/// Enables or disables the confirm button of the open `dialog` (TDM_ENABLE_BUTTON).
#[allow(unsafe_code)]
fn set_confirm_button(dialog: HWND, change: Change) {
    let state: LPARAM = match change {
        Change::Enable => 1,
        Change::Disable => 0,
    };
    // SAFETY: `dialog` is the task dialog's window, given to the callback that is running now,
    // before TDN_DESTROYED. TDM_ENABLE_BUTTON takes a button id and a state; it points to
    // nothing, and its result is ignored (documented).
    unsafe {
        SendMessageW(
            dialog,
            TDM_ENABLE_BUTTON as u32,
            CONFIRM_BUTTON as WPARAM,
            state,
        );
    }
}

/// The task dialog's callback (`PFTASKDIALOGCALLBACK`). `reference` is the address of the
/// [`Gate`] of the [`confirm`] call that showed the dialog.
#[allow(unsafe_code)]
unsafe extern "system" fn callback(
    dialog: HWND,
    notification: u32,
    wparam: WPARAM,
    _lparam: LPARAM,
    reference: isize,
) -> HRESULT {
    // SAFETY: `reference` is `lpCallbackData`, the address of the `Gate` on `confirm`'s stack
    // frame, which lives until `TaskDialogIndirect` returns; the dialog calls this callback only
    // during that call, on that thread. The `Gate` is only read and set through `Cell`s, so a
    // nested call (from the message sent below) does not alias a mutable reference.
    let gate = unsafe { &*(reference as *const Gate) };
    let now = Instant::now();
    let change = match notification as i32 {
        TDN_CREATED => Some(Change::Disable),
        TDN_VERIFICATION_CLICKED => gate.verification(wparam != 0, now),
        TDN_TIMER => gate.timer(now),
        // S_FALSE keeps the dialog open (documented for TDN_BUTTON_CLICKED).
        TDN_BUTTON_CLICKED if !gate.may_close(wparam as i32) => return S_FALSE,
        _ => None,
    };
    if let Some(change) = change {
        set_confirm_button(dialog, change);
    }
    S_OK
}

/// Shows the confirmation, modal to `owner` (a window handle as an integer; 0 for none), and
/// waits for the user. Returns whether the user confirmed ([`Gate::confirmed`]).
#[allow(unsafe_code)]
pub fn confirm(owner: isize, confirmation: &Confirmation<'_>) -> io::Result<bool> {
    let title = wide(confirmation.title)?;
    let instruction = wide(confirmation.instruction)?;
    let content = wide(confirmation.content)?;
    let confirm_label = control_text(confirmation.confirm_label)?;
    let cancel_label = control_text(confirmation.cancel_label)?;
    let verification = control_text(confirmation.verification)?;
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: CONFIRM_BUTTON,
            pszButtonText: confirm_label.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: CANCEL_BUTTON,
            pszButtonText: cancel_label.as_ptr(),
        },
    ];
    let gate = Gate::default();
    let mut config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner as HWND,
        dwFlags: TDF_POSITION_RELATIVE_TO_WINDOW
            | TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_CALLBACK_TIMER,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: instruction.as_ptr(),
        pszContent: content.as_ptr(),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: CANCEL_BUTTON,
        pszVerificationText: verification.as_ptr(),
        pfCallback: Some(callback),
        lpCallbackData: &gate as *const Gate as isize,
        ..Default::default()
    };
    config.Anonymous1.pszMainIcon = TD_WARNING_ICON;
    let mut pressed: i32 = 0;
    let mut ticked: BOOL = 0;
    // SAFETY: `config` and everything it points to (`title`, `instruction`, `content`, the
    // labels, `verification`, `buttons`, `gate`) live on this stack frame until the call
    // returns, which is when the dialog has closed; each text is NUL-terminated UTF-16 (`wide`).
    // `pressed` and `ticked` are valid places for the results (the box is enabled only when
    // `ticked` is not null, documented); the radio-button result is not asked for (null).
    let result =
        unsafe { TaskDialogIndirect(&config, &mut pressed, std::ptr::null_mut(), &mut ticked) };
    if result != S_OK {
        return Err(io::Error::other(format!(
            "the confirmation could not be shown (HRESULT {result:#010x})"
        )));
    }
    Ok(gate.confirmed(pressed, ticked != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirm_button_cannot_close_the_dialog_before_the_box_is_ticked() {
        let gate = Gate::default();
        let opened = Instant::now();
        assert!(!gate.may_close(CONFIRM_BUTTON));
        assert!(gate.may_close(CANCEL_BUTTON), "Not now always closes");
        // The timer alone never enables it.
        assert_eq!(gate.timer(opened + Duration::from_secs(60)), None);
        assert!(!gate.may_close(CONFIRM_BUTTON));
        assert!(!gate.confirmed(CONFIRM_BUTTON, false));
    }

    #[test]
    fn the_confirm_button_is_enabled_only_a_second_after_the_box_is_ticked() {
        let gate = Gate::default();
        let ticked = Instant::now();
        assert_eq!(gate.verification(true, ticked), None);
        assert_eq!(gate.timer(ticked + HOLD - Duration::from_millis(1)), None);
        assert!(!gate.may_close(CONFIRM_BUTTON), "still held");
        assert!(!gate.confirmed(CONFIRM_BUTTON, true));
        // Ticked again while ticked: the hold still counts from the first tick.
        assert_eq!(gate.verification(true, ticked + HOLD / 2), None);
        assert_eq!(gate.timer(ticked + HOLD), Some(Change::Enable));
        assert_eq!(gate.timer(ticked + HOLD * 2), None, "enabled once");
        assert!(gate.may_close(CONFIRM_BUTTON));
        assert!(gate.confirmed(CONFIRM_BUTTON, true));
        assert!(
            !gate.confirmed(CANCEL_BUTTON, true),
            "only the confirm button"
        );
        assert!(
            !gate.confirmed(CONFIRM_BUTTON, false),
            "only with the box ticked"
        );
    }

    #[test]
    fn unticking_the_box_disables_the_confirm_button_and_the_hold_starts_again() {
        let gate = Gate::default();
        let start = Instant::now();
        gate.verification(true, start);
        assert_eq!(gate.timer(start + HOLD), Some(Change::Enable));
        assert_eq!(
            gate.verification(false, start + HOLD * 2),
            Some(Change::Disable)
        );
        assert!(!gate.may_close(CONFIRM_BUTTON));
        assert_eq!(
            gate.timer(start + HOLD * 3),
            None,
            "unticked stays disabled"
        );
        let again = start + HOLD * 4;
        gate.verification(true, again);
        assert_eq!(gate.timer(again + HOLD / 2), None);
        assert_eq!(gate.timer(again + HOLD), Some(Change::Enable));
        // Unticked before it was enabled: nothing to disable.
        let other = Gate::default();
        other.verification(true, start);
        assert_eq!(other.verification(false, start + HOLD / 2), None);
        assert_eq!(other.timer(start + HOLD * 2), None);
    }

    #[test]
    fn a_label_cannot_give_a_control_an_access_key() {
        assert_eq!(
            control_text("Send to ops&y@example.test").expect("text"),
            wide("Send to ops&&y@example.test").expect("text")
        );
        assert!(control_text("a\0b").is_err());
    }
}
