//! The desktop shell's file and folder picker (M3 T3.7): the Windows Common Item Dialog
//! (`IFileOpenDialog`), the picker Microsoft recommends instead of `GetOpenFileNameW`
//! (sources.md, T3.0). The person chooses; the WebView never names a path (security.md §6).
//! Since M5 T5.6 also its save form (`IFileSaveDialog`, [`save`]), for a copy the shell writes.
//!
//! Only the desktop enables this module (cargo feature `dialogs`).
//!
//! Invariant: [`choose`] returns `Ok(Some(path))` only for an item the person picked in the
//! dialog and that is a file system path (`FOS_FORCEFILESYSTEM`): a file that exists, or a
//! folder. [`save`] returns one only for a file system path the person chose to save to, after
//! the dialog asked them to confirm replacing an existing file (`FOS_OVERWRITEPROMPT`). Cancel,
//! Escape and the close button give `Ok(None)`; every failure is an error, and nothing is
//! chosen.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOREADONLYRETURN,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
    IFileOpenDialog, IFileSaveDialog, IShellItem, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, PCWSTR};

/// What the person is asked to choose.
pub enum Choice<'a> {
    /// One existing file, of the types in `filters`: (name shown, patterns such as `*.md;*.txt`).
    File {
        title: &'a str,
        filters: &'a [(&'a str, &'a str)],
    },
    /// One folder.
    Folder { title: &'a str },
}

/// UTF-16 with a terminating NUL; a NUL inside the text would cut it short, so it is refused.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the text of a file dialog contains NUL",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

fn com_error(error: windows::core::Error) -> io::Error {
    io::Error::other(format!("the file dialog failed: {error}"))
}

/// Initialises COM on this thread for the dialog, and uninitialises it on drop when this call
/// did initialise it (a thread already in another apartment keeps its own).
struct Apartment {
    initialised: bool,
}

impl Apartment {
    #[allow(unsafe_code)]
    fn enter() -> Apartment {
        // SAFETY: no reserved pointer is passed; the result is checked, and a successful call
        // (S_OK or S_FALSE) is paired with exactly one `CoUninitialize` in `drop`.
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Apartment {
            initialised: result.is_ok(),
        }
    }
}

impl Drop for Apartment {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if self.initialised {
            // SAFETY: pairs the successful `CoInitializeEx` of `enter` on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Shows the dialog, modal to `owner` (a window handle as an integer; 0 for none), and waits
/// for the person. Returns the chosen path, or `None` when they cancelled.
#[allow(unsafe_code)]
pub fn choose(owner: isize, choice: &Choice<'_>) -> io::Result<Option<PathBuf>> {
    let _apartment = Apartment::enter();
    // SAFETY: COM is initialised on this thread (`_apartment`, or the thread's own apartment);
    // `FileOpenDialog` is the class id of the Common Item Dialog and `IFileOpenDialog` its
    // interface; no outer object.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(com_error)?;
    let (title, kind_options) = match choice {
        Choice::File { title, .. } => (*title, FOS_FILEMUSTEXIST),
        Choice::Folder { title } => (*title, FOS_PICKFOLDERS),
    };
    let title = wide(title)?;
    // SAFETY: `dialog` is a live interface; the options are flags of `FILEOPENDIALOGOPTIONS`.
    let options = unsafe { dialog.GetOptions() }.map_err(com_error)?;
    // SAFETY: as above.
    unsafe {
        dialog.SetOptions(
            options | kind_options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR,
        )
    }
    .map_err(com_error)?;
    // SAFETY: `title` is NUL-terminated UTF-16 that lives until the dialog has closed; the
    // dialog copies it.
    unsafe { dialog.SetTitle(PCWSTR::from_raw(title.as_ptr())) }.map_err(com_error)?;
    // The filter texts must outlive the `SetFileTypes` call; they live until this function
    // returns.
    let mut texts: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    if let Choice::File { filters, .. } = choice {
        for (name, spec) in filters.iter() {
            texts.push((wide(name)?, wide(spec)?));
        }
        let specs: Vec<COMDLG_FILTERSPEC> = texts
            .iter()
            .map(|(name, spec)| COMDLG_FILTERSPEC {
                pszName: PCWSTR::from_raw(name.as_ptr()),
                pszSpec: PCWSTR::from_raw(spec.as_ptr()),
            })
            .collect();
        if !specs.is_empty() {
            // SAFETY: every `COMDLG_FILTERSPEC` points into `texts`, NUL-terminated UTF-16 that
            // lives until this function returns; the dialog copies the filters.
            unsafe { dialog.SetFileTypes(&specs) }.map_err(com_error)?;
        }
    }
    let owner = (owner != 0).then_some(HWND(owner as *mut core::ffi::c_void));
    // SAFETY: `owner` is the shell's own window or none; `Show` returns when the dialog closes.
    if let Err(error) = unsafe { dialog.Show(owner) } {
        if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(None);
        }
        return Err(com_error(error));
    }
    // SAFETY: the dialog closed with a choice, so it has a result.
    let item = unsafe { dialog.GetResult() }.map_err(com_error)?;
    file_system_path(&item).map(Some)
}

/// The file system path of a shell item the dialog returned (`FOS_FORCEFILESYSTEM`).
#[allow(unsafe_code)]
fn file_system_path(item: &IShellItem) -> io::Result<PathBuf> {
    // SAFETY: `item` is the chosen shell item; with `FOS_FORCEFILESYSTEM` it has a file system
    // path. The returned string is allocated by COM and freed below with `CoTaskMemFree`.
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(com_error)?;
    // SAFETY: `name` is a valid NUL-terminated UTF-16 string from `GetDisplayName`, read before
    // it is freed, and freed exactly once.
    let path = unsafe {
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
        path
    };
    Ok(PathBuf::from(path))
}

/// Where the person is asked to save a file (M5 T5.6): the dialog's title, the name it
/// suggests, its extension without the dot, and the file type it offers.
pub struct Save<'a> {
    pub title: &'a str,
    pub file_name: &'a str,
    pub extension: &'a str,
    pub filter: (&'a str, &'a str),
}

