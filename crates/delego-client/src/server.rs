//! Who is on the other end of the pipe, as a client sees it (security.md §6).
//!
//! A client checks the server before sending anything: first that its token user is the
//! current user (another user can run the same `delego-engine.exe`), then that it is the very
//! executable the client expects: `ctl` and the worker expect their own executable, the desktop
//! shell expects the `delego-engine.exe` beside it.

use std::io;
use std::path::{Path, PathBuf};

fn normalised(path: &Path) -> Option<String> {
    path.canonicalize()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase())
}

/// Decides on a server from what could be read about it, in the required order. Anything that
/// cannot be read refuses the server.
pub fn check_server(
    own_sid: &str,
    expected_exe: &Path,
    server_sid: io::Result<String>,
    server_exe: io::Result<PathBuf>,
) -> Result<(), String> {
    match server_sid {
        Err(error) => return Err(format!("the server's token cannot be read ({error})")),
        Ok(sid) if sid != own_sid => {
            return Err(format!("the server runs as another user ({sid})"));
        }
        Ok(_) => {}
    }
    let server_exe =
        server_exe.map_err(|error| format!("the server's executable cannot be read ({error})"))?;
    if normalised(&server_exe).is_none() || normalised(&server_exe) != normalised(expected_exe) {
        return Err(format!(
            "the server is not this delego-engine.exe but {}",
            server_exe.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> PathBuf {
        std::env::current_exe().expect("exe")
    }

    fn denied() -> io::Error {
        io::Error::from(io::ErrorKind::PermissionDenied)
    }

    #[test]
    fn q17_a_server_of_another_user_is_refused_even_with_the_genuine_executable() {
        let refused = check_server(
            "S-1-5-21-1",
            &exe(),
            Ok("S-1-5-21-2".to_string()),
            Ok(exe()),
        );
        assert!(refused.expect_err("another user").contains("another user"));
    }

    #[test]
    fn q17_a_server_whose_token_cannot_be_read_is_refused() {
        assert!(check_server("S-1-5-21-1", &exe(), Err(denied()), Ok(exe())).is_err());
    }

    #[test]
    fn q17_a_server_of_the_user_running_another_executable_is_refused() {
        let other = PathBuf::from(r"C:\Windows\System32\cmd.exe");
        let refused = check_server(
            "S-1-5-21-1",
            &exe(),
            Ok("S-1-5-21-1".to_string()),
            Ok(other),
        );
        assert!(
            refused
                .expect_err("other exe")
                .contains("not this delego-engine.exe")
        );
        assert!(
            check_server(
                "S-1-5-21-1",
                &exe(),
                Ok("S-1-5-21-1".to_string()),
                Err(denied())
            )
            .is_err()
        );
    }

    #[test]
    fn an_expected_executable_that_does_not_exist_accepts_no_server() {
        // A shell installed without its engine: nothing can match, not even an existing file.
        let missing = exe().with_file_name("no-such-delego-engine.exe");
        let refused = check_server(
            "S-1-5-21-1",
            &missing,
            Ok("S-1-5-21-1".to_string()),
            Ok(exe()),
        );
        assert!(refused.is_err());
    }

    #[test]
    fn the_genuine_server_of_the_user_is_accepted() {
        assert_eq!(
            check_server(
                "S-1-5-21-1",
                &exe(),
                Ok("S-1-5-21-1".to_string()),
                Ok(exe())
            ),
            Ok(())
        );
    }
}
