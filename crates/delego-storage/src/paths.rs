//! Path rules for managed files (architecture.md §11.2, M2 T2.12).
//!
//! Files are stored by content hash, never at a path a model supplied. Artifacts still have a
//! logical name (`path_id`, for example `reports/q3.md`), and documents are read from folders
//! the user chose; both pass these rules first. Refused: empty names and components, `.` and
//! `..`, absolute and drive-relative paths, UNC and device paths, alternate data streams (`:`),
//! Windows device names (also with an extension), trailing dots and spaces (Windows drops them,
//! so two names would mean one file), characters Windows forbids, and over-long names. On the
//! filesystem, no component of a path may be a reparse point (symbolic link, junction, mount
//! point), so a name cannot lead outside its folder.

use std::fmt;
use std::path::{Path, PathBuf};

/// The longest logical name, and the longest component.
pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_COMPONENT_BYTES: usize = 255;

/// A logical name that passed the rules: components joined by `/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalPath(String);

impl LogicalPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathError {
    Empty,
    TooLong,
    Absolute,
    EmptyComponent,
    DotComponent,
    ParentComponent,
    AlternateDataStream,
    DeviceName(String),
    TrailingDotOrSpace,
    ForbiddenCharacter(char),
    ReparsePoint(String),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathError::Empty => write!(f, "empty name"),
            PathError::TooLong => write!(f, "name too long"),
            PathError::Absolute => write!(f, "absolute, drive, UNC or device path"),
            PathError::EmptyComponent => write!(f, "empty component"),
            PathError::DotComponent => write!(f, "`.` component"),
            PathError::ParentComponent => write!(f, "`..` component"),
            PathError::AlternateDataStream => write!(f, "`:` (alternate data stream or drive)"),
            PathError::DeviceName(name) => write!(f, "device name `{name}`"),
            PathError::TrailingDotOrSpace => write!(f, "component ends with a dot or a space"),
            PathError::ForbiddenCharacter(c) => write!(f, "forbidden character {c:?}"),
            PathError::ReparsePoint(at) => write!(f, "reparse point at `{at}`"),
        }
    }
}

impl std::error::Error for PathError {}

/// Windows device names, matched case-insensitively on the part before the first dot.
fn is_device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    // COM0-9 and LPT0-9, and the superscript digits Windows also treats as ports.
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(
                (chars.next(), chars.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    };
    numbered("COM") || numbered("LPT")
}

/// Checks a logical name; `\` is accepted as a separator and stored as `/`.
pub fn check_logical_path(name: &str) -> Result<LogicalPath, PathError> {
    if name.is_empty() {
        return Err(PathError::Empty);
    }
    if name.len() > MAX_PATH_BYTES {
        return Err(PathError::TooLong);
    }
    let normalised = name.replace('\\', "/");
    // `/x`, `//server/share`, `//?/C:/`, `//./device`.
    if normalised.starts_with('/') {
        return Err(PathError::Absolute);
    }
    // `C:/x` and the drive-relative `C:x`.
    let bytes = normalised.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PathError::Absolute);
    }
    for component in normalised.split('/') {
        match component {
            "" => return Err(PathError::EmptyComponent),
            "." => return Err(PathError::DotComponent),
            ".." => return Err(PathError::ParentComponent),
            _ => {}
        }
        if component.len() > MAX_COMPONENT_BYTES {
            return Err(PathError::TooLong);
        }
        if component.contains(':') {
            return Err(PathError::AlternateDataStream);
        }
        if let Some(c) = component
            .chars()
            .find(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(PathError::ForbiddenCharacter(c));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(PathError::TrailingDotOrSpace);
        }
        if is_device_name(component) {
            return Err(PathError::DeviceName(component.to_string()));
        }
    }
    Ok(LogicalPath(normalised))
}

/// Whether the file system entry is a reparse point (symbolic link, junction, mount point).
/// Callers that walk a folder (skill packages, T2.15) check every entry with it.
pub fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

