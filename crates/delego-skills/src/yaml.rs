//! A strict subset of YAML for `delego.yaml` and the frontmatter of `SKILL.md` (M2 T2.15).
//!
//! Every document this module accepts is valid YAML and means the same to any YAML reader, but
//! only a small subset is accepted, so a construct Delego does not understand can never look
//! understood. Refused with the line number: tabs in indentation, anchors, aliases, tags, flow
//! collections (`[a, b]`, `{a: b}`), multiple documents, complex keys, duplicate keys, empty
//! values, list items that are mappings, multi-line quoted text, and inputs over the limits.
//! Every value is text: callers parse numbers and booleans themselves, so no value changes type
//! by the way it is written (`no`, `1.0`, `0123` stay text).
//!
//! | Construct | Example |
//! | --- | --- |
//! | mapping | `key: value`, `key:` followed by a more indented block |
//! | list of text | `- item` lines, indented under the key or at its indentation |
//! | plain text | `a plain value`, ended by ` #` (a comment) |
//! | quoted text | `"with \" escapes"`, `'with '' quotes'` |
//! | block text | `|`, `|-`, `>`, `>-` followed by more indented lines |
//! | comments | `# …` on their own line or after a value |

use std::fmt;

/// The largest document accepted, in bytes.
pub const MAX_YAML_BYTES: usize = 64 * 1024;
/// The deepest nesting accepted.
const MAX_DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Text(String),
    List(Vec<Node>),
    /// Entries in document order; keys are unique.
    Map(Vec<(String, Node)>),
}

impl Node {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// 1-based line number in the document (0: the document as a whole).
    pub line: usize,
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for YamlError {}

fn error(line: usize, message: impl Into<String>) -> YamlError {
    YamlError {
        line,
        message: message.into(),
    }
}

/// One line of the document: its number, indentation and text after the indentation.
#[derive(Clone, Debug)]
struct Line<'a> {
    number: usize,
    indent: usize,
    text: &'a str,
}

/// Parses a document whose top level is a mapping.
pub fn parse(document: &str) -> Result<Node, YamlError> {
    if document.len() > MAX_YAML_BYTES {
        return Err(error(0, format!("larger than {MAX_YAML_BYTES} bytes")));
    }
    let raw: Vec<&str> = document.split('\n').collect();
    let mut lines = Vec::new();
    let mut seen_content = false;
    for (index, line) in raw.iter().enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let number = index + 1;
        let indent = line.len() - line.trim_start_matches(' ').len();
        let text = &line[indent..];
        if text.starts_with('\t') {
            return Err(error(number, "tabs are not allowed in indentation"));
        }
        if text.is_empty() {
            lines.push(Line {
                number,
                indent,
                text,
            });
            continue;
        }
        if indent == 0 && (text == "---" || text.starts_with("--- ")) {
            if seen_content {
                return Err(error(number, "only one document is allowed"));
            }
            seen_content = true;
            continue;
        }
        if indent == 0 && (text == "..." || text.starts_with("... ")) {
            return Err(error(number, "document end markers are not allowed"));
        }
        if text.starts_with('%') && indent == 0 {
            return Err(error(number, "directives are not allowed"));
        }
        seen_content = true;
        lines.push(Line {
            number,
            indent,
            text,
        });
    }
    let mut parser = Parser { lines, at: 0 };
    parser.skip_blank();
    let Some(first) = parser.peek() else {
        return Err(error(0, "the document is empty"));
    };
    if first.indent != 0 {
        return Err(error(first.number, "the top level must not be indented"));
    }
    if first.text.starts_with("- ") || first.text == "-" {
        return Err(error(first.number, "the top level must be a mapping"));
    }
    let node = parser.mapping(0, 1)?;
    parser.skip_blank();
    if let Some(rest) = parser.peek() {
        return Err(error(rest.number, "unexpected indentation"));
    }
    Ok(node)
}

struct Parser<'a> {
    lines: Vec<Line<'a>>,
    at: usize,
}

