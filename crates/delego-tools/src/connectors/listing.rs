//! What a source keeps of a listing of its folder (M9 T9.6; ADR-036, 4, 5 and 6). Nothing here
//! names a service or reads the network: a connector turns its service's answer into
//! [`ListedEntry`] values, and this module decides, before any file is read, which files a sync
//! reads, which it skips and why, and whether the listing may be used at all.
//!
//! Invariants protected here:
//! - **Only a usable listing is used.** An entry without a plain id, or a file without a size,
//!   makes the whole listing unusable: the limits are checked on the sizes it gives, and an id may
//!   go into the next request's address (ADR-036, 3 and 6). Above the limits, nothing is used.
//! - **What is kept** is a regular file whose name ends in `.md`, `.txt`, `.csv` or `.json` (any
//!   case), at most 1 MiB, or in `.pdf`, `.docx` or `.xlsx`, at most 16 MiB (ADR-037, 9 and 11),
//!   whose path passes the rules a synced document's name must pass, and that no other path of
//!   the listing equals but for case. Everything else is skipped with its reason
//!   (a link, a submodule, a refused name, two paths that differ only in case, a file too large),
//!   or only counted (a file of another type).
//! - **The bytes are those the listing named:** a file read gives the id the listing named, by
//!   git's own rule ([`git_blob_id`]).

use crate::documents::DocumentType;
use delego_domain::document::Way;
use delego_ledger::{ReadingNow, RemovalReason, SkippedFile, SyncedFileRecord, check_synced_path};
use std::collections::BTreeMap;

/// The most entries a source's folder may have, folders included (ADR-036, 4).
pub const SOURCE_MAX_ENTRIES: usize = 10_000;
/// The most files a source keeps.
pub const SOURCE_MAX_FILES: usize = 1_000;
/// The most bytes a source keeps in all: 256 MiB.
pub const SOURCE_MAX_BYTES: u64 = 256 * 1_048_576;

/// What an entry of a listing is, as the service said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    /// A regular file, executable or not.
    File,
    /// A symbolic link: its content is the path it points to.
    Link,
    /// Another repository's commit.
    Submodule,
}

/// One entry of a whole listing of a source's folder, as the service gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedEntry {
    /// In the folder, with `/`, exactly as the service wrote it.
    pub path: String,
    pub kind: EntryKind,
    /// The service's id of the entry: for a file, its blob id.
    pub id: String,
    /// For a file or a link: its size in bytes.
    pub size: Option<u64>,
}

/// A file of the listing that a sync keeps, if its bytes are text or the reader reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedFile {
    pub path: String,
    /// 40 lowercase hexadecimal digits.
    pub blob_id: String,
    pub size: u64,
    pub kind: DocumentType,
}

/// A whole listing, sorted out (ADR-036, 5). The empty one is a folder's that is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The files to keep, in the listing's order.
    pub files: Vec<ListedFile>,
    /// The files skipped, each with why, in the listing's order.
    pub skipped: Vec<SkippedFile>,
    /// Regular files of other types: only counted.
    pub other_types: usize,
}

/// Why a listing is not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListingRefused {
    /// It cannot be trusted: an id that is not plain, or a file without a size.
    NotRead(String),
    AboveTheLimits(String),
}

/// What a file a source keeps is, by its name: `.md`, `.txt`, `.csv`, `.json`, `.pdf`, `.docx` or
/// `.xlsx`, in any case (ADR-036, 5; ADR-037, 9). Narrower than what a person may add by hand: not
/// `.markdown`.
fn kept_type(path: &str) -> Option<DocumentType> {
    let (_, ending) = path.rsplit_once('.')?;
    match ending.eq_ignore_ascii_case("markdown") {
        true => None,
        false => DocumentType::of(path),
    }
}

