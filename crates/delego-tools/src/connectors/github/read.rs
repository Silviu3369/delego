//! The repository connector's read side (M9 T9.6; ADR-036, 2 to 6 and 11): what a sync of a source
//! asks GitHub, one request at a time. Facts from GitHub's REST documentation, read and confirmed
//! on 20 Dec 2026 (`sources.md`).
//!
//! Invariants protected here:
//! - **Only `GET`.** Every request goes through [`Reading::get`], which can build no other method.
//!   A sync has no external effect.
//! - **One request at a time, each allowed first.** A [`Reading`] is borrowed mutably for each
//!   request, and asks Core's check before each one (the source and its account still active, the
//!   account waiting for nothing).
//! - **Only the commit the branch named.** The folder, its listing and its files are read by the
//!   ids a checked answer gave ([`HeadAt`], [`FolderTree`], [`ListedFile`]), never by a name: a
//!   branch that moves during a sync is caught by the next one. An id goes into an address only
//!   when it is 40 lowercase hexadecimal digits. The source's folder is compared with the entries
//!   and never put in an address.
//! - **No redirect is followed**, so the token never goes elsewhere: a redirect is an answer, and
//!   it says the repository may have been renamed.
//! - **Bounded answers.** Each answer hoped for is read up to its own limit, a file's up to the
//!   size the listing named, and its bytes must give the id the listing named. Any other answer is
//!   read up to [`ERROR_ANSWER_BYTES`], so a limit that names itself only in its message is seen.
//!   Answers are read into the fields the documentation names, never into a generic value, so a
//!   hostile answer costs little more memory than its size.
//! - **The token** goes only in the `Authorization` header, and into no stop, detail or log. No
//!   text of the service's answers goes into a detail either: each stop says what happened in
//!   Delego's own words.

use super::check_repository;
use crate::connectors::listing::{
    EntryKind, ListedEntry, ListedFile, Listing, ListingRefused, git_blob_id, is_git_id, sort_out,
};
use crate::documents::DocumentType;
use delego_domain::{Clock, Locality, Timestamp};
use delego_ledger::{SyncEnd, SyncStop};
#[cfg(feature = "dev-fakes")]
use delego_models::egress::Lookup;
use delego_models::egress::{
    EgressError, EgressLimits, EgressRules, HttpClient, HttpRequest, Method, SystemLookup,
};
use delego_secrets::Secret;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

/// GitHub's REST API.
const API: &str = "https://api.github.com";
/// The API version the connector pins, as for publishing.
const API_VERSION: &str = "2026-03-10";
const JSON: &str = "application/vnd.github+json";
/// A blob's bytes as they are, not in Base64.
const RAW: &str = "application/vnd.github.raw+json";
/// The largest answer for a branch or a repository.
const SMALL_ANSWER_BYTES: usize = 1_048_576;
/// The largest answer for a folder's tree: a listing of 10,000 entries is far smaller, and the
/// service's own limit for a whole tree is 7 MB.
pub const TREE_ANSWER_BYTES: usize = 16 * 1_048_576;
/// The largest answer other than the one hoped for (an error, a limit), whatever was asked.
pub const ERROR_ANSWER_BYTES: usize = 65_536;

// The answers' fields as the service's documentation names them (`sources.md`); any other field
// is skipped while it is read, and an answer without these fields is not read.

#[derive(Deserialize)]
struct BranchAnswer {
    commit: BranchCommit,
}

#[derive(Deserialize)]
struct BranchCommit {
    sha: String,
    commit: CommitAnswer,
}

#[derive(Deserialize)]
struct CommitAnswer {
    tree: IdAnswer,
}

#[derive(Deserialize)]
struct IdAnswer {
    sha: String,
}

#[derive(Deserialize)]
struct RepositoryAnswer {
    id: u64,
}

#[derive(Deserialize)]
struct TreeAnswer {
    sha: String,
    truncated: Option<bool>,
    tree: Vec<TreeEntryAnswer>,
}

#[derive(Deserialize)]
struct TreeEntryAnswer {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct MessageAnswer {
    message: Option<String>,
}

/// The egress limits of a sync's requests: no redirect, answers within a minute.
pub fn reader_limits() -> EgressLimits {
    EgressLimits {
        connect: Duration::from_secs(10),
        first_byte: Duration::from_secs(60),
        idle: Duration::from_secs(60),
        total: Duration::from_secs(120),
        max_request_bytes: 1024,
        // A bound behind each request's own, which is smaller.
        max_response_bytes: 2 * TREE_ANSWER_BYTES,
        max_redirects: 0,
    }
}

/// Why a sync stops, in Delego's words: with the time the service named when it was a rate limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadStop {
    pub because: SyncStop,
    /// A sentence that holds no token and no text of the service's.
    pub detail: String,
    /// For a rate limit: the time the service named, if it named one.
    pub until: Option<Timestamp>,
}

