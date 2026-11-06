//! Scoped full-text retrieval and bounded passage selection (architecture.md §13.4, M2 T2.13).
//!
//! Invariants protected here:
//! - Authorisation comes before search: the scope (workspace, highest data class the run may
//!   read, optionally a set of sources) is part of the search query itself, so a document
//!   outside it is never retrieved, even when it matches best, and never takes a place in the
//!   result limit. Secret data is never retrievable for a model, whatever the scope says.
//! - Authorisation comes again before materialisation: each hit is checked against the scope
//!   once more when its text is read, so a source that left the scope in between is dropped.
//! - Only the latest version of a source is searched.
//! - The query is reduced to plain words: search syntax in a model's or user's text cannot
//!   change what the query does.
//! - Passages are packed in rank order within a token budget.

use delego_domain::{DataClass, WorkspaceId};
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
            let mut cut = MAX_PASSAGE_BYTES;
            while !rest.is_char_boundary(cut) {
                cut -= 1;
            }
            if let Some(space) = rest[..cut].rfind(char::is_whitespace)
                && space > 0
            {
                cut = space;
            }
            passages.push(rest[..cut].trim().to_string());
            rest = rest[cut..].trim_start();
        }
    }
    passages
}

/// Indexes the text of a source version, once: indexing it again does nothing. Returns the
/// number of passages the source has.
pub fn index_source(
    database: &Database,
    source_id: &str,
    text: &str,
) -> Result<usize, RetrievalError> {
    let (source_id, passages) = (source_id.to_string(), passages_of(text));
    let count = database.writer().transact(move |tx| {
        let existing: i64 = tx.query_row(
            "SELECT COUNT(*) FROM passages WHERE source_id = ?1",
            params![source_id],
            |row| row.get(0),
        )?;
        if existing > 0 {
            return Ok::<_, RetrievalError>(existing as usize);
        }
        for (ordinal, passage) in passages.iter().enumerate() {
            tx.execute(
                "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, ?3)",
                params![source_id, ordinal as i64, passage],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO passages_fts (rowid, text) VALUES (?1, ?2)",
                params![id, passage],
            )?;
        }
        Ok(passages.len())
    })?;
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
            "SELECT p.source_id, s.origin, s.version, p.ordinal, s.data_class, p.text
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
                ))
            })
            .optional()?;
        // Out of scope since the search: dropped, never read.
        let Some((source_id, origin, version, ordinal, class, text)) = found else {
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
        passages.push(Passage {
            source_id,
            origin,
            version,
            ordinal,
            data_class,
            text,
            tokens,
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
}

/// Reads a source from passage `start` on, whole passages within `max_bytes` (at least one),
/// after checking the source against the scope. `None` when the source is unknown or outside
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
        "SELECT ordinal, text FROM passages WHERE source_id = ?1 AND ordinal >= ?2
         ORDER BY ordinal",
    )?;
    let rows = statement.query_map(params![source_id, start], |row| {
        Ok((row.get::<_, u32>(0)?, row.get::<_, String>(1)?))
    })?;
    let (mut parts, mut used, mut next) = (Vec::new(), 0, None);
    for row in rows {
        let (ordinal, text) = row?;
        if !parts.is_empty() && used + text.len() + 2 > max_bytes {
            next = Some(ordinal);
            break;
        }
        used += text.len() + 2;
        parts.push(text);
    }
    Ok(Some(SourceText {
        source_id: source_id.to_string(),
        origin,
        version,
        data_class,
        text: parts.join("\n\n"),
        next,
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
