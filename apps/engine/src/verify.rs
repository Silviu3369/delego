//! Who is on the other end of the pipe (security.md §6).
//!
//! Clients check the server before sending anything: first that its token user is the current
//! user (another user can run the same `delego-engine.exe`), then that it is this very
//! executable. Core checks each client: the current user, and an executable of this
//! installation. The client check guards against accidental clients; it is not a boundary
//! against code of the same user, which can start the real executable.

use std::io;
use std::path::{Path, PathBuf};

/// Executables of the installation that may talk to Core.
const CLIENT_EXECUTABLES: &[&str] = &["delego-engine.exe", "delego-desktop.exe", "delego.exe"];

fn normalised(path: &Path) -> Option<String> {
    path.canonicalize()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase())
}

/// Decides on a server from what could be read about it, in the required order.
pub fn check_server(
    own_sid: &str,
    own_exe: &Path,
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
    if normalised(&server_exe).is_none() || normalised(&server_exe) != normalised(own_exe) {
        return Err(format!(
            "the server is not this delego-engine.exe but {}",
            server_exe.display()
        ));
    }
    Ok(())
}

/// Decides on a client: the current user, and an executable of this installation (the
/// directory of `own_exe`).
pub fn check_client(
    own_sid: &str,
    own_exe: &Path,
    client_sid: io::Result<String>,
    client_exe: io::Result<PathBuf>,
) -> Result<(), String> {
    match client_sid {
        Err(error) => return Err(format!("the client's token cannot be read ({error})")),
        Ok(sid) if sid != own_sid => {
            return Err(format!("the client runs as another user ({sid})"));
        }
        Ok(_) => {}
    }
    let client_exe =
        client_exe.map_err(|error| format!("the client's executable cannot be read ({error})"))?;
    let name = client_exe
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let same_dir = normalised(client_exe.parent().unwrap_or(Path::new("")))
        == normalised(own_exe.parent().unwrap_or(Path::new("")));
    if !CLIENT_EXECUTABLES.contains(&name.as_str())
        || !same_dir
        || normalised(&client_exe).is_none()
    {
        return Err(format!(
            "the client is not a Delego executable of this installation but {}",
            client_exe.display()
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

    #[test]
    fn q09_clients_must_be_the_user_and_an_installation_executable() {
        let sid = "S-1-5-21-1";
        assert!(check_client(sid, &exe(), Ok("S-1-5-21-2".to_string()), Ok(exe())).is_err());
        assert!(check_client(sid, &exe(), Err(denied()), Ok(exe())).is_err());
        let foreign = PathBuf::from(r"C:\Windows\System32\cmd.exe");
        assert!(check_client(sid, &exe(), Ok(sid.to_string()), Ok(foreign)).is_err());
        // The test binary itself sits in the right directory but is not a Delego executable.
        assert!(check_client(sid, &exe(), Ok(sid.to_string()), Ok(exe())).is_err());
    }
}
