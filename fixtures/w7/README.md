# W7: W5 as it would really look

M10's gate workload (`docs/milestones/M10-documents-as-they-are.md`, T10.4; ADR-037). W5's synthetic company (`fixtures/w5/`) as the PDF, Word and Excel files a real one would have, made by the programs people use. Everything is synthetic: no real company, person or address.

Only tests read `truth.json`, to measure. `cargo test -p delego-testkit --test w7_fixtures` checks all of this.

## Files

- `files/`: 33 files to read. 16 Word files (9 by Word, 7 by LibreOffice), 13 PDFs (Edge, LibreOffice, Word), 4 Excel files (2 by Excel, 2 by LibreOffice). They hold every document of W5, in every version.
- `refused/`: 7 files those programs made that Delego must not read.
- `source.json`: what each file was made of. `{"w5": n}` is a passage of W5's document, taken from there; the rest is what real files add.
- `truth.json`: what a reading of each file must give, and the reason each file of `refused/` is refused for. Each file has its SHA-256.
- `make/`: the scripts that made them.

The files no program writes, odd, damaged and hostile, are not stored: `crates/delego-testkit/src/w7.rs` builds them, each with how it must end.

## A reading

A file gives its parts, in order. Each part has its `text` and its place, and:
- `marks`: `WHITE` or `TINY`, text that is read but hard to see;
- `w5`: the passage or the row of W5 it holds. W5's relations rest on those, so they rest on these parts.

In every format a space of any kind is a space, a hyphen that only may break a word is nothing, and one that never breaks is a hyphen.

**Word** (`paragraph`, `heading`):
- A part is a paragraph, or a row of a table with a tab between cells. Paragraphs are counted from 1, only those with text that is read. `heading` is the title it stands under.
- A text box stands after the paragraph it belongs to.
- Then the footnotes (`footnote`, by number), and each different `header` and `footer` once.
- What a tracked change added is read. A field gives its last saved result.

**PDF** (`page`):
- A part is a paragraph as the page shows it, in the order the file draws it: a new line where the page has one, and a cut word still cut, with its hyphen (Silviu, 23 Dec 2026). A table is one part, a line for each row and a tab between cells. Words in a second column begin a new part.
- Headers and footers stand on each page where the file draws them. Edge draws them first.
- A footnote's number is text, in its place and before the note.
- Ligatures are letters.

**Excel** (`sheet`, `row`):
- A part is a row, with the number Excel shows for it, from column A, a tab between cells and no tab after the last one. An empty row is no part, and hidden columns leave no gap.
- A cell is the value the file keeps: `1250.5`, `2026-02-01`, `2026-01-31 17:45`, `TRUE`, `#DIV/0!`, a formula's last result.

`left_out` counts what is not read, by kind: `HIDDEN_SHEET`, `HIDDEN_ROW`, `HIDDEN_COLUMN` (those that hold something), `HIDDEN_TEXT`, `COMMENT`, `DELETED_TEXT`, `EMBEDDED_FILE`, and what a person sees and Delego does not read, `PICTURE` and `LIST_NUMBER`. Each `CANARY-…` word stands only in hidden, deleted or second content: none may ever be in a reading.

## Refusals

| Reason | Meaning (ADR-037, 8) |
|---|---|
| `NOT_ITS_FORMAT` | not what its name says |
| `DAMAGED` | damaged, cut short, or built as no program builds it |
| `PASSWORD` | needs a password to open |
| `MACROS` | holds macros, or may |
| `SCANNED` | no page has visible text |
| `UNREADABLE_TEXT` | a font does not say its letters |
| `NO_SAVED_RESULT` | a formula with no saved result |
| `TOO_LARGE` | above a limit |
| `READER_FAILED` | the reader was stopped by its limits, or ended |

A built file may allow two ends, when both are safe: read whole and exactly so, or refused. Half a reading is never one.

The passwords of the files that have one are `open-w7`, to open, and `owner-w7`, to change. They protect nothing.

## How they were made and checked

On 23 Dec 2026, from `source.json` only: Word and Excel 16.0, LibreOffice 26.8.4, Edge 159. Word's own mark for an unnamed person, "Author", is the only name in them.

```text
powershell -NoProfile -ExecutionPolicy Bypass -File fixtures\w7\make\make.ps1 -LibreOffice <its program folder>
```

It also needs Node. It writes to a folder of its own. Another version of a program writes other bytes, and may break a PDF's lines elsewhere, so a file made again needs its truth checked again.

What the files really hold was checked against `truth.json` when they were made, before Delego had a reader:
- **Word and Excel files:** a small probe that shares no code with Delego read all 20, and gave the truth's parts, places, marks and counts exactly.
- **PDFs:** the lines and letters of all 13 are the same for `hayro-interpret` and for Xpdf's `pdftotext`.

The self-check computes the truth again from `source.json` and W5, looks for the words inside the Word and Excel files, and pins every file by its SHA-256. **Limit:** it does not read a PDF's letters, so a PDF rests on that check and its SHA-256. It cannot search inside the four encrypted files, the three that need a password and `contract-merrow-systems.pdf`, which only forbids printing; they were made in the same way as the others.
