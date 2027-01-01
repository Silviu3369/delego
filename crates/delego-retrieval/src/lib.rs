//! Scoped full-text retrieval and bounded passage selection (architecture.md §13.4, M2 T2.13).
//!
//! Invariants protected here:
//! - Authorisation comes before search: the scope (workspace, highest data class the run may
//!   read, optionally a set of sources) is part of the search query itself, so a document
//!   outside it is never retrieved, even when it matches best, and never takes a place in the
//!   result limit. Secret data is never retrievable for a model, whatever the scope says.
//! - Authorisation comes again before materialisation: each hit is checked against the scope
//!   once more when its text is read, so a source that left the scope in between is dropped.
//! - Only the latest version of a source is searched, and nothing of a document removed from its
//!   source (ADR-036, 7).
//! - The query is reduced to plain words: search syntax in a model's or user's text cannot
//!   change what the query does.
//! - Passages are packed in rank order within a token budget.

use delego_domain::document::{LeftUnread, PassagePlace};
use delego_domain::reading::{Format, Mark, Part, Place, Reading};
use delego_domain::{DataClass, WorkspaceId};
use delego_storage::documents::{
    NOT_REMOVED, NewPassage, kept_reading, passage_place, record_passages,
};
use delego_storage::rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use delego_storage::{Database, StorageError};
use std::collections::BTreeSet;
use std::fmt;

/// The longest passage, in bytes.
pub const MAX_PASSAGE_BYTES: usize = 1200;
/// The most words of a query that are searched.
const MAX_QUERY_WORDS: usize = 32;

#[derive(Debug)]
pub enum RetrievalError {
    Storage(StorageError),
}