impl ReadStop {
    pub fn new(because: SyncStop, detail: impl Into<String>) -> ReadStop {
        ReadStop {
            because,
            detail: detail.into(),
            until: None,
        }
    }
}

impl From<ReadStop> for SyncEnd {
    fn from(stop: ReadStop) -> SyncEnd {
        if stop.because == SyncStop::RateLimited {
            SyncEnd::RateLimited {
                until: stop.until,
                detail: stop.detail,
            }
        } else {
            SyncEnd::Incomplete {
                because: stop.because,
                detail: stop.detail,
            }
        }
    }
}

/// What the branch's head is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// The branch is where the sync that sent the `etag` left it (304).
    NotModified,
    At(HeadAt),
}

/// The commit a branch named, and its root folder: everything after is read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadAt {
    commit_id: String,
    tree_id: String,
    etag: Option<String>,
}

impl HeadAt {
    pub fn commit_id(&self) -> &str {
        &self.commit_id
    }

    /// The branch's `etag`, for the next sync's conditional request.
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }
}

/// A source's folder in the commit a branch named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderTree {
    tree_id: String,
}

impl FolderTree {
    /// When it is the last complete sync's, nothing in the folder changed.
    pub fn tree_id(&self) -> &str {
        &self.tree_id
    }
}

/// A file's bytes, checked against the listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRead {
    pub bytes: Vec<u8>,
    /// The text of a text file; `None` when it is not UTF-8, and for a file the reader opens.
    pub text: Option<String>,
}

/// The read side of the repository connector.
pub struct RepositoryReader {
    client: HttpClient,
    api: String,
    clock: Arc<dyn Clock>,
}

/// What was asked, for what a refusal means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Branch,
    Repository,
    Tree,
    Blob,
}

impl Asked {
    fn what(self) -> &'static str {
        match self {
            Asked::Branch => "the branch",
            Asked::Repository => "the repository",
            Asked::Tree => "a folder",
            Asked::Blob => "a file",
        }
    }
}

/// One answer, its body read up to a limit.
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    /// `None` when it was larger than the limit asked for.
    body: Option<Vec<u8>>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    }

    /// A whole answer read into the fields of `T`; `None` when it is not whole or not of that
    /// shape.
    fn read<T: for<'de> Deserialize<'de>>(&self) -> Option<T> {
        serde_json::from_slice(self.body.as_deref()?).ok()
    }
}

impl RepositoryReader {
    /// The reader as Delego runs it: HTTPS to GitHub's API on the internet only.
    pub fn new(clock: Arc<dyn Clock>) -> Result<Self, String> {
        let rules = EgressRules::https(&[Locality::Remote]);
        let client = HttpClient::new(rules, reader_limits(), Arc::new(SystemLookup))
            .map_err(|error| error.to_string())?;
        Ok(RepositoryReader {
            client,
            api: API.to_string(),
            clock,
        })
    }

    /// The same reader against another API address with its own rules, limits and name
    /// resolution: development builds and tests only (a fake repository on loopback).
    #[cfg(feature = "dev-fakes")]
    pub fn with_api(
        api: &str,
        rules: EgressRules,
        limits: EgressLimits,
        lookup: Arc<dyn Lookup>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        let client = HttpClient::new(rules, limits, lookup).map_err(|error| error.to_string())?;
        Ok(RepositoryReader {
            client,
            api: api.trim_end_matches('/').to_string(),
            clock,
        })
    }

    /// A sync's reading of `repository` (`owner/name`) with `token`; `known_id` is the
    /// repository's own id, when an earlier sync recorded it. `allowed` is asked before each
    /// request; a stop it answers ends the reading there, with nothing sent.
    pub fn reading<'a>(
        &'a self,
        repository: &str,
        known_id: Option<&str>,
        token: &'a Secret,
        allowed: &'a (dyn Fn() -> Result<(), ReadStop> + Send + Sync),
    ) -> Result<Reading<'a>, ReadStop> {
        check_repository(repository).map_err(|reason| ReadStop::new(SyncStop::Failed, reason))?;
        Ok(Reading {
            reader: self,
            repository: repository.to_string(),
            known_id: known_id.map(str::to_string),
            token,
            allowed,
            requests: 0,
        })
    }
}