/// `root` joined with `path`, refused if `root` or any existing component on the way is a
/// reparse point. Components that do not exist yet are fine (they are about to be created).
pub fn resolve_under(
    root: &Path,
    path: &LogicalPath,
) -> std::io::Result<Result<PathBuf, PathError>> {
    let mut current = root.to_path_buf();
    let mut checked = vec![current.clone()];
    for component in path.components() {
        current.push(component);
        checked.push(current.clone());
    }
    for entry in &checked {
        match std::fs::symlink_metadata(entry) {
            Ok(metadata) if is_reparse_point(&metadata) => {
                return Ok(Err(PathError::ReparsePoint(entry.display().to_string())));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(Ok(current))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_names_follow_the_path_rules() {
        use PathError::*;
        let cases: &[(&str, Result<&str, PathError>)] = &[
            ("report.md", Ok("report.md")),
            ("reports/q3.md", Ok("reports/q3.md")),
            ("reports\\q3.md", Ok("reports/q3.md")),
            ("a.b.c/.hidden", Ok("a.b.c/.hidden")),
            ("console.log", Ok("console.log")),
            ("com10.txt", Ok("com10.txt")),
            ("lpt", Ok("lpt")),
            ("", Err(Empty)),
            ("../secret", Err(ParentComponent)),
            ("reports/../../etc", Err(ParentComponent)),
            ("./report.md", Err(DotComponent)),
            ("reports//q3.md", Err(EmptyComponent)),
            ("reports/", Err(EmptyComponent)),
            ("/etc/passwd", Err(Absolute)),
            ("\\Windows\\win.ini", Err(Absolute)),
            ("C:\\Windows\\win.ini", Err(Absolute)),
            ("C:/Windows", Err(Absolute)),
            ("c:relative.txt", Err(Absolute)),
            ("\\\\server\\share\\file", Err(Absolute)),
            ("\\\\?\\C:\\file", Err(Absolute)),
            ("\\\\.\\PhysicalDrive0", Err(Absolute)),
            ("report.md:hidden", Err(AlternateDataStream)),
            ("report.md::$DATA", Err(AlternateDataStream)),
            ("CON", Err(DeviceName("CON".into()))),
            ("con.txt", Err(DeviceName("con.txt".into()))),
            ("reports/NUL", Err(DeviceName("NUL".into()))),
            ("aux.tar.gz", Err(DeviceName("aux.tar.gz".into()))),
            ("COM1", Err(DeviceName("COM1".into()))),
            ("lpt9.log", Err(DeviceName("lpt9.log".into()))),
            ("COM¹", Err(DeviceName("COM¹".into()))),
            ("CONIN$", Err(DeviceName("CONIN$".into()))),
            ("report.", Err(TrailingDotOrSpace)),
            ("report ", Err(TrailingDotOrSpace)),
            ("re<port", Err(ForbiddenCharacter('<'))),
            ("what?.md", Err(ForbiddenCharacter('?'))),
            ("tab\there", Err(ForbiddenCharacter('\t'))),
        ];
        for (name, expected) in cases {
            let got = check_logical_path(name);
            let expected = expected.clone().map(|text| LogicalPath(text.to_string()));
            assert_eq!(got, expected, "{name:?}");
        }
        assert_eq!(check_logical_path(&"a/".repeat(600)), Err(TooLong));
        assert_eq!(check_logical_path(&"a".repeat(256)), Err(TooLong));
    }

    #[cfg(windows)]
    #[test]
    fn a_reparse_point_on_the_way_is_refused() {
        let root = std::env::temp_dir().join(format!("delego-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("real")).expect("dirs");
        let path = check_logical_path("real/new-file.md").expect("name");
        assert_eq!(
            resolve_under(&root, &path).expect("io"),
            Ok(root.join("real").join("new-file.md")),
            "missing components are fine"
        );
        // A directory link leading elsewhere: needs symlink rights on Windows, so a junction is
        // made with the system's own tool when symlinks are not allowed.
        let target = std::env::temp_dir();
        let link = root.join("link");
        let made = std::os::windows::fs::symlink_dir(&target, &link).is_ok()
            || std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .is_ok_and(|output| output.status.success());
        assert!(made, "a link or junction for the test");
        let through = check_logical_path("link/file.md").expect("name");
        assert!(matches!(
            resolve_under(&root, &through).expect("io"),
            Err(PathError::ReparsePoint(_))
        ));
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }
}