impl fmt::Display for RetrievalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RetrievalError::Storage(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for RetrievalError {}

impl From<StorageError> for RetrievalError {
    fn from(error: StorageError) -> Self {
        RetrievalError::Storage(error)
    }
}

impl From<delego_storage::rusqlite::Error> for RetrievalError {
    fn from(error: delego_storage::rusqlite::Error) -> Self {
        RetrievalError::Storage(StorageError::Sqlite(error))
    }
}

/// A token estimate without a tokenizer: about four bytes a token, rounded up.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}

/// Splits text into passages: paragraphs (separated by blank lines), and a paragraph longer
/// than [`MAX_PASSAGE_BYTES`] at the last space before the limit (or at the limit, on a
/// character boundary).
pub fn passages_of(text: &str) -> Vec<String> {
    let mut passages = Vec::new();
    for paragraph in text.replace("\r\n", "\n").split("\n\n") {
        let mut rest = paragraph.trim();
        while !rest.is_empty() {
            if rest.len() <= MAX_PASSAGE_BYTES {
                passages.push(rest.to_string());
                break;
            }
            let cut = cut_at(rest);
            passages.push(rest[..cut].trim().to_string());
            rest = rest[cut..].trim_start();
        }
    }
    passages
}

/// Where a text longer than [`MAX_PASSAGE_BYTES`] is cut: at the last space before the limit
/// that does not stand inside a word a line cut, else at the limit, on a character boundary.
fn cut_at(text: &str) -> usize {
    let mut limit = MAX_PASSAGE_BYTES;
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    text[..limit]
        .char_indices()
        .rev()
        .find(|(at, c)| *at > 0 && c.is_whitespace() && !text[..*at].ends_with(HYPHENS))
        .map_or(limit, |(at, _)| at)
}

/// The most passages a reading may give (M10 T10.7). Its parts are at most 200,000
/// (`reading::MAX_ROWS`), and few are split, so only a file made for it gives more.
pub const MAX_READ_PASSAGES: usize = 250_000;

/// The passages of a file that was read (ADR-037, 6 and 9), each with its place and its marks:
/// a part each, split as a text's paragraph is when it is long, and a sheet's rows together
/// while they follow one another, are marked alike and fit. `None` above
/// [`MAX_READ_PASSAGES`].
pub fn passages_of_reading(reading: &Reading) -> Option<Vec<NewPassage>> {
    let parts: Vec<Part<'_>> = reading.parts().collect();
    let titles = |paragraph: u32| {
        // Paragraphs are the first parts, numbered from 1 with none left out (`reading::check`).
        let title = parts.get(paragraph.checked_sub(1)? as usize)?;
        PassagePlace::title(title.text)
    };
    let mut passages: Vec<NewPassage> = Vec::new();
    for (n, part) in parts.iter().enumerate() {
        if let Place::Row(sheet, row) = part.place {
            let sheet = reading.sheets().get(sheet.checked_sub(1)? as usize)?;
            add_row(&mut passages, sheet, row, part);
        } else {
            let place = match part.place {
                Place::Page(page) => PassagePlace::Page(page),
                Place::Paragraph(number, title) => PassagePlace::Paragraph {
                    number,
                    under: title.and_then(titles),
                },
                Place::Footnote(number) => PassagePlace::Footnote(number),
                Place::Header(number) => PassagePlace::Header(number),
                Place::Footer(number) => PassagePlace::Footer(number),
                Place::Row(..) => return None,
            };
            let goes_on = parts.get(n + 1).map_or("", |next| next.text);
            let pieces = passages_of(part.text);
            let last = pieces.len().saturating_sub(1);
            passages.extend(pieces.into_iter().enumerate().map(|(piece, text)| {
                let next = if piece == last { goes_on } else { "" };
                NewPassage {
                    whole_words: whole_words(&text, next),
                    text,
                    place: Some(place.clone()),
                    marks: part.marks.to_vec(),
                }
            }));
        }
        if passages.len() > MAX_READ_PASSAGES {
            return None;
        }
    }
    Some(passages)
}

/// Adds a sheet's row: to the passage before it when it is the next row, marked alike, and there
/// is room; else as a passage of its own, split when it is too long for one.
fn add_row(passages: &mut Vec<NewPassage>, sheet: &str, row: u32, part: &Part<'_>) {
    if let Some(before) = passages.last_mut()
        && let Some(PassagePlace::Rows {
            sheet: same, last, ..
        }) = &mut before.place
        && same == sheet
        && *last + 1 == row
        && before.marks == part.marks
        && before.text.len() + 1 + part.text.len() <= MAX_PASSAGE_BYTES
    {
        *last = row;
        before.text.push('\n');
        before.text.push_str(part.text);
        return;
    }
    passages.extend(pieces_of_row(part.text).into_iter().map(|text| NewPassage {
        text: text.to_string(),
        place: Some(PassagePlace::Rows {
            sheet: sheet.to_string(),
            first: row,
            last: row,
        }),
        marks: part.marks.to_vec(),
        whole_words: Vec::new(),
    }));
}

/// A row, in pieces when it is too long for one passage. It is never trimmed: an empty first cell
/// holds the others under their columns. Between two pieces only the space or tab at the cut is
/// left out, and so is a piece of a long row that holds empty cells only.
fn pieces_of_row(text: &str) -> Vec<&str> {
    if text.len() <= MAX_PASSAGE_BYTES {
        return vec![text];
    }
    let mut pieces = Vec::new();
    let mut rest = text;
    while rest.len() > MAX_PASSAGE_BYTES {
        let (piece, after) = rest.split_at(cut_at(rest));
        pieces.push(piece);
        rest = after.strip_prefix(char::is_whitespace).unwrap_or(after);
    }
    pieces.push(rest);
    pieces.retain(|piece| !piece.trim().is_empty());
    pieces
}

/// The hyphens that may cut a word at a line's end.
const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{ad}'];

/// The words `text` cuts with a hyphen at a line's end, each whole and once. `next` is what the
/// file goes on with: it only ends a word cut at the text's own end, and what else it holds is
/// its own passages' (independent review of T10.7). A file does not say which hyphens only cut a
/// line, so a word that has its own may be joined too: the search then finds one word more, and
/// no text changes.
fn whole_words(text: &str, next: &str) -> Vec<String> {
    let letters = |c: char| c.is_alphanumeric();
    // No word goes on for longer than a passage.
    let next = &next[..next.floor_char_boundary(MAX_PASSAGE_BYTES)];
    let own = text.split('\n').map(|line| (line, true));
    let after = next.split('\n').map(|line| (line, false));
    let mut found: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut word = String::new();
    for (line, is_own) in own.chain(after) {
        if !is_own && word.is_empty() {
            break;
        }
        // The letters this line begins with end the word the line before it cut.
        let begins = line.find(|c| !letters(c)).unwrap_or(line.len());
        let (head, rest) = line.split_at(begins);
        let goes_on = !word.is_empty() && !head.is_empty();
        if goes_on {
            word.push_str(head);
        }
        let cut_again = rest.chars().count() == 1 && rest.ends_with(HYPHENS);
        if goes_on && cut_again {
            continue;
        }
        if goes_on && seen.insert(word.clone()) {
            found.push(std::mem::take(&mut word));
        }
        word.clear();
        if is_own && let Some(before) = line.strip_suffix(HYPHENS) {
            let start = before.rfind(|c| !letters(c)).map_or(0, |at| {
                at + before[at..].chars().next().map_or(1, char::len_utf8)
            });
            word.push_str(&before[start..]);
        }
    }
    found
}

/// Indexes the text of a source version, once: indexing it again does nothing. Returns the
/// number of passages the source has.
pub fn index_source(
    database: &Database,
    source_id: &str,
    text: &str,
) -> Result<usize, RetrievalError> {
    let passages: Vec<NewPassage> = passages_of(text)
        .into_iter()
        .map(NewPassage::from)
        .collect();
    let source_id = source_id.to_string();
    let count = database
        .writer()
        .write(move |tx| record_passages(tx, &source_id, &passages))?;
    Ok(count)
}

/// What a run may retrieve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub workspace: WorkspaceId,
    /// The highest data class the run may read; secret data is excluded whatever this says.
    pub max_data_class: DataClass,
    /// If set, only these sources (by id).
    pub sources: Option<BTreeSet<String>>,
}