/// Whether a line holds only a comment (or nothing).
fn is_blank(line: &Line<'_>) -> bool {
    line.text.is_empty() || line.text.starts_with('#')
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Line<'a>> {
        self.lines.get(self.at)
    }

    fn skip_blank(&mut self) {
        while self.peek().is_some_and(is_blank) {
            self.at += 1;
        }
    }

    /// A block mapping whose keys are at `indent`.
    fn mapping(&mut self, indent: usize, depth: usize) -> Result<Node, YamlError> {
        if depth > MAX_DEPTH {
            let number = self.peek().map_or(0, |line| line.number);
            return Err(error(number, "nested too deeply"));
        }
        let mut entries: Vec<(String, Node)> = Vec::new();
        loop {
            self.skip_blank();
            let Some(line) = self.peek().cloned() else {
                break;
            };
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(error(line.number, "unexpected indentation"));
            }
            if line.text.starts_with("- ") || line.text == "-" {
                break;
            }
            let (key, rest) = split_key(&line)?;
            if entries.iter().any(|(existing, _)| *existing == key) {
                return Err(error(line.number, format!("duplicate key `{key}`")));
            }
            self.at += 1;
            let value = self.value(&line, rest, indent, depth)?;
            entries.push((key, value));
        }
        Ok(Node::Map(entries))
    }

    /// The value after `key:` on `line`: inline text, block text, or a nested block.
    fn value(
        &mut self,
        line: &Line<'a>,
        rest: &'a str,
        indent: usize,
        depth: usize,
    ) -> Result<Node, YamlError> {
        let rest = strip_comment(rest).trim();
        if rest.is_empty() {
            self.skip_blank();
            let Some(next) = self.peek().cloned() else {
                return Err(error(line.number, "empty value"));
            };
            let is_item = next.text.starts_with("- ") || next.text == "-";
            if is_item && next.indent >= indent {
                return self.list(next.indent, depth + 1);
            }
            if next.indent > indent {
                return self.mapping(next.indent, depth + 1);
            }
            return Err(error(line.number, "empty value"));
        }
        if let Some(style) = block_style(rest) {
            return self.block_text(line, indent, style);
        }
        Ok(Node::Text(scalar(line.number, rest)?))
    }

    /// A block list of text whose `- ` marks are at `indent`.
    fn list(&mut self, indent: usize, depth: usize) -> Result<Node, YamlError> {
        if depth > MAX_DEPTH {
            let number = self.peek().map_or(0, |line| line.number);
            return Err(error(number, "nested too deeply"));
        }
        let mut items = Vec::new();
        loop {
            self.skip_blank();
            let Some(line) = self.peek().cloned() else {
                break;
            };
            if line.indent != indent || !(line.text.starts_with("- ") || line.text == "-") {
                if line.indent > indent {
                    return Err(error(line.number, "unexpected indentation"));
                }
                break;
            }
            self.at += 1;
            let item = strip_comment(line.text[1..].trim_start()).trim();
            if item.is_empty() {
                return Err(error(line.number, "empty list item"));
            }
            if item.starts_with("- ") || item == "-" {
                return Err(error(line.number, "nested lists are not allowed"));
            }
            if !item.starts_with('"') && !item.starts_with('\'') && plain_key(item).is_some() {
                return Err(error(
                    line.number,
                    "a list item must be one value (quote it if it contains `: `)",
                ));
            }
            items.push(Node::Text(scalar(line.number, item)?));
        }
        Ok(Node::List(items))
    }

    /// The lines of a `|` or `>` block: every following line indented more than `indent`, and
    /// blank lines among them.
    fn block_text(
        &mut self,
        line: &Line<'a>,
        indent: usize,
        style: BlockStyle,
    ) -> Result<Node, YamlError> {
        let mut body: Vec<&Line<'a>> = Vec::new();
        let mut end = self.at;
        while let Some(next) = self.lines.get(end) {
            if !next.text.is_empty() && next.indent <= indent {
                break;
            }
            body.push(next);
            end += 1;
        }
        // Trailing blank lines belong to what follows.
        while body.last().is_some_and(|l| l.text.is_empty()) {
            body.pop();
            end -= 1;
        }
        self.at = end;
        let Some(block_indent) = body.iter().find(|l| !l.text.is_empty()).map(|l| l.indent) else {
            return Err(error(line.number, "empty block text"));
        };
        let mut parts: Vec<String> = Vec::new();
        for item in &body {
            if item.text.is_empty() {
                parts.push(String::new());
                continue;
            }
            if item.indent < block_indent {
                return Err(error(
                    item.number,
                    "block text indented less than its first line",
                ));
            }
            let extra = " ".repeat(item.indent - block_indent);
            parts.push(format!("{extra}{}", item.text));
        }
        let mut text = match style.kind {
            BlockKind::Literal => parts.join("\n"),
            BlockKind::Folded => fold(&parts),
        };
        if !style.strip {
            text.push('\n');
        }
        Ok(Node::Text(text))
    }
}

#[derive(Clone, Copy)]
enum BlockKind {
    Literal,
    Folded,
}

#[derive(Clone, Copy)]
struct BlockStyle {
    kind: BlockKind,
    /// `-`: no final line break.
    strip: bool,
}

