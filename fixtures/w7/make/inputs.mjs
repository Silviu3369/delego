// Writes what LibreOffice and Edge make W7's other files from: flat OpenDocument files and web
// pages, from source.json and W5's documents (M10 T10.4). `make.ps1` runs it.
//
//   node fixtures/w7/make/inputs.mjs <folder that holds pictures/>
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = process.argv[2];
const source = JSON.parse(readFileSync(join(here, "../source.json"), "utf8"));
const w5 = ({ document, version }, extension) =>
  readFileSync(join(here, "../../w5/documents", `${document}${version === 1 ? "" : `.v${version}`}.${extension}`), "utf8");
const xml = (text) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
const picture = (name) => readFileSync(join(out, "pictures", `${name}.png`)).toString("base64");

/** A block's runs, and whether it is a heading. */
function runsOf(block, passages) {
  const passage = block.w5 === undefined ? undefined : passages[block.w5];
  const level = block.heading ? block.level : passage?.startsWith("# ") ? 1 : 0;
  const text = block.heading ?? block.p ?? passage?.replace(/^# /, "");
  return { level, runs: (block.runs ?? [text]).map((run) => (typeof run === "string" ? { text: run } : run)) };
}

const NAMESPACES = ["office", "text", "style", "table"]
  .map((n) => `xmlns:${n}="urn:oasis:names:tc:opendocument:xmlns:${n}:1.0"`)
  .concat(
    'xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"',
    'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"',
    'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"',
    'xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"',
    'xmlns:xlink="http://www.w3.org/1999/xlink"',
    'xmlns:dc="http://purl.org/dc/elements/1.1/"',
  )
  .join(" ");

function flatText(item) {
  const passages = w5(item.w5, "md").trimEnd().split("\n\n");
  const changes = [];
  let comments = 0;
  const run = (r) => {
    if (r.hidden) return `<text:span text:style-name="Hidden">${xml(r.hidden)}</text:span>`;
    if (r.footnote) return `<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">${xml(r.footnote)}</text:p></text:note-body></text:note>`;
    const by = "<dc:creator>Reader</dc:creator><dc:date>2026-12-01T09:00:00</dc:date>";
    if (r.comment) {
      const name = `c${++comments}`;
      return `<office:annotation office:name="${name}">${by}<text:p>${xml(r.comment)}</text:p></office:annotation>${xml(r.on)}<office:annotation-end office:name="${name}"/>`;
    }
    const id = `ct${changes.length + 1}`;
    if (r.deleted) {
      changes.push(`<text:changed-region text:id="${id}"><text:deletion><office:change-info>${by}</office:change-info><text:p text:style-name="Standard">${xml(r.deleted)}</text:p></text:deletion></text:changed-region>`);
      return `<text:change text:change-id="${id}"/>`;
    }
    if (r.inserted) {
      changes.push(`<text:changed-region text:id="${id}"><text:insertion><office:change-info>${by}</office:change-info></text:insertion></text:changed-region>`);
      return `<text:change-start text:change-id="${id}"/>${xml(r.inserted)}<text:change-end text:change-id="${id}"/>`;
    }
    return xml(r.text);
  };
  const body = item.blocks.map((block) => {
    if (block.table) {
      const row = (cells, white) => `<table:table-row>${cells.map((c) => `<table:table-cell table:style-name="${white ? "Dark" : "Cell"}"><text:p text:style-name="${white ? "White" : "InCell"}">${xml(c)}</text:p></table:table-cell>`).join("")}</table:table-row>`;
      return `<table:table table:style-name="Table"><table:table-column table:number-columns-repeated="${block.table[0].length}"/>${block.table.map((cells, i) => row(cells, i === 0 && block.white_header)).join("")}</table:table>`;
    }
    if (block.numbered) return `<text:list text:style-name="Numbers">${block.numbered.map((t) => `<text:list-item><text:p text:style-name="Standard">${xml(t)}</text:p></text:list-item>`).join("")}</text:list>`;
    if (block.picture) return `<text:p text:style-name="Standard"><draw:frame text:anchor-type="as-char" svg:width="6cm" svg:height="3cm"><draw:image><office:binary-data>${picture(block.picture)}</office:binary-data></draw:image></draw:frame></text:p>`;
    const { level, runs } = runsOf(block, passages);
    const inner = runs.map(run).join("");
    return level ? `<text:h text:style-name="Heading_20_${level}" text:outline-level="${level}">${inner}</text:h>` : `<text:p text:style-name="Standard">${inner}</text:p>`;
  });
  const fields = (text) => xml(text).replace("{PAGE}", '<text:page-number text:select-page="current">1</text:page-number>').replace("{PAGES}", "<text:page-count>1</text:page-count>");
  const width = item.hyphenated ? "11cm" : "21cm";
  return `<?xml version="1.0" encoding="UTF-8"?>
<office:document ${NAMESPACES} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles>
<style:style style:name="Standard" style:family="paragraph"><style:paragraph-properties fo:margin-bottom="0.35cm"${item.hyphenated ? ' fo:text-align="justify"' : ""}/><style:text-properties fo:font-family="'Liberation Serif'" fo:font-size="11pt" fo:language="en" fo:country="GB"${item.hyphenated ? ' fo:hyphenate="true" fo:hyphenation-remain-char-count="2" fo:hyphenation-push-char-count="2"' : ""}/></style:style>
<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Standard" style:default-outline-level="1"><style:text-properties fo:font-family="'Liberation Sans'" fo:font-size="16pt" fo:font-weight="bold" fo:hyphenate="false"/></style:style>
<style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph" style:parent-style-name="Standard" style:default-outline-level="2"><style:text-properties fo:font-family="'Liberation Sans'" fo:font-size="13pt" fo:font-weight="bold" fo:hyphenate="false"/></style:style>
<style:style style:name="Footnote" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:font-size="9pt"/></style:style>
<style:style style:name="InCell" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-bottom="0cm"/></style:style>
<style:style style:name="White" style:family="paragraph" style:parent-style-name="InCell"><style:text-properties fo:color="#ffffff" fo:font-weight="bold"/></style:style>
<style:style style:name="Hidden" style:family="text"><style:text-properties text:display="none"/></style:style>
<text:list-style style:name="Numbers"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:space-before="0.6cm" text:min-label-width="0.6cm"/></text:list-level-style-number></text:list-style>
</office:styles>
<office:automatic-styles>
<style:page-layout style:name="Page"><style:page-layout-properties fo:page-width="${width}" fo:page-height="${item.hyphenated ? "18cm" : "29.7cm"}" fo:margin="2cm"/><style:header-style><style:header-footer-properties fo:margin-bottom="0.6cm"/></style:header-style><style:footer-style><style:header-footer-properties fo:margin-top="0.6cm"/></style:footer-style></style:page-layout>
<style:style style:name="Table" style:family="table"><style:table-properties style:width="12cm" table:align="left" fo:margin-bottom="0.5cm"/></style:style>
<style:style style:name="Cell" style:family="table-cell"><style:table-cell-properties fo:padding="0.05cm" fo:border="0.5pt solid #000000"/></style:style>
<style:style style:name="Dark" style:family="table-cell"><style:table-cell-properties fo:padding="0.05cm" fo:border="0.5pt solid #000000" fo:background-color="#0b2e5b"/></style:style>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="Page">${item.header ? `<style:header><text:p>${fields(item.header)}</text:p></style:header>` : ""}${item.footer ? `<style:footer><text:p>${fields(item.footer)}</text:p></style:footer>` : ""}</style:master-page></office:master-styles>
<office:body><office:text>${changes.length ? `<text:tracked-changes text:track-changes="false">${changes.join("")}</text:tracked-changes>` : ""}
${body.join("\n")}
</office:text></office:body></office:document>
`;
}

function flatSheets(item) {
  const cell = (value, style) => {
    if (value === "" || value === undefined) return "<table:table-cell/>";
    const s = style ? ` table:style-name="${style}"` : "";
    if (typeof value === "string") return `<table:table-cell${s} office:value-type="string"><text:p>${xml(value).replace(/ $/, "<text:s/>")}</text:p></table:table-cell>`;
    if (typeof value === "number") return `<table:table-cell table:style-name="Thousands" office:value-type="float" office:value="${value}"/>`;
    return `<table:table-cell table:style-name="Date" office:value-type="date" office:date-value="${value.date}"/>`;
  };
  const sheets = item.sheets.map((sheet) => {
    const rows = sheet.w5
      ? w5(sheet.w5, "csv").trimEnd().split("\n").map((line, i) => ({ cells: [...line.split(","), ...sheet.add_columns.map((c) => (i === 0 ? c.name : c.values[i - 1]))], white: i === 0 }))
      : sheet.rows.map((cells) => ({ cells }));
    if (sheet.hidden_row_before) {
      const at = rows.findIndex((r) => r.cells[0] === sheet.hidden_row_before.application);
      rows.splice(at, 0, { cells: sheet.hidden_row_before.cells, hidden: true });
    }
    return `<table:table table:name="${xml(sheet.name)}">${rows.map((r) => `<table:table-row${r.hidden ? ' table:visibility="collapse"' : ""}>${r.cells.map((c) => cell(c, r.white ? "White" : "")).join("")}</table:table-row>`).join("\n")}</table:table>`;
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<office:document ${NAMESPACES} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
<office:automatic-styles>
<number:number-style style:name="N1"><number:number number:decimal-places="0" number:min-integer-digits="1" number:grouping="true"/></number:number-style>
<number:date-style style:name="N2"><number:day number:style="long"/><number:text>.</number:text><number:month number:style="long"/><number:text>.</number:text><number:year number:style="long"/></number:date-style>
<style:style style:name="Thousands" style:family="table-cell" style:data-style-name="N1"/>
<style:style style:name="Date" style:family="table-cell" style:data-style-name="N2"/>
<style:style style:name="White" style:family="table-cell"><style:table-cell-properties fo:background-color="#0b2e5b"/><style:text-properties fo:color="#ffffff" fo:font-weight="bold"/></style:style>
</office:automatic-styles>
<office:body><office:spreadsheet>
${sheets.join("\n")}
</office:spreadsheet></office:body></office:document>
`;
}

function page(item) {
  const passages = w5(item.w5, "md").trimEnd().split("\n\n");
  const body = item.blocks.map((block) => {
    if (block.table) return `<table>${block.table.map((cells, i) => `<tr${i === 0 && block.white_header ? ' class="white"' : ""}>${cells.map((c) => `<td>${xml(c)}</td>`).join("")}</tr>`).join("")}</table>`;
    if (block.page_break) return '<div style="break-after:page"></div>';
    const { level, runs } = runsOf(block, passages);
    return `<${level ? `h${level}` : "p"}>${xml(runs.map((r) => r.text).join(""))}</${level ? `h${level}` : "p"}>`;
  });
  const footer = item.footer ? `@bottom-center{content:"${item.footer.replace("{PAGE}", '" counter(page) "').replace("{PAGES}", '" counter(pages) "')}";font:9pt Calibri}` : "";
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${xml(item.file.replace(/\.pdf$/, ""))}</title>
<style>@page{size:A4;margin:22mm;${footer}}body{font:11pt Calibri}h1{font:bold 17pt Georgia}table{border-collapse:collapse;margin:12pt 0}td{border:1px solid #000;padding:2pt 24pt 2pt 4pt}.white td{background:#0b2e5b;color:#fff;font-weight:bold}</style></head>
<body>${body.join("\n")}</body></html>
`;
}

mkdirSync(join(out, "inputs"), { recursive: true });
const write = (name, text) => writeFileSync(join(out, "inputs", name), text);
for (const item of source.documents) {
  const stem = item.file.replace(/\.(docx|pdf)$/, "");
  if (item.made_by === "LibreOffice") write(`${stem}.fodt`, flatText(item));
  if (item.made_by === "Edge") write(`${stem}.html`, page(item));
}
for (const item of source.workbooks) if (item.made_by === "LibreOffice") write(item.file.replace(/xlsx$/, "fods"), flatSheets(item));
write("contract-password.fodt", flatText({ w5: { document: "process-dispatch", version: 1 }, blocks: [{ p: "This text must not be read. CANARY-REFUSED" }] }));
write("contract-scan.html", `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>contract-scan</title><style>@page{size:A4;margin:0}img{display:block;width:210mm;height:296mm;break-after:page}img:last-child{break-after:auto}body{margin:0}</style></head><body>${["scan-1", "scan-2"].map((n) => `<img src="data:image/png;base64,${picture(n)}">`).join("")}</body></html>\n`);