/// Whether `id` is a git id that may go into an address as it is: 40 lowercase hexadecimal
/// digits (ADR-036, 3).
pub fn is_git_id(id: &str) -> bool {
    id.len() == 40
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Git's id of a file's bytes: the SHA-1 of `blob <size>`, a null byte, and the bytes. It shows
/// that the bytes are those a listing named, and no more: SHA-1 does not resist a deliberate
/// collision, and Delego's own record of a version stays its SHA-256 (ADR-036, 6).
pub fn git_blob_id(bytes: &[u8]) -> String {
    let mut context = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY);
    context.update(format!("blob {}\0", bytes.len()).as_bytes());
    context.update(bytes);
    context
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Checks that every entry can be trusted, before anything else is looked at.
fn check_entries(entries: &[ListedEntry]) -> Result<(), ListingRefused> {
    for entry in entries {
        if !is_git_id(&entry.id) {
            return Err(ListingRefused::NotRead(
                "the listing gave an id that is not 40 lowercase hexadecimal digits".to_string(),
            ));
        }
        let sized = matches!(entry.kind, EntryKind::File | EntryKind::Link);
        if sized && entry.size.is_none() {
            return Err(ListingRefused::NotRead(
                "the listing gave a file without its size, so its limits cannot be checked"
                    .to_string(),
            ));
        }
    }
    if entries.len() > SOURCE_MAX_ENTRIES {
        return Err(ListingRefused::AboveTheLimits(format!(
            "the folder has {} entries, more than {SOURCE_MAX_ENTRIES}",
            entries.len()
        )));
    }
    Ok(())
}

/// What one file of the listing is to a sync: kept, skipped with a reason, or of another type.
enum Sorted {
    Kept(DocumentType),
    Skipped(RemovalReason),
    OtherType,
}

/// The order of the checks is fixed, so one file always gets one reason.
fn sort_one(entry: &ListedEntry, twins: &BTreeMap<String, usize>) -> Sorted {
    match entry.kind {
        EntryKind::Submodule => return Sorted::Skipped(RemovalReason::Submodule),
        EntryKind::Link => return Sorted::Skipped(RemovalReason::Link),
        EntryKind::Folder | EntryKind::File => {}
    }
    let Some(kind) = kept_type(&entry.path) else {
        return Sorted::OtherType;
    };
    if check_synced_path(&entry.path).is_err() {
        return Sorted::Skipped(RemovalReason::RefusedName);
    }
    if twins.get(&entry.path.to_lowercase()).copied().unwrap_or(0) > 1 {
        return Sorted::Skipped(RemovalReason::SameButCase);
    }
    if entry.size.unwrap_or(u64::MAX) > kind.most(Way::Synced) {
        return Sorted::Skipped(RemovalReason::TooLarge);
    }
    Sorted::Kept(kind)
}

/// Sorts out a whole listing of a source's folder (ADR-036, 4 and 5): refused whole when it
/// cannot be trusted or is above the limits, else the files to keep and those skipped.
pub fn sort_out(entries: &[ListedEntry]) -> Result<Listing, ListingRefused> {
    check_entries(entries)?;
    // Every path but a folder's, in lowercase: two that read the same are both skipped.
    let mut twins: BTreeMap<String, usize> = BTreeMap::new();
    for entry in entries.iter().filter(|e| e.kind != EntryKind::Folder) {
        *twins.entry(entry.path.to_lowercase()).or_default() += 1;
    }
    let mut listing = Listing {
        files: Vec::new(),
        skipped: Vec::new(),
        other_types: 0,
    };
    for entry in entries.iter().filter(|e| e.kind != EntryKind::Folder) {
        match sort_one(entry, &twins) {
            Sorted::Kept(kind) => listing.files.push(ListedFile {
                path: entry.path.clone(),
                blob_id: entry.id.clone(),
                size: entry.size.unwrap_or(0),
                kind,
            }),
            Sorted::Skipped(reason) => listing.skipped.push(SkippedFile {
                path: entry.path.clone(),
                reason,
                refusal: None,
            }),
            Sorted::OtherType => listing.other_types += 1,
        }
    }
    let total: u64 = listing.files.iter().map(|file| file.size).sum();
    if listing.files.len() > SOURCE_MAX_FILES || total > SOURCE_MAX_BYTES {
        return Err(ListingRefused::AboveTheLimits(format!(
            "the folder has {} files to keep, {total} bytes in all; the limits are \
             {SOURCE_MAX_FILES} files and {SOURCE_MAX_BYTES} bytes",
            listing.files.len()
        )));
    }
    Ok(listing)
}

impl Listing {
    /// The files whose bytes a sync must read: those whose blob id is neither the one its
    /// document's latest version holds nor the one last read and refused, as no text or by this
    /// reader (ADR-036, 3; ADR-037, 9). A file whose document is removed but whose bytes are known
    /// is not read again: it comes back as it was.
    pub fn to_read<'a>(
        &'a self,
        known: &[SyncedFileRecord],
        now: ReadingNow<'_>,
    ) -> Vec<&'a ListedFile> {
        let by_path: BTreeMap<&str, &SyncedFileRecord> = known
            .iter()
            .map(|record| (record.path.as_str(), record))
            .collect();
        self.files
            .iter()
            .filter(|file| {
                by_path.get(file.path.as_str()).is_none_or(|record| {
                    record.blob_id.as_deref() != Some(file.blob_id.as_str())
                        && !record.refused(&file.blob_id, now)
                })
            })
            .collect()
    }

    /// Why a file of a source is not kept now, if the listing names it: `None` for a file kept
    /// or not in the listing.
    pub fn skipped_because(&self, path: &str) -> Option<RemovalReason> {
        self.skipped
            .iter()
            .find(|file| file.path == path)
            .map(|file| file.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::OUTSIDE_TEXT_MAX_BYTES;
    use delego_domain::reading::{Format, MAX_FILE, Refusal, Why};
    use delego_ledger::RefusedBy;

    const ID: &str = "0123456789abcdef0123456789abcdef01234567";

    fn file(path: &str, size: u64) -> ListedEntry {
        ListedEntry {
            path: path.to_string(),
            kind: EntryKind::File,
            id: ID.to_string(),
            size: Some(size),
        }
    }

    fn reasons(listing: &Listing) -> Vec<(String, RemovalReason)> {
        listing
            .skipped
            .iter()
            .map(|file| (file.path.clone(), file.reason))
            .collect()
    }

    /// Git's own ids: the empty blob, and one computed by `git hash-object` for "hello\n".
    #[test]
    fn a_blob_id_is_gits() {
        assert_eq!(git_blob_id(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(
            git_blob_id(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }

    #[test]
    fn only_the_seven_names_are_kept_in_any_case() {
        for kept in ["a.md", "b.TXT", "c.Csv", "d/e.json"] {
            let kind = kept_type(kept);
            assert!(matches!(kind, Some(DocumentType::Text(_))), "{kept}");
        }
        for (kept, format) in [
            ("a.pdf", Format::Pdf),
            ("b/c.DOCX", Format::Word),
            ("d.Xlsx", Format::Excel),
        ] {
            assert_eq!(kept_type(kept), Some(DocumentType::File(format)), "{kept}");
        }
        for other in [
            "a.markdown",
            "a.Markdown",
            "a.docm",
            "a.xls",
            "b.html",
            "LICENSE",
            "c.md.exe",
            "d.",
            ".md.png",
        ] {
            assert_eq!(kept_type(other), None, "{other}");
        }
    }

    #[test]
    fn a_git_id_is_forty_lowercase_hexadecimal_digits() {
        assert!(is_git_id(ID));
        for bad in [
            "",
            &ID[..39],
            &format!("{ID}0"),
            &ID.to_uppercase(),
            "../../../../user/repos",
            &format!("{}g", &ID[..39]),
        ] {
            assert!(!is_git_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_listing_with_an_id_that_is_not_plain_or_a_file_without_a_size_is_not_used() {
        let mut bad_id = file("a.md", 1);
        bad_id.id = "../../../../user/repos".to_string();
        assert!(matches!(
            sort_out(&[file("b.md", 1), bad_id]),
            Err(ListingRefused::NotRead(_))
        ));
        let mut no_size = file("a.png", 1);
        no_size.size = None;
        assert!(matches!(
            sort_out(&[no_size]),
            Err(ListingRefused::NotRead(_))
        ));
        let mut folder = file("folder", 1);
        folder.kind = EntryKind::Folder;
        folder.size = None;
        assert!(sort_out(&[folder]).is_ok(), "a folder has no size");
    }

    #[test]
    fn the_limits_hold_on_the_listing() {
        let many: Vec<ListedEntry> = (0..=SOURCE_MAX_ENTRIES)
            .map(|n| file(&format!("bulk/{n}.png"), 1))
            .collect();
        assert!(matches!(
            sort_out(&many),
            Err(ListingRefused::AboveTheLimits(_))
        ));
        assert!(sort_out(&many[..SOURCE_MAX_ENTRIES]).is_ok());
        let files: Vec<ListedEntry> = (0..=SOURCE_MAX_FILES)
            .map(|n| file(&format!("bulk/{n}.md"), 1))
            .collect();
        assert!(matches!(
            sort_out(&files),
            Err(ListingRefused::AboveTheLimits(_))
        ));
        assert!(sort_out(&files[..SOURCE_MAX_FILES]).is_ok());
        // ADR-037 (11): 256 MiB in all, as texts or as files.
        let large = |count: u64, ending: &str, size: u64| -> Vec<ListedEntry> {
            (0..count)
                .map(|n| file(&format!("bulk/{n}.{ending}"), size))
                .collect()
        };
        for (most, ending, size) in [
            (256, "md", OUTSIDE_TEXT_MAX_BYTES),
            (16, "pdf", MAX_FILE as u64),
        ] {
            assert!(sort_out(&large(most, ending, size)).is_ok(), "{ending}");
            assert!(
                matches!(
                    sort_out(&large(most + 1, ending, size)),
                    Err(ListingRefused::AboveTheLimits(_))
                ),
                "{ending}"
            );
        }
    }

    #[test]
    fn each_file_gets_one_reason_in_a_fixed_order() {
        let mut link = file("Policy.md", 4);
        link.kind = EntryKind::Link;
        let mut submodule = file("shared.md", 0);
        submodule.kind = EntryKind::Submodule;
        submodule.size = None;
        let listing = sort_out(&[
            link,
            file("policy.md", 4),
            submodule,
            file("big.md", OUTSIDE_TEXT_MAX_BYTES + 1),
            file("limit.md", OUTSIDE_TEXT_MAX_BYTES),
            file("big.docx", MAX_FILE as u64 + 1),
            file("limit.docx", MAX_FILE as u64),
            file("aux.md", 1),
            file("a\\b.md", 1),
            file("logo.png", 1),
        ])
        .expect("used");
        assert_eq!(
            reasons(&listing),
            [
                ("Policy.md".to_string(), RemovalReason::Link),
                ("policy.md".to_string(), RemovalReason::SameButCase),
                ("shared.md".to_string(), RemovalReason::Submodule),
                ("big.md".to_string(), RemovalReason::TooLarge),
                ("big.docx".to_string(), RemovalReason::TooLarge),
                ("aux.md".to_string(), RemovalReason::RefusedName),
                ("a\\b.md".to_string(), RemovalReason::RefusedName),
            ]
        );
        let kept: Vec<&str> = listing.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(kept, ["limit.md", "limit.docx"]);
        assert_eq!(listing.other_types, 1);
        assert_eq!(
            listing.skipped_because("policy.md"),
            Some(RemovalReason::SameButCase)
        );
        assert_eq!(listing.skipped_because("limit.md"), None);
    }

    #[test]
    fn a_file_is_read_only_when_its_bytes_are_not_known() {
        let listing = sort_out(&[file("same.md", 1), file("new.md", 1), file("refused.md", 1)])
            .expect("used");
        let record = |path: &str, blob: Option<&str>, refused: Option<&str>| SyncedFileRecord {
            path: path.to_string(),
            blob_id: blob.map(str::to_string),
            refused_blob_id: refused.map(str::to_string),
            refused_by: None,
            source_id: None,
            removed: None,
        };
        let other = "1".repeat(40);
        let known = [
            record("same.md", Some(ID), None),
            record("refused.md", Some(&other), Some(ID)),
            record("new.md", Some(&other), None),
        ];
        let read: Vec<&str> = listing
            .to_read(&known, NOW)
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        assert_eq!(read, ["new.md"]);
        assert_eq!(listing.to_read(&[], NOW).len(), 3);
    }

    /// The reader of these tests, at a routine's sync.
    const NOW: ReadingNow<'_> = ReadingNow {
        reader: "2",
        person: false,
    };

    /// ADR-037 (9): what a reader refused, another reads.
    #[test]
    fn q29_a_file_another_reader_refused_is_read_again() {
        let listing = sort_out(&[file("a.pdf", 1), file("b.pdf", 1)]).expect("used");
        let refused = |path: &str, reader: &str, why: Why| SyncedFileRecord {
            path: path.to_string(),
            blob_id: None,
            refused_blob_id: Some(ID.to_string()),
            refused_by: Some(RefusedBy {
                refusal: Refusal { why, at: None },
                reader: reader.to_string(),
            }),
            source_id: None,
            removed: None,
        };
        let read = |known: &[SyncedFileRecord], person: bool| -> Vec<String> {
            listing
                .to_read(known, ReadingNow { person, ..NOW })
                .iter()
                .map(|file| file.path.clone())
                .collect()
        };
        let known = [
            refused("a.pdf", "1", Why::Scanned),
            refused("b.pdf", "2", Why::Scanned),
        ];
        assert_eq!(read(&known, false), ["a.pdf"]);
        assert_eq!(read(&known, true), ["a.pdf"], "whoever asks");
        // One on which the same reader failed is worth another try, when a person asks.
        let failed = [
            refused("a.pdf", "2", Why::ReaderFailed),
            refused("b.pdf", "2", Why::Scanned),
        ];
        assert!(read(&failed, false).is_empty());
        assert_eq!(read(&failed, true), ["a.pdf"]);
    }
}