fn block_style(value: &str) -> Option<BlockStyle> {
    let (kind, strip) = match value {
        "|" => (BlockKind::Literal, false),
        "|-" => (BlockKind::Literal, true),
        ">" => (BlockKind::Folded, false),
        ">-" => (BlockKind::Folded, true),
        _ => return None,
    };
    Some(BlockStyle { kind, strip })
}

/// Folded text: lines of a paragraph joined with spaces, blank lines kept as line breaks, and
/// more-indented lines kept as they are.
fn fold(parts: &[String]) -> String {
    let mut text = String::new();
    let mut previous_plain = false;
    for part in parts {
        let plain = !part.is_empty() && !part.starts_with(' ');
        if part.is_empty() {
            text.push('\n');
            previous_plain = false;
        } else if plain && previous_plain {
            text.push(' ');
            text.push_str(part);
        } else {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(part);
            previous_plain = plain;
        }
    }
    text
}

/// A key made of letters, digits, `_`, `-` and `.`, followed by `:` and a space or the end.
fn plain_key(text: &str) -> Option<(&str, &str)> {
    let colon = text.find(':')?;
    let key = &text[..colon];
    let rest = &text[colon + 1..];
    let valid = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
    (valid && (rest.is_empty() || rest.starts_with(' '))).then_some((key, rest))
}

fn split_key<'a>(line: &Line<'a>) -> Result<(String, &'a str), YamlError> {
    if line.text.starts_with('?') {
        return Err(error(line.number, "complex keys are not allowed"));
    }
    if line.text.starts_with('"') || line.text.starts_with('\'') {
        return Err(error(line.number, "quoted keys are not allowed"));
    }
    match plain_key(line.text) {
        Some((key, rest)) => Ok((key.to_string(), rest)),
        None => Err(error(
            line.number,
            "expected `key: value` (keys use letters, digits, `_`, `-` and `.`)",
        )),
    }
}

/// The text before a comment: ` #` outside quotes starts one.
fn strip_comment(text: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some('"') if c == '"' => quote = None,
            Some('\'') if c == '\'' => quote = None,
            Some(_) => {}
            None if (c == '"' || c == '\'') && (index == 0 || previous == ' ') => quote = Some(c),
            None if c == '#' && (index == 0 || previous == ' ') => return &text[..index],
            None => {}
        }
        previous = c;
    }
    text
}

/// One line of text: double-quoted, single-quoted or plain.
fn scalar(number: usize, text: &str) -> Result<String, YamlError> {
    if let Some(inner) = text.strip_prefix('"') {
        return double_quoted(number, inner);
    }
    if let Some(inner) = text.strip_prefix('\'') {
        let Some(inner) = inner.strip_suffix('\'') else {
            return Err(error(number, "unterminated or multi-line quoted text"));
        };
        if inner.replace("''", "").contains('\'') {
            return Err(error(number, "a single quote inside '…' is written ''"));
        }
        return Ok(inner.replace("''", "'"));
    }
    let first = text.chars().next().unwrap_or(' ');
    match first {
        '&' => return Err(error(number, "anchors are not allowed")),
        '*' => return Err(error(number, "aliases are not allowed")),
        '!' => return Err(error(number, "tags are not allowed")),
        '[' | '{' => {
            return Err(error(
                number,
                "flow collections are not allowed (use one `- item` per line)",
            ));
        }
        '|' | '>' => return Err(error(number, "unsupported block text indicator")),
        '@' | '`' | '%' | ',' | ']' | '}' | '?' => {
            return Err(error(
                number,
                format!("plain text cannot start with `{first}`"),
            ));
        }
        '-' | ':' if text.len() == 1 || text[1..].starts_with(' ') => {
            return Err(error(
                number,
                format!("plain text cannot start with `{first} `"),
            ));
        }
        _ => {}
    }
    if text.contains(": ") || text.ends_with(':') {
        return Err(error(number, "plain text cannot contain `: ` (quote it)"));
    }
    Ok(text.to_string())
}

