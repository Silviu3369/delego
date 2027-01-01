//! The reader of PDF, Word and Excel files, for the tests that start Core and give it such a
//! file (M10 T10.7).

use delego_win::reader::PROGRAM;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Builds the reader beside the engine these tests start, where Core and the worker look for it.
/// Cargo builds another package's program only with that package, and one left by an earlier
/// build would be another reader than this source's.
pub fn reader_beside_core() {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let engine = Path::new(env!("CARGO_BIN_EXE_delego-engine"));
        let beside = engine.parent().expect("its folder");
        let mut build = Command::new(env!("CARGO"));
        build
            .args(["build", "-q", "-p", PROGRAM.trim_end_matches(".exe")])
            .arg("--target-dir")
            .arg(beside.parent().expect("the target folder"));
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        let built = build.status().expect("cargo");
        assert!(
            built.success() && beside.join(PROGRAM).is_file(),
            "the reader was not built"
        );
    });
}

/// A file of W7 (fixtures/w7/README.md).
pub fn w7(folder: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/w7")
        .join(folder)
        .join(name)
}