/// One sync's requests, one after another.
pub struct Reading<'a> {
    reader: &'a RepositoryReader,
    repository: String,
    /// The repository's own id, as an earlier sync recorded it.
    known_id: Option<String>,
    token: &'a Secret,
    allowed: &'a (dyn Fn() -> Result<(), ReadStop> + Send + Sync),
    requests: u32,
}

/// A branch's name as one part of an address: every byte but letters, digits and `-._~` written
/// as `%XX`, so `/` and anything else stay inside it.
fn encode_part(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// A git id from an answer, if it may go into an address.
fn git_id(id: String) -> Option<String> {
    is_git_id(&id).then_some(id)
}

/// An `etag` the next sync may send back: at most 256 visible ASCII characters. Any other is not
/// kept, and the next sync lists the folder instead of asking whether the branch moved.
fn plain_etag(value: &str) -> Option<String> {
    let plain =
        !value.is_empty() && value.len() <= 256 && value.bytes().all(|b| b.is_ascii_graphic());
    plain.then(|| value.to_string())
}

fn not_read(what: &str) -> ReadStop {
    ReadStop::new(
        SyncStop::AnswerNotRead,
        format!("the service's answer for {what} could not be read"),
    )
}

/// What a failure of the egress client means for a sync: nothing it read is used.
fn egress_stop(error: &EgressError) -> ReadStop {
    let detail = match error {
        EgressError::Refused(_) => "refused by Delego's egress rules".to_string(),
        EgressError::Config(_) => "the request could not be made".to_string(),
        EgressError::TooLarge(_) => "the service's answer was too large".to_string(),
        EgressError::Timeout(phase) => format!("no answer in time ({phase})"),
        EgressError::Transport(_) => "the connection to the service failed".to_string(),
    };
    ReadStop::new(SyncStop::Failed, detail)
}

impl Reading<'_> {
    /// How many requests this reading sent.
    pub fn requests(&self) -> u32 {
        self.requests
    }

    /// The one way a request is sent: `GET`, after Core's check, with the token in the
    /// `Authorization` header only. The answer hoped for (200) is read up to `max` bytes, any
    /// other up to [`ERROR_ANSWER_BYTES`].
    async fn get(
        &mut self,
        path: &str,
        accept: &str,
        etag: Option<&str>,
        max: usize,
    ) -> Result<Answer, ReadStop> {
        (self.allowed)()?;
        let mut headers = vec![
            ("Accept".to_string(), accept.to_string()),
            (
                "Authorization".to_string(),
                format!("Bearer {}", self.token.expose()),
            ),
            ("X-GitHub-Api-Version".to_string(), API_VERSION.to_string()),
        ];
        if let Some(etag) = etag {
            headers.push(("If-None-Match".to_string(), etag.to_string()));
        }
        let request = HttpRequest {
            method: Method::Get,
            url: format!("{}/repos/{}{path}", self.reader.api, self.repository),
            headers,
            body: Vec::new(),
        };
        self.requests += 1;
        let mut response = self
            .reader
            .client
            .send(request)
            .await
            .map_err(|error| egress_stop(&error))?;
        let max = if response.status == 200 {
            max
        } else {
            ERROR_ANSWER_BYTES
        };
        let mut body = Vec::new();
        let mut over = false;
        while let Some(chunk) = response
            .next_chunk()
            .await
            .map_err(|error| egress_stop(&error))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > max {
                over = true;
                break;
            }
        }
        Ok(Answer {
            status: response.status,
            headers: response.headers.clone(),
            body: (!over).then_some(body),
        })
    }

    /// Whether an answer is a rate limit (ADR-036, 11): 429; or 403 with `retry-after`, with no
    /// requests left, or whose message names a rate limit.
    fn is_rate_limit(answer: &Answer) -> bool {
        let names_it = || {
            answer
                .read::<MessageAnswer>()
                .and_then(|body| body.message)
                .is_some_and(|message| message.to_ascii_lowercase().contains("rate limit"))
        };
        answer.status == 429
            || (answer.status == 403
                && (answer.header("retry-after").is_some()
                    || answer.header("x-ratelimit-remaining") == Some("0")
                    || names_it()))
    }

    /// The time a rate limit names (ADR-036, 11, as Silviu made it precise on 20 Dec 2026):
    /// `retry-after` seconds from now; else, when no request is left, `x-ratelimit-reset`;
    /// else none, and the ledger's wait doubles.
    fn limit_until(&self, answer: &Answer) -> Option<Timestamp> {
        let seconds = |name: &str| answer.header(name)?.parse::<i64>().ok();
        if let Some(after) = seconds("retry-after") {
            let now = self.reader.clock.now();
            return Some(
                now.checked_add_millis(after.saturating_mul(1_000))
                    .unwrap_or(Timestamp::from_unix_millis(i64::MAX)),
            );
        }
        if answer.header("x-ratelimit-remaining") == Some("0") {
            let reset = seconds("x-ratelimit-reset")?;
            return Some(Timestamp::from_unix_millis(reset.saturating_mul(1_000)));
        }
        None
    }

    /// What an answer that is not the one hoped for means (ADR-036, 11).
    fn refused(&self, answer: &Answer, asked: Asked) -> ReadStop {
        let status = answer.status;
        if Self::is_rate_limit(answer) {
            return ReadStop {
                because: SyncStop::RateLimited,
                detail: format!(
                    "the service's rate limit ({status}): nothing more is sent until it allows"
                ),
                until: self.limit_until(answer),
            };
        }
        let account = |detail: String| ReadStop::new(SyncStop::Account, detail);
        match (status, asked) {
            (401, _) => account(
                "the service refused the account's token (401): it may have expired or been \
                 revoked; enter a new token in Connections, Accounts"
                    .to_string(),
            ),
            (403, _) => account(
                "the account's token may not read this repository (403): it needs Contents: read \
                 and Metadata: read; enter a token that has them in Connections, Accounts"
                    .to_string(),
            ),
            (404, Asked::Repository) => account(format!(
                "the service does not show the repository {} to this token (404): enter a token \
                 that can see it in Connections, Accounts",
                self.repository
            )),
            // Asked of a request that sent no `etag`: not an answer a sync can read.
            (304, _) => not_read(asked.what()),
            (300..=399, Asked::Branch) => ReadStop::new(
                SyncStop::Failed,
                format!(
                    "the service answered with a redirect ({status}), which a sync does not \
                     follow: the branch or the repository {} may have been renamed or moved",
                    self.repository
                ),
            ),
            (300..=399, _) => ReadStop::new(
                SyncStop::Failed,
                format!(
                    "the service answered with a redirect ({status}), which a sync does not \
                     follow: the repository {} may have been renamed or moved",
                    self.repository
                ),
            ),
            _ => ReadStop::new(
                SyncStop::Failed,
                format!(
                    "the service answered {status} when asked for {}",
                    asked.what()
                ),
            ),
        }
    }

    /// The branch's head (ADR-036, 3.1): with the last complete sync's `etag`, one request that
    /// may answer "unchanged". A branch that is not there while the repository answers stops the
    /// sync as `BRANCH_GONE`; one the token cannot see, as an account failure.
    pub async fn head(&mut self, branch: &str, etag: Option<&str>) -> Result<Head, ReadStop> {
        // `.` and `..` would leave their part of the address once it is normalised.
        if matches!(branch, "" | "." | "..") {
            return Err(ReadStop::new(
                SyncStop::Failed,
                "the source's branch cannot be one part of an address",
            ));
        }
        let path = format!("/branches/{}", encode_part(branch));
        let answer = self.get(&path, JSON, etag, SMALL_ANSWER_BYTES).await?;
        match answer.status {
            304 if etag.is_some() => Ok(Head::NotModified),
            304 => Err(not_read("the branch")),
            200 => {
                let body: BranchAnswer = answer.read().ok_or_else(|| not_read("the branch"))?;
                let commit_id = git_id(body.commit.sha);
                let tree_id = git_id(body.commit.commit.tree.sha);
                let (Some(commit_id), Some(tree_id)) = (commit_id, tree_id) else {
                    return Err(not_read("the branch"));
                };
                Ok(Head::At(HeadAt {
                    commit_id,
                    tree_id,
                    etag: answer.header("etag").and_then(plain_etag),
                }))
            }
            404 => {
                // The branch, or the repository? Only the repository's answer tells, compared
                // with the id an earlier sync recorded.
                self.repository().await?;
                Err(ReadStop::new(
                    SyncStop::BranchGone,
                    format!("the branch {branch} is not in the repository"),
                ))
            }
            _ => Err(self.refused(&answer, Asked::Branch)),
        }
    }

    /// The repository's own id (ADR-036, 3.2). When an earlier sync recorded one, another id is
    /// another repository under the same name: refused.
    pub async fn repository(&mut self) -> Result<String, ReadStop> {
        let id = self.repository_id().await?;
        let expected = self.known_id.as_deref();
        if expected.is_some_and(|expected| expected != id) {
            return Err(ReadStop::new(
                SyncStop::AnotherRepository,
                format!(
                    "the repository named {} is not the one this source read: it was deleted or \
                     renamed, and another one has its name",
                    self.repository
                ),
            ));
        }
        Ok(id)
    }

    async fn repository_id(&mut self) -> Result<String, ReadStop> {
        let answer = self.get("", JSON, None, SMALL_ANSWER_BYTES).await?;
        if answer.status != 200 {
            return Err(self.refused(&answer, Asked::Repository));
        }
        let body: RepositoryAnswer = answer.read().ok_or_else(|| not_read("the repository"))?;
        if body.id == 0 {
            return Err(not_read("the repository"));
        }
        Ok(body.id.to_string())
    }

    /// One tree, whole: its entries as the service gave them.
    async fn tree(&mut self, id: &str, recursive: bool) -> Result<Vec<TreeEntryAnswer>, ReadStop> {
        let path = if recursive {
            format!("/git/trees/{id}?recursive=1")
        } else {
            format!("/git/trees/{id}")
        };
        let answer = self.get(&path, JSON, None, TREE_ANSWER_BYTES).await?;
        if answer.status != 200 {
            return Err(self.refused(&answer, Asked::Tree));
        }
        let Some(body) = answer.body.as_ref() else {
            return Err(ReadStop::new(
                SyncStop::AboveTheLimits,
                format!("a listing of the folder is larger than {TREE_ANSWER_BYTES} bytes"),
            ));
        };
        let body: TreeAnswer = serde_json::from_slice(body).map_err(|_| not_read("a folder"))?;
        // The answer is about the tree asked for, and says whether it is whole.
        if body.sha != id {
            return Err(not_read("a folder"));
        }
        match body.truncated {
            Some(false) => {}
            Some(true) => {
                return Err(ReadStop::new(
                    SyncStop::ListingNotWhole,
                    "the service gave a listing of the folder that is not whole",
                ));
            }
            None => return Err(not_read("a folder")),
        }
        Ok(body.tree)
    }

    /// The source's folder in the commit `head` named, one level at a time from its root
    /// (ADR-036, 3.3); `None` when it is not there. The folder's name is compared with the
    /// entries, never put in an address. An empty folder is the repository's root.
    pub async fn folder(
        &mut self,
        head: &HeadAt,
        folder: &str,
    ) -> Result<Option<FolderTree>, ReadStop> {
        let mut tree_id = head.tree_id.clone();
        if folder.is_empty() {
            return Ok(Some(FolderTree { tree_id }));
        }
        if folder.split('/').any(str::is_empty) {
            return Err(ReadStop::new(
                SyncStop::Failed,
                "the source's folder has an empty part",
            ));
        }
        for part in folder.split('/') {
            let entries = self.tree(&tree_id, false).await?;
            let named: Vec<&TreeEntryAnswer> =
                entries.iter().filter(|entry| entry.path == part).collect();
            match named.as_slice() {
                [] => return Ok(None),
                [entry] if entry.kind == "tree" => {
                    tree_id = git_id(entry.sha.clone()).ok_or_else(|| not_read("a folder"))?;
                }
                // A file or a submodule where the folder was: the folder is not there.
                [_] => return Ok(None),
                _ => return Err(not_read("a folder")),
            }
        }
        Ok(Some(FolderTree { tree_id }))
    }

    /// The folder's whole listing (ADR-036, 3.4), sorted out: refused when it is not whole, above
    /// the limits, or not to be trusted, before any file is read.
    pub async fn listing(&mut self, folder: &FolderTree) -> Result<Listing, ReadStop> {
        let entries = self.tree(&folder.tree_id, true).await?;
        let entries: Vec<ListedEntry> = entries
            .into_iter()
            .map(listed_entry)
            .collect::<Option<_>>()
            .ok_or_else(|| not_read("the folder's listing"))?;
        sort_out(&entries).map_err(|refused| match refused {
            ListingRefused::NotRead(detail) => ReadStop::new(SyncStop::AnswerNotRead, detail),
            ListingRefused::AboveTheLimits(detail) => {
                ReadStop::new(SyncStop::AboveTheLimits, detail)
            }
        })
    }

    /// A file's bytes (ADR-036, 3.5 and 6), read by the id the listing named: they must have the
    /// size it named and give that id, or the sync stops and the file stays as it was.
    pub async fn file(&mut self, file: &ListedFile) -> Result<FileRead, ReadStop> {
        // Checked by `sort_out` already; checked again here, where it goes into an address.
        if !is_git_id(&file.blob_id) {
            return Err(not_read("a file"));
        }
        let path = format!("/git/blobs/{}", file.blob_id);
        let max = usize::try_from(file.size).unwrap_or(usize::MAX);
        let answer = self.get(&path, RAW, None, max).await?;
        if answer.status != 200 {
            return Err(self.refused(&answer, Asked::Blob));
        }
        // The file's path is the repository's text: the detail leaves it out.
        let not_listed = || {
            ReadStop::new(
                SyncStop::NotWhatWasListed,
                "the bytes the service gave for a file are not those its listing named",
            )
        };
        let bytes = answer.body.ok_or_else(not_listed)?;
        if bytes.len() as u64 != file.size || git_blob_id(&bytes) != file.blob_id {
            return Err(not_listed());
        }
        // Any other file is the reader's to open.
        let text = match file.kind {
            DocumentType::Text(_) => String::from_utf8(bytes.clone()).ok(),
            DocumentType::File(_) => None,
        };
        Ok(FileRead { bytes, text })
    }
}

