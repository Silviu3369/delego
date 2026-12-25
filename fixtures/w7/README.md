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
- `marks`: text that is read, and that a person may not see as it is. `WHITE` and `TINY` are hard to see. Of `PARTLY` more than about a word is out of sight, and less than half. `COMPUTED` holds what the program works out again as it opens the file: words, `TRUE` or `FALSE` an Excel formula gave, or a page's number or a date a Word field gave;
- `w5`: the passage or the row of W5 it holds. W5's relations rest on those, so they rest on these parts.

In every format a space of any kind is a space, a hyphen that only may break a word is nothing, and one that never breaks is a hyphen.

**Word** (`paragraph`, `heading`):
- A part is a paragraph, or a row of a table with a tab between cells. Paragraphs are counted from 1, only those with text that is read. `heading` is the title it stands under.
- A text box stands after the paragraph it belongs to.
- Then the footnotes (`footnote`, by number) and after them the endnotes, numbered on from the last footnote. Then each different `header` and `footer` that some page shows, once.
- What a tracked change added is read. A field gives the words saved for it, unless Word works them out again as it opens the file. Of those a page's number and a date in digits are read as saved, and marked `COMPUTED`; anything else is not read, and counted as a number of Word's own (`LIST_NUMBER`). A form's field gives what was chosen in it.
- Letters of the fonts Symbol, Wingdings and Wingdings 2 are the signs a person sees.

**PDF** (`page`):
- A part is a paragraph as the page shows it, in the order the file draws it: a new line where the page has one, and a cut word still cut, with its hyphen (Silviu, 23 Dec 2026). A table is one part, a line for each row and a tab between cells. Words in a second column begin a new part.
- Headers and footers stand on each page where the file draws them. Edge draws them first.
- A footnote's number is text, in its place and before the note.
- Ligatures are letters.

**Excel** (`sheet`, `row`):
- A part is a row, with the number Excel shows for it, from column A, a tab between cells and no tab after the last one. An empty row is no part, and hidden columns leave no gap.
- A cell is the value the file keeps: `1250.5`, `2026-02-01`, `2026-01-31 17:45`, `TRUE`, `#DIV/0!`, a formula's last result.
- A merged cell's value stands in the first of its cells that is seen.