impl Scope {
    /// The highest data class retrievable for a model: never secret.
    fn ceiling(&self) -> DataClass {
        self.max_data_class.min(DataClass::Confidential)
    }

    fn ranks(&self) -> Vec<&'static str> {
        DataClass::ALL
            .iter()
            .filter(|class| **class <= self.ceiling())
            .map(|class| class.as_str())
            .collect()
    }
}

/// The scope as a SQL condition on the source `s`, with its parameters appended to `values`.
fn scope_condition(scope: &Scope, values: &mut Vec<String>) -> String {
    values.push(scope.workspace.to_string());
    let mut condition = format!("s.workspace_id = ?{}", values.len());
    let classes: Vec<String> = scope
        .ranks()
        .into_iter()
        .map(|class| {
            values.push(class.to_string());
            format!("?{}", values.len())
        })
        .collect();
    condition.push_str(&format!(" AND s.data_class IN ({})", classes.join(", ")));
    condition.push_str(
        " AND s.version = (SELECT MAX(s2.version) FROM sources s2 \
         WHERE s2.workspace_id = s.workspace_id AND s2.origin = s.origin)",
    );
    condition.push_str(&format!(" AND {NOT_REMOVED}"));
    if let Some(sources) = &scope.sources {
        let ids: Vec<String> = sources
            .iter()
            .map(|id| {
                values.push(id.clone());
                format!("?{}", values.len())
            })
            .collect();
        // An empty set allows nothing.
        let list = if ids.is_empty() {
            "NULL".to_string()
        } else {
            ids.join(", ")
        };
        condition.push_str(&format!(" AND s.id IN ({list})"));
    }
    condition
}

/// The words of a query, each quoted, joined with OR; `None` if it has none.
fn match_expression(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(MAX_QUERY_WORDS)
        .map(|word| format!("\"{word}\""))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

/// One ranked match, before its text is read.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub passage: i64,
    pub source_id: String,
    /// bm25: lower is better.
    pub score: f64,
}