/// Shows the save dialog, modal to `owner` (0 for none), and waits for the person. Returns the
/// path they chose, or `None` when they cancelled. Writing the file is the caller's.
#[allow(unsafe_code)]
pub fn save(owner: isize, request: &Save<'_>) -> io::Result<Option<PathBuf>> {
    let _apartment = Apartment::enter();
    // SAFETY: COM is initialised on this thread (`_apartment`, or the thread's own apartment);
    // `FileSaveDialog` is the class id of the Common Item Dialog's save form and
    // `IFileSaveDialog` its interface; no outer object.
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(com_error)?;
    let title = wide(request.title)?;
    let file_name = wide(request.file_name)?;
    let extension = wide(request.extension)?;
    let (filter_name, filter_spec) = (wide(request.filter.0)?, wide(request.filter.1)?);
    // SAFETY: `dialog` is a live interface; the options are flags of `FILEOPENDIALOGOPTIONS`.
    let options = unsafe { dialog.GetOptions() }.map_err(com_error)?;
    // SAFETY: as above.
    unsafe {
        dialog.SetOptions(
            options
                | FOS_OVERWRITEPROMPT
                | FOS_NOREADONLYRETURN
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_NOCHANGEDIR,
        )
    }
    .map_err(com_error)?;
    // SAFETY: each text is NUL-terminated UTF-16 that lives until this function returns; the
    // dialog copies it.
    unsafe { dialog.SetTitle(PCWSTR::from_raw(title.as_ptr())) }.map_err(com_error)?;
    // SAFETY: as above.
    unsafe { dialog.SetFileName(PCWSTR::from_raw(file_name.as_ptr())) }.map_err(com_error)?;
    // SAFETY: as above.
    unsafe { dialog.SetDefaultExtension(PCWSTR::from_raw(extension.as_ptr())) }
        .map_err(com_error)?;
    let specs = [COMDLG_FILTERSPEC {
        pszName: PCWSTR::from_raw(filter_name.as_ptr()),
        pszSpec: PCWSTR::from_raw(filter_spec.as_ptr()),
    }];
    // SAFETY: the `COMDLG_FILTERSPEC` points into `filter_name` and `filter_spec`, which live
    // until this function returns; the dialog copies the filter.
    unsafe { dialog.SetFileTypes(&specs) }.map_err(com_error)?;
    let owner = (owner != 0).then_some(HWND(owner as *mut core::ffi::c_void));
    // SAFETY: `owner` is the shell's own window or none; `Show` returns when the dialog closes.
    if let Err(error) = unsafe { dialog.Show(owner) } {
        if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(None);
        }
        return Err(com_error(error));
    }
    // SAFETY: the dialog closed with a choice, so it has a result.
    let item = unsafe { dialog.GetResult() }.map_err(com_error)?;
    file_system_path(&item).map(Some)
}
