//! A durable count of real effects, readable after a crash.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One line per effect, `<tool>\t<idempotency key>`, appended and synced to disk before the fake
/// tool answers. Several processes may append to the same file.
#[derive(Debug)]
pub struct EffectLog {
    path: PathBuf,
    append: Mutex<()>,
}

impl EffectLog {
    /// Uses the file at `path`; it is created on the first effect.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        EffectLog {
            path: path.into(),
            append: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn record(&self, tool: &str, key: &str) -> io::Result<()> {
        if [tool, key]
            .iter()
            .any(|field| field.is_empty() || field.contains(['\t', '\n', '\r']))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "tool and key must be non-empty and contain no tab or line break",
            ));
        }
        let _guard = self.append.lock().expect("effect log lock");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(format!("{tool}\t{key}\n").as_bytes())?;
        file.sync_all()
    }

    /// Every effect so far, in the order it was recorded.
    pub fn entries(&self) -> Vec<(String, String)> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => panic!("cannot read {}: {error}", self.path.display()),
        };
        text.lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(tool, key)| (tool.to_string(), key.to_string()))
            .collect()
    }

    pub fn count(&self, tool: &str, key: &str) -> usize {
        self.entries()
            .iter()
            .filter(|(t, k)| t == tool && k == key)
            .count()
    }

    pub fn total(&self) -> usize {
        self.entries().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn temp_log(name: &str) -> EffectLog {
        let dir = std::env::temp_dir().join("delego-testkit");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("{name}-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        EffectLog::new(path)
    }

    #[test]
    fn effects_are_counted_per_tool_and_key() {
        let log = temp_log("count");
        assert_eq!(log.total(), 0, "no file yet");
        log.record("fake.a", "k1").expect("record");
        log.record("fake.a", "k1").expect("record");
        log.record("fake.b", "k1").expect("record");
        assert_eq!(log.count("fake.a", "k1"), 2);
        assert_eq!(log.count("fake.b", "k1"), 1);
        assert_eq!(log.count("fake.a", "k2"), 0);
        assert_eq!(log.total(), 3);
        assert_eq!(
            EffectLog::new(log.path()).count("fake.a", "k1"),
            2,
            "a second reader sees the same file"
        );
    }

    #[test]
    fn fields_that_would_corrupt_the_file_are_rejected() {
        let log = temp_log("reject");
        for (tool, key) in [
            ("", "k"),
            ("t", ""),
            ("t\tx", "k"),
            ("t", "k\n"),
            ("t", "k\r"),
        ] {
            assert!(log.record(tool, key).is_err(), "{tool:?} {key:?}");
        }
        assert_eq!(log.total(), 0);
    }
}