/// One entry of a listing, if it is one the service documents: a folder, a regular file (also an
/// executable one), a link, or a submodule.
fn listed_entry(entry: TreeEntryAnswer) -> Option<ListedEntry> {
    let kind = match (entry.kind.as_str(), entry.mode.as_str()) {
        ("tree", "040000") => EntryKind::Folder,
        ("blob", "100644" | "100755" | "100664") => EntryKind::File,
        ("blob", "120000") => EntryKind::Link,
        ("commit", "160000") => EntryKind::Submodule,
        _ => return None,
    };
    Some(ListedEntry {
        path: entry.path,
        kind,
        id: entry.sha,
        size: entry.size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// An entry as the service's JSON gives it, or `None` when it is not of the documented shape.
    fn entry_of(value: Value) -> Option<ListedEntry> {
        listed_entry(serde_json::from_value(value).ok()?)
    }

    #[test]
    fn a_branch_is_one_part_of_an_address() {
        assert_eq!(encode_part("main"), "main");
        assert_eq!(encode_part("release/1.90"), "release%2F1.90");
        assert_eq!(encode_part("a b#c?d%e&f"), "a%20b%23c%3Fd%25e%26f");
        assert_eq!(encode_part("été"), "%C3%A9t%C3%A9");
    }

    #[test]
    fn only_a_plain_etag_is_kept() {
        assert_eq!(plain_etag("W/\"ab12\"").as_deref(), Some("W/\"ab12\""));
        assert_eq!(plain_etag("\"x\"").as_deref(), Some("\"x\""));
        for odd in ["", "W/\"a b\"", "\"é\"", "\"a\tb\"", &"x".repeat(257)] {
            assert_eq!(plain_etag(odd), None, "{odd}");
        }
        assert!(plain_etag(&"x".repeat(256)).is_some());
    }

    #[test]
    fn only_documented_entries_are_read() {
        let entry = |kind: &str, mode: &str| json!({"path": "a.md", "type": kind, "mode": mode, "sha": "x", "size": 1});
        assert_eq!(
            entry_of(entry("blob", "100755")).map(|e| e.kind),
            Some(EntryKind::File)
        );
        assert_eq!(
            entry_of(entry("blob", "120000")).map(|e| e.kind),
            Some(EntryKind::Link)
        );
        for (kind, mode) in [
            ("blob", "160000"),
            ("tree", "100644"),
            ("commit", "100644"),
            ("blob", "100600"),
            ("tag", "100644"),
        ] {
            assert_eq!(entry_of(entry(kind, mode)), None, "{kind} {mode}");
        }
        let mut odd_size = entry("blob", "100644");
        odd_size["size"] = json!("12");
        assert_eq!(entry_of(odd_size), None);
        let mut no_size = entry("blob", "100644");
        no_size.as_object_mut().expect("object").remove("size");
        assert_eq!(entry_of(no_size).map(|e| e.size), Some(None));
    }
}
