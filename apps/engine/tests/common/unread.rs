//! A reader for tests whose runs are given no PDF, Word or Excel file (M10 T10.7).

use delego_domain::reading::{Format, Reading};
use delego_tools::documents::{NotRead, ReadsDocuments};

pub struct ReadsNothing;

impl ReadsDocuments for ReadsNothing {
    fn version(&self) -> &str {
        "none"
    }

    fn read(&self, _: Format, _: &[u8]) -> Result<Reading, NotRead> {
        Err(NotRead::Now("this test has no reader".to_string()))
    }
}