/// Searches within the scope only: forbidden sources are excluded by the query itself.
pub fn find(
    connection: &Connection,
    scope: &Scope,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>, RetrievalError> {
    let Some(expression) = match_expression(query) else {
        return Ok(Vec::new());
    };
    let mut values = vec![expression];
    let condition = scope_condition(scope, &mut values);
    values.push(limit.to_string());
    let sql = format!(
        "SELECT p.id, p.source_id, bm25(passages_fts) AS score
         FROM passages_fts
         JOIN passages p ON p.id = passages_fts.rowid
         JOIN sources s ON s.id = p.source_id
         WHERE passages_fts MATCH ?1 AND {condition}
         ORDER BY score, p.id
         LIMIT CAST(?{} AS INTEGER)",
        values.len()
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values.iter()), |row| {
        Ok(Hit {
            passage: row.get(0)?,
            source_id: row.get(1)?,
            score: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The file a passage was read from (ADR-037, 9). A text is its own file and has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileOf {
    /// The original's: whoever has the file can check that it is the one that was read.
    pub sha256: [u8; 32],
    pub format: Format,
    /// What it holds and its passages do not.
    pub unread: LeftUnread,
}

fn file_of(connection: &Connection, source_id: &str) -> Result<Option<FileOf>, RetrievalError> {
    let Some(reading) = kept_reading(connection, source_id)? else {
        return Ok(None);
    };
    let sha256 = connection.query_row(
        "SELECT sha256 FROM sources WHERE id = ?1",
        params![source_id],
        |row| row.get(0),
    )?;
    Ok(Some(FileOf {
        sha256,
        format: reading.format,
        unread: reading.unread,
    }))
}

/// A passage as it is given to the context builder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    pub source_id: String,
    pub origin: String,
    pub version: u32,
    pub ordinal: u32,
    pub data_class: DataClass,
    pub text: String,
    pub tokens: u64,
    /// Where it stands in its file, and how a person sees it there. None for a text.
    pub place: Option<PassagePlace>,
    pub marks: Vec<Mark>,
    pub file: Option<FileOf>,
}

/// Reads the hits' text, each checked against the scope again, and packs them in rank order
/// within `budget` estimated tokens (a passage that does not fit is skipped).
pub fn materialise(
    connection: &Connection,
    scope: &Scope,
    hits: &[Hit],
    budget: u64,
) -> Result<Vec<Passage>, RetrievalError> {
    let mut passages = Vec::new();
    let mut used = 0;
    for hit in hits {
        let mut values = vec![hit.passage.to_string()];
        let condition = scope_condition(scope, &mut values);
        let sql = format!(
            "SELECT p.source_id, s.origin, s.version, p.ordinal, s.data_class, p.text,
                    p.place_json, p.marks
             FROM passages p JOIN sources s ON s.id = p.source_id
             WHERE p.id = CAST(?1 AS INTEGER) AND {condition}"
        );
        let found = connection
            .query_row(&sql, params_from_iter(values.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u32>(2)?,
                    row.get::<_, u32>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    passage_place(row, 6)?,
                ))
            })
            .optional()?;
        // Out of scope since the search: dropped, never read.
        let Some((source_id, origin, version, ordinal, class, text, (place, marks))) = found else {
            continue;
        };
        let Some(data_class) = DataClass::parse(&class) else {
            continue;
        };
        let tokens = estimate_tokens(&text);
        if used + tokens > budget {
            continue;
        }
        used += tokens;
        let file = file_of(connection, &source_id)?;
        passages.push(Passage {
            source_id,
            origin,
            version,
            ordinal,
            data_class,
            text,
            tokens,
            place,
            marks,
            file,
        });
    }
    Ok(passages)
}

/// Part of a source's text, as a tool gives it to a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceText {
    pub source_id: String,
    pub origin: String,
    pub version: u32,
    pub data_class: DataClass,
    /// Passages from the one asked for on, separated by blank lines.
    pub text: String,
    /// The passage to ask for next, if the source has more.
    pub next: Option<u32>,
    /// Where those passages stand in the file they were read from. Empty for a text.
    pub places: Vec<PlacedPassages>,
    pub file: Option<FileOf>,
}

/// Passages that follow one another, stand at the same place and are seen alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPassages {
    pub first: u32,
    pub last: u32,
    pub place: PassagePlace,
    pub marks: Vec<Mark>,
}

impl PlacedPassages {
    /// How long it is said, more or less: the numbers and the names of its parts take 40.
    fn bytes(&self) -> usize {
        let marks: usize = self.marks.iter().map(|mark| mark.words().len() + 3).sum();
        self.place.words().len() + marks + 40
    }
}

