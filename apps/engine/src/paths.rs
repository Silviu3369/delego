//! Where Core, the worker and `ctl` keep their files, and the pipe name (security.md §6).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The data directory and the log directory of one Delego installation (or one test).
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    pub fn database(&self) -> PathBuf {
        self.data.join("delego.db")
    }

    /// Where the user adds external files for `inbox.read` (T2.14).
    pub fn inbox(&self) -> PathBuf {
        self.data.join("inbox")
    }

    pub fn pipe_name_file(&self) -> PathBuf {
        self.data.join("run").join("pipe-name")
    }

    /// The effect log of the fake tools of a development worker.
    #[cfg_attr(not(feature = "dev-fakes"), allow(dead_code))]
    pub fn dev_effects_log(&self) -> PathBuf {
        self.data.join("dev-effects.log")
    }
}

/// The pipe name Core created, as `ctl` and the worker read it.
pub fn read_pipe_name(paths: &Paths) -> io::Result<String> {
    let text = std::fs::read_to_string(paths.pipe_name_file())?;
    Ok(text.trim().to_string())
}

/// The pipe name: `\\.\pipe\delego-<user SID>-<random>`. The random part (two UUIDv4 from the
/// operating system's random source, 244 random bits) is made on the first start and kept, so
/// a name cannot be derived from the SID alone and taken first by someone else.
pub fn create_or_read_pipe_name(paths: &Paths, user_sid: &str) -> io::Result<String> {
    let file = paths.pipe_name_file();
    if let Ok(name) = read_pipe_name(paths)
        && !name.is_empty()
    {
        return Ok(name);
    }
    create_dir(file.parent().unwrap_or(Path::new(".")))?;
    let random = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let name = format!(r"\\.\pipe\delego-{user_sid}-{random}");
    let mut handle = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)?;
    handle.write_all(name.as_bytes())?;
    handle.sync_all()?;
    Ok(name)
}

fn create_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)
}