fn double_quoted(number: usize, inner: &str) -> Result<String, YamlError> {
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let rest: String = chars.collect();
                if !rest.trim().is_empty() {
                    return Err(error(number, "text after the closing quote"));
                }
                return Ok(out);
            }
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let value = u32::from_str_radix(&hex, 16)
                        .ok()
                        .filter(|_| hex.len() == 4)
                        .and_then(char::from_u32)
                        .ok_or_else(|| error(number, "bad \\u escape"))?;
                    out.push(value);
                }
                _ => return Err(error(number, "unsupported escape in \"…\"")),
            },
            other => out.push(other),
        }
    }
    Err(error(number, "unterminated or multi-line quoted text"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Node {
        Node::Text(value.to_string())
    }

    fn map(entries: &[(&str, Node)]) -> Node {
        Node::Map(
            entries
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
    }

    #[test]
    fn the_supported_subset_parses_as_yaml_would() {
        let document = "\
# a comment
manifest: \"1\"
id: delego/evidence-report   # trailing comment
version: 1.0.0
off: no
tools:
  - workspace.search
  - 'source.read'
requires:
- tool_calling
limits:
  model_calls: 12
  nested:
    deep: \"a \\\"quoted\\\" \\u00e9 #not a comment\"
quote: 'it''s'
url: https://example.test/a#b
";
        let expected = map(&[
            ("manifest", text("1")),
            ("id", text("delego/evidence-report")),
            ("version", text("1.0.0")),
            ("off", text("no")),
            (
                "tools",
                Node::List(vec![text("workspace.search"), text("source.read")]),
            ),
            ("requires", Node::List(vec![text("tool_calling")])),
            (
                "limits",
                map(&[
                    ("model_calls", text("12")),
                    (
                        "nested",
                        map(&[("deep", text("a \"quoted\" é #not a comment"))]),
                    ),
                ]),
            ),
            ("quote", text("it's")),
            ("url", text("https://example.test/a#b")),
        ]);
        assert_eq!(parse(document), Ok(expected));
    }

    #[test]
    fn block_text_is_literal_or_folded() {
        let document = "\
literal: |
  line one
    indented

  after a blank
stripped: |-
  no final break
folded: >
  one
  paragraph

  second
folded_stripped: >-
  a
  b
next: x
";
        let parsed = parse(document).expect("parse");
        assert_eq!(
            parsed.get("literal"),
            Some(&text("line one\n  indented\n\nafter a blank\n"))
        );
        assert_eq!(parsed.get("stripped"), Some(&text("no final break")));
        assert_eq!(parsed.get("folded"), Some(&text("one paragraph\nsecond\n")));
        assert_eq!(parsed.get("folded_stripped"), Some(&text("a b")));
        assert_eq!(parsed.get("next"), Some(&text("x")));
    }

    #[test]
    fn everything_outside_the_subset_is_refused_with_its_line() {
        let refused: &[(&str, usize, &str)] = &[
            ("a: 1\na: 2\n", 2, "duplicate key"),
            ("a: &x 1\n", 1, "anchors"),
            ("a: *x\n", 1, "aliases"),
            ("a: !!str 1\n", 1, "tags"),
            ("a: [1, 2]\n", 1, "flow collections"),
            ("a: {b: 1}\n", 1, "flow collections"),
            ("a:\n\t- x\n", 2, "tabs"),
            ("a: 1\n---\nb: 2\n", 2, "one document"),
            ("a: 1\n...\n", 2, "end markers"),
            ("%YAML 1.2\na: 1\n", 1, "directives"),
            ("? a\n: 1\n", 1, "complex keys"),
            ("\"a\": 1\n", 1, "quoted keys"),
            ("a:\n", 1, "empty value"),
            ("a:\n  - b: 1\n", 2, "one value"),
            ("a:\n  - - x\n", 2, "nested lists"),
            ("a: \"open\n", 1, "unterminated"),
            ("a: 'it's'\n", 1, "single quote"),
            ("a: \"x\" y\n", 1, "after the closing quote"),
            ("a: \"\\q\"\n", 1, "unsupported escape"),
            ("a: b: c\n", 1, "cannot contain"),
            ("a: 1\n  b: 2\n", 2, "unexpected indentation"),
            ("- a\n", 1, "must be a mapping"),
            ("  a: 1\n", 1, "must not be indented"),
            ("", 0, "empty"),
            ("a key: 1\n", 1, "expected `key: value`"),
            ("a: |\n", 1, "empty block text"),
            ("a: @x\n", 1, "cannot start"),
        ];
        for (document, line, message) in refused {
            let error = parse(document).expect_err(document);
            assert_eq!(error.line, *line, "{document:?}: {error}");
            assert!(error.message.contains(message), "{document:?}: {error}");
        }
        let deep: String = (0..10)
            .map(|level| format!("{}k{level}:\n", "  ".repeat(level)))
            .collect::<String>()
            + &"  ".repeat(10)
            + "leaf: x\n";
        assert!(parse(&deep).expect_err("deep").message.contains("deeply"));
        let huge = format!("a: {}\n", "x".repeat(MAX_YAML_BYTES));
        assert!(parse(&huge).expect_err("huge").message.contains("larger"));
    }
}