/// Reads a source from passage `start` on, whole passages within `max_bytes` (at least one),
/// what names their places counted too, after checking the source against the scope. `None` when the source is unknown or outside
/// the scope: the caller cannot tell which, so a forbidden source does not even show it exists.
pub fn read_source(
    connection: &Connection,
    scope: &Scope,
    source_id: &str,
    start: u32,
    max_bytes: usize,
) -> Result<Option<SourceText>, RetrievalError> {
    let mut values = vec![source_id.to_string()];
    let condition = scope_condition(scope, &mut values);
    let sql = format!(
        "SELECT s.origin, s.version, s.data_class FROM sources s WHERE s.id = ?1 AND {condition}"
    );
    let found = connection
        .query_row(&sql, params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .optional()?;
    let Some((origin, version, class)) = found else {
        return Ok(None);
    };
    let Some(data_class) = DataClass::parse(&class) else {
        return Ok(None);
    };
    let mut statement = connection.prepare(
        "SELECT ordinal, text, place_json, marks FROM passages
         WHERE source_id = ?1 AND ordinal >= ?2 ORDER BY ordinal",
    )?;
    let rows = statement.query_map(params![source_id, start], |row| {
        Ok((
            row.get::<_, u32>(0)?,
            row.get::<_, String>(1)?,
            passage_place(row, 2)?,
        ))
    })?;
    let (mut parts, mut used, mut next) = (Vec::new(), 0, None);
    let mut places: Vec<PlacedPassages> = Vec::new();
    for row in rows {
        let (ordinal, text, (place, marks)) = row?;
        let alike = places
            .last()
            .is_some_and(|last| Some(&last.place) == place.as_ref() && last.marks == marks);
        let named = place.filter(|_| !alike).map(|place| PlacedPassages {
            first: ordinal,
            last: ordinal,
            place,
            marks,
        });
        let bytes = text.len() + 2 + named.as_ref().map_or(0, PlacedPassages::bytes);
        if !parts.is_empty() && used + bytes > max_bytes {
            next = Some(ordinal);
            break;
        }
        used += bytes;
        parts.push(text);
        if let Some(named) = named {
            places.push(named);
        } else if alike && let Some(last) = places.last_mut() {
            last.last = ordinal;
        }
    }
    Ok(Some(SourceText {
        source_id: source_id.to_string(),
        origin,
        version,
        data_class,
        text: parts.join("\n\n"),
        next,
        places,
        file: file_of(connection, source_id)?,
    }))
}

/// [`find`] then [`materialise`].
pub fn search(
    connection: &Connection,
    scope: &Scope,
    query: &str,
    limit: usize,
    budget: u64,
) -> Result<Vec<Passage>, RetrievalError> {
    let hits = find(connection, scope, query, limit)?;
    materialise(connection, scope, &hits, budget)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_splits_into_bounded_passages_on_paragraphs_and_spaces() {
        assert_eq!(
            passages_of("one\n\ntwo\r\n\r\nthree"),
            ["one", "two", "three"]
        );
        assert!(passages_of("  \n\n  ").is_empty());
        let long = "word ".repeat(600);
        let parts = passages_of(&long);
        assert!(parts.len() > 1);
        assert!(
            parts
                .iter()
                .all(|part| part.len() <= MAX_PASSAGE_BYTES && !part.is_empty())
        );
        assert_eq!(
            parts.join(" ").split_whitespace().count(),
            600,
            "no word lost"
        );
        let wide = "é".repeat(1000);
        assert!(
            passages_of(&wide)
                .iter()
                .all(|part| part.len() <= MAX_PASSAGE_BYTES)
        );
    }

    #[test]
    fn queries_become_plain_quoted_words() {
        assert_eq!(
            match_expression("Q3 revenue?").as_deref(),
            Some("\"Q3\" OR \"revenue\"")
        );
        assert_eq!(
            match_expression("x\" OR NEAR(a b) * -c:d").as_deref(),
            Some("\"x\" OR \"OR\" OR \"NEAR\" OR \"a\" OR \"b\" OR \"c\" OR \"d\"")
        );
        assert_eq!(match_expression("?!*"), None);
    }

    #[test]
    fn secret_data_is_never_in_a_scope() {
        let scope = Scope {
            workspace: WorkspaceId::new(&mut delego_domain::SystemIds),
            max_data_class: DataClass::Secret,
            sources: None,
        };
        assert_eq!(scope.ranks(), ["PUBLIC", "INTERNAL", "CONFIDENTIAL"]);
    }
}