**What a person does not see** is left out and counted (ADR-037, 7). What each program shows was asked of Word 16 and Excel 16 (`docs/sources.md`):
- **Word:** letters marked hidden, by themselves or through any style; drawn with no colour; lowered below the page; paragraphs, tables, cells and shapes off the page; what does not fit a text box, a frame or a row whose height is fixed; the cells a merged one covers; what a table's style, a list or a shape's words of place put out of sight; what a row of a fixed height, a frame or a text box holds below the end of its page; what a field says and Word never shows; notes, headers and footers no page shows. Delego does not lay a page out: it takes a letter to be half as wide as it is high, and leaves out what by that measure has less than about half in sight. What it reads of which more than a word is not in sight is marked `PARTLY`, and letters cut through below their middle `TINY`. Where a column or an even page would show less of a text than another, the least counts. Text under a folded title is left out too.
- **Excel:** rows no higher than half a point and columns with no width; values whose format, or a rule of the sheet, shows nothing of them (`;;;`, an icon in a number's place); zeros in a sheet that shows none; all sheets of a workbook whose windows are hidden; what stands before the first row or column a frozen pane shows; the rows and columns after it, where the fixed ones are more than any window has room for; what a merged cell covers. Each window of a workbook that a person sees counts for itself, one that is hidden for nothing: what lies between two windows is out of reach as well. Where a rule may hide a value and only computing it would tell, the file is refused at that cell.
- **White letters** are known through the file's theme, its styles, its table of colours and a number's format; tiny ones also in a row or a column with little room, and where Excel makes letters smaller to fit their cell.
- **Limits.** Text that something else covers, or that has the colour of what is behind it, is read. So is text struck through. A Word control whose text comes from data beside the document gives the text the document holds. Also read as the file has it, though a person may see something else:
  - a formula's last saved result, which Excel computes again when it opens the file (words, `TRUE` and `FALSE` are marked `COMPUTED`, numbers are not), and what a pivot table that refreshes itself then would show;
  - a number below zero whose format shows it without its sign (`0;0`), one shown in thousands (`0,`), and one whose digits a format parts with blanks, hyphens, parentheses, plus signs or apostrophes;
  - a number that Excel keeps as a number, in a cell that goes from right to left (`-5` is seen as `5-`; as text it refuses the file), and there and in such a line of a document a point or a comma at the end, after a number that stands alone or a word that begins with a digit (`5.` is seen as `.5`, as a person who reads from the right expects it);
  - text cut off by the cell beside it or by its row's height, in Excel;
  - the fixed rows of a frozen pane and those after them, up to about row 150 of the usual height: a small screen shows fewer. A row whose height Excel works out from its text counts as one of the usual height;
  - letters of a font the file brings along, whose shapes may be others than their names;
  - a sheet's name with letters of two alphabets that look alike;
  - a line half or more in Hebrew or Arabic, by its letters, whose words are given in the file's order; only a number whose digits go two ways refuses it, which in Excel is known by the signs in the number. The line counts by itself, from one break to the next: one of Latin words or of numbers that is known to be seen in another order refuses the file, whatever its other lines hold;
  - a tab, a line break in a cell that does not wrap its text, and a sign that shows nothing or a box in its place, read as a blank: Excel shows `12`, a tab and `50` as `1250`;
  - a table or a sheet that stands from right to left, whose cells are given in the file's order.
- **Refused though nothing is wrong:** an archive in the newest form of the 64-bit kind; signs that keep words apart from their surroundings (U+2066 and its like) inside words turned to the left; a line of Latin words with a note, a page's number, a picture or another such thing directly after a Hebrew or Arabic word, also where only one word follows and its place is the same; and some lines in which Hebrew or Arabic stands among Latin words and the order happens to be the file's: a number with a sign after such a word (`22-33`), a number with a point or a comma between two such words (an address in Hebrew inside an English sentence), an Arabic separator by itself among Latin words, such a word among Latin ones in a paragraph from right to left, and a cell that begins with one; and any line of Latin words with U+202B in it, or with U+200F or U+061C before a number, unless it is one word or one number alone: what those signs turn, and what they do not, is more than is worth telling apart.
- **Not read, and not named:** what Excel prints above and below a page, the hint of an input rule, and the colours of an Excel table's or a pivot's style.

`left_out` counts what is not read, by kind: `HIDDEN_SHEET`, `HIDDEN_ROW`, `HIDDEN_COLUMN` (those that hold something), `HIDDEN_TEXT`, `COMMENT`, `DELETED_TEXT`, `EMBEDDED_FILE`, and what a person sees and Delego does not read: `PICTURE`, `LIST_NUMBER`, and `FORMAT_WORDS`, a cell whose format writes words beside its value (`0 "kg"`, `"NOT "@`), or a sign that makes another number of it (`0"."00` shows 250000 as `2500.00`). Each `CANARY-…` word stands only in hidden, deleted or second content: none may ever be in a reading.

## Refusals

| Reason | Meaning (ADR-037, 8) |
|---|---|
| `NOT_ITS_FORMAT` | not what its name says |
| `DAMAGED` | damaged, cut short, or built as no program builds it |
| `PASSWORD` | needs a password to open |
| `MACROS` | holds macros, or may |
| `SCANNED` | no page has visible text |
| `UNREADABLE_TEXT` | what a person sees cannot be known: a font does not say its letters, letters or words are turned so that they are seen in another order than the file has them, or a number as another, a form only a later program knows, a text box whose text goes on in another, a rule that must be computed |
| `NO_SAVED_RESULT` | a formula with no saved result, or a workbook that says its results are still to be computed |
| `SAME_SHEET_NAMES` | two sheets whose names a person cannot tell apart |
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
