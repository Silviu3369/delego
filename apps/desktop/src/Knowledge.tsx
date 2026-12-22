import { FileInput, FilePlus, Network } from "lucide-react";
import { useState } from "react";
import {
  call,
  type DocumentView,
  type KnowledgeImportMap,
  type KnowledgeImportPlanView,
  type KnowledgeImportWaitingView,
  type KnowledgeSchemaView,
  type SyncedFromView,
} from "./core";
import { EntitiesCard, EntityPage, ReviewCard } from "./KnowledgeReview";
import { usePolled } from "./poll";
import { Facts, Glyph, Pill } from "./ui";
import { dataClassText, describe, localTime, pathText, plural, versionText } from "./words";

// M8 T8.5 (ux.md §4.7; ADR-035, 3): Library → Knowledge. A knowledge schema says which entities
// and relations the workspace records; the person adds its file in the shell's Windows dialog and
// enables it, as a skill. A CSV document's rows then become relations "as the document states
// them" (SOURCE): the person maps its columns by their headers, previews what the rows make and
// which they refuse, and imports. Core reads the document, with no model; the import is completed
// only in the native confirmation, which shows Core's own preview. Every count shown is Core's
// answer; a cell's text is the document's. Since M8 T8.7 the page starts with what waits for the
// person (KnowledgeReview.tsx) and lists the entities, each with its page.

/** The most maps of one import (Core's limit). */
export const MAX_MAPS = 16;

/** One map as the person sets it: a relation kind, which of its pairs of kinds, two columns. */
export type MapRow = { relation: string; pair: number; from: string; to: string };

/** The maps the shell is sent: each relation kind with the kinds of its chosen pair. */
export function mapsOf(rows: MapRow[], schema: KnowledgeSchemaView): KnowledgeImportMap[] {
  return rows.flatMap((row) => {
    const kind = schema.relation_kinds.find((declared) => declared.kind === row.relation);
    const pair = kind?.ends[row.pair];
    if (!kind || !pair || !row.from || !row.to) {
      return [];
    }
    return [{ from: { column: row.from, kind: pair.from }, to: { column: row.to, kind: pair.to }, relation: kind.kind }];
  });
}

/** Where a table comes from when Delego cannot vouch for it (M8 T8.5; M9 T9.8: synced from a
 * source, named with its path), in the native confirmation's words; nothing for one added by hand. */
export function originWords(document: { from_inbox: boolean; synced_from?: SyncedFromView }): string {
  if (document.synced_from) {
    return `synced from the source ${document.synced_from.source} (${pathText(document.synced_from.path)}): content Delego cannot vouch for`;
  }
  return document.from_inbox ? "added through the inbox: content Delego cannot vouch for" : "";
}

/** A map in words: "SERVER in column server SUPPLIED_BY SUPPLIER in column supplier". */
export function mapWords(map: KnowledgeImportMap): string {
  return `${map.from.kind} in column ${map.from.column} ${map.relation} ${map.to.kind} in column ${map.to.column}`;
}

/** What an import makes, in the words the native confirmation uses too. */
export function planFacts(plan: KnowledgeImportPlanView): [string, string][] {
  const origin = originWords(plan);
  return [
    ["Document", `${plan.name}, version ${plan.version}, ${dataClassText(plan.data_class).split(":")[0]}` + (origin ? `, ${origin}` : "")],
    ["Rows read", plan.rows.toLocaleString()],
    ["New entities", plan.entities_new.toLocaleString()],
    ["New relations", plan.relations_new.toLocaleString()],
    ["Already known, now also resting on these rows", plan.relations_restated.toLocaleString()],
    ["Already resting on these rows", plan.relations_unchanged.toLocaleString()],
    ["Kept as you decided them", plan.relations_decided.toLocaleString()],
    ["Cells or rows refused", plan.refused_count.toLocaleString()],
    ["Changed since an earlier version", plan.changed_count.toLocaleString()],
    ["Stated by an earlier version, not by this one (each needs a look)", plan.gone_count.toLocaleString()],
  ];
}

/** "and 12 more" when Core counted more than it listed. */
function moreText(listed: number, counted: number): string | null {
  return counted > listed ? `and ${plural(counted - listed, "more", "more")}` : null;
}

function Schemas({ listing, onChanged }: { listing: KnowledgeSchemaView[] | null; onChanged: () => void }) {
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const add = () => {
    setBusy(true);
    setOutcome(null);
    call<{ schema: KnowledgeSchemaView }>("knowledge_schema_choose", {})
      .then((answer) => setOutcome(`Added ${answer.body.schema.name}, version ${answer.body.schema.version}. Enable it to use it.`))
      .catch((error: unknown) => setOutcome(`Not added: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        onChanged();
      });
  };
  const enable = (schema: KnowledgeSchemaView) => {
    setBusy(true);
    setOutcome(null);
    call("knowledge_schema_enable", { digest: schema.digest })
      .then(() => setOutcome(`Enabled ${schema.name}, version ${schema.version}.`))
      .catch((error: unknown) => setOutcome(`Not enabled: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        onChanged();
      });
  };
  const schemas = listing ?? [];
  return (
    <section className="card stack" aria-label="Knowledge schemas">
      <div className="row">
        <h3 className="block-title grow">Knowledge schema</h3>
        <button type="button" className="btn" onClick={add} disabled={busy}>
          <Glyph icon={FilePlus} />
          Add a knowledge schema…
        </button>
      </div>
      <p className="small muted">
        It says which entities and relations Delego records, and which relations an import may make. You choose its file in a Windows
        dialog (.json); at most one is enabled.
      </p>
      {listing && schemas.length === 0 && <p className="muted">No knowledge schema yet.</p>}
      {schemas.length > 0 && (
        <ul className="stack">
          {schemas.map((schema) => (
            <li key={schema.digest} className="row">
              <span className="grow">
                {`${schema.name}, version ${schema.version}`}
                <span className="small muted block">{`Added ${localTime(schema.added_at_ms)}; ${plural(schema.relation_kinds.length, "relation kind", "relation kinds")}`}</span>
              </span>
              {schema.enabled ? (
                <Pill tone="ok">Enabled</Pill>
              ) : (
                <button
                  type="button"
                  className="btn btn-quiet"
                  disabled={busy}
                  aria-label={`Enable ${schema.name}, version ${schema.version}`}
                  onClick={() => enable(schema)}
                >
                  Enable
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}

function PlanView({ plan }: { plan: KnowledgeImportPlanView }) {
  const refusedMore = moreText(plan.refused.length, plan.refused_count);
  const changedMore = moreText(plan.changed.length, plan.changed_count);
  const goneMore = moreText(plan.gone.length, plan.gone_count);
  return (
    <section className="stack" aria-label="What the import makes">
      <Facts rows={planFacts(plan)} />
      {plan.refused.length > 0 && (
        <div>
          <h4 className="block-title">Refused</h4>
          <ul className="small">
            {plan.refused.map((refused, index) => (
              <li key={`${refused.row}-${index}`}>{`Row ${refused.row}: ${refused.reason}`}</li>
            ))}
            {refusedMore && <li className="muted">{refusedMore}</li>}
          </ul>
        </div>
      )}
      {plan.changed.length > 0 && (
        <div>
          <h4 className="block-title">Changed since an earlier version</h4>
          <ul className="small">
            {plan.changed.map((line, index) => (
              <li key={index}>{`${line.from} ${line.kind}: ${line.was} → ${line.now}`}</li>
            ))}
            {changedMore && <li className="muted">{changedMore}</li>}
          </ul>
        </div>
      )}
      {plan.gone.length > 0 && (
        <div>
          <h4 className="block-title">No longer stated (each needs a look)</h4>
          <ul className="small">
            {plan.gone.map((line, index) => (
              <li key={index}>{`${line.from} ${line.kind} ${line.to}`}</li>
            ))}
            {goneMore && <li className="muted">{goneMore}</li>}
          </ul>
        </div>
      )}
    </section>
  );
}

function ImportCard({ schema }: { schema: KnowledgeSchemaView }) {
  const listing = usePolled<{ documents: DocumentView[] }>("document_list");
  // M9 T9.9: one removed from its source is imported no more (Core refuses it).
  const tables = (listing.value?.documents ?? []).filter((doc) => doc.media_type === "text/csv" && !doc.removed);
  const [chosen, setChosen] = useState("");
  const [read, setRead] = useState<KnowledgeImportPlanView | null>(null);
  const [rows, setRows] = useState<MapRow[]>([]);
  const [preview, setPreview] = useState<KnowledgeImportPlanView | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const source = chosen || tables[0]?.source_id || "";
  const empty = (): MapRow => ({ relation: schema.relation_kinds[0]?.kind ?? "", pair: 0, from: "", to: "" });

  const open = () => {
    setBusy(true);
    setOutcome(null);
    setPreview(null);
    call<{ plan: KnowledgeImportPlanView }>("knowledge_import_preview", { source_id: source, maps: [] })
      .then((answer) => {
        setRead(answer.body.plan);
        setRows([empty()]);
      })
      .catch((error: unknown) => setOutcome(`Could not read it: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const change = (index: number, row: Partial<MapRow>) => {
    setPreview(null);
    setRows(rows.map((old, at) => (at === index ? { ...old, ...row } : old)));
  };
  const maps = mapsOf(rows, schema);
  const complete = rows.length > 0 && maps.length === rows.length;
  const look = () => {
    setBusy(true);
    setOutcome(null);
    call<{ plan: KnowledgeImportPlanView }>("knowledge_import_preview", { source_id: read?.source_id, maps })
      .then((answer) => setPreview(answer.body.plan))
      .catch((error: unknown) => setOutcome(`No preview: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const importRows = () => {
    setBusy(true);
    setOutcome(null);
    call<{ plan: KnowledgeImportPlanView }>("knowledge_import", { source_id: read?.source_id, maps })
      .then((answer) => {
        const plan = answer.body.plan;
        setPreview(plan);
        setOutcome(
          `Imported from ${plan.name}, version ${plan.version}: ${plural(plan.relations_new, "new relation", "new relations")} and ${plural(plan.entities_new, "new entity", "new entities")}.`,
        );
      })
      .catch((error: unknown) => setOutcome(`Not imported: ${describe(error)}`))
      .finally(() => setBusy(false));
  };

  return (
    <section className="card stack" aria-label="Import relations from a table">
      <h3 className="block-title">Import relations from a table</h3>
      <p className="small muted">
        {`Each row of a CSV document becomes relations as the document states them, on that row. The relations ${schema.name} allows are the ones you can make. Delego reads the rows with no model; you confirm the import in a separate Windows window.`}
      </p>
      {listing.problem && <p role="alert">{`The documents could not be read: ${listing.problem}`}</p>}
      {listing.value && tables.length === 0 && <p className="muted">No CSV document yet: add one in Documents.</p>}
      {tables.length > 0 && (
        <div className="row">
          <label className="field">
            <span>Table</span>
            <select
              value={source}
              aria-label="CSV document to import"
              onChange={(e) => {
                setChosen(e.target.value);
                setRead(null);
                setRows([]);
                setPreview(null);
              }}
            >
              {tables.map((doc) => (
                <option key={doc.source_id} value={doc.source_id}>
                  {`${versionText(doc)} (${doc.data_class})`}
                </option>
              ))}
            </select>
          </label>
          <button type="button" className="btn btn-primary" onClick={open} disabled={busy || !source}>
            <Glyph icon={FileInput} />
            Import relations from this table…
          </button>
        </div>
      )}
      {read && (
        <div className="stack">
          <p>{`${read.name}, version ${read.version}: ${plural(read.rows, "row", "rows")} of data`}</p>
          <p className="small muted">The first rows, as Delego reads them.</p>
          <table className="tbl" aria-label="The first rows">
            <thead>
              <tr>
                <th scope="col">Row</th>
                {read.header.map((column, index) => (
                  <th key={index} scope="col">
                    {column}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {read.first_rows.map((row) => (
                <tr key={row.row}>
                  <td>{row.row}</td>
                  {row.cells.map((cell, index) => (
                    <td key={index}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          <h4 className="block-title">What each row makes</h4>
          {rows.map((row, index) => {
            const kind = schema.relation_kinds.find((declared) => declared.kind === row.relation);
            const pair = kind?.ends[row.pair];
            const n = index + 1;
            return (
              <div key={index} className="row" role="group" aria-label={`Relation ${n}`}>
                <label className="field">
                  <span>Relation</span>
                  <select
                    value={row.relation}
                    aria-label={`Relation ${n}: kind`}
                    onChange={(e) => change(index, { relation: e.target.value, pair: 0 })}
                  >
                    {schema.relation_kinds.map((declared) => (
                      <option key={declared.kind} value={declared.kind}>
                        {`${declared.kind}: ${declared.says}`}
                      </option>
                    ))}
                  </select>
                </label>
                {kind && kind.ends.length > 1 && (
                  <label className="field">
                    <span>Between</span>
                    <select
                      value={row.pair}
                      aria-label={`Relation ${n}: between`}
                      onChange={(e) => change(index, { pair: Number(e.target.value) })}
                    >
                      {kind.ends.map((end, at) => (
                        <option key={at} value={at}>{`${end.from} and ${end.to}`}</option>
                      ))}
                    </select>
                  </label>
                )}
                <label className="field">
                  <span>{pair ? `${pair.from} in column` : "From column"}</span>
                  <select value={row.from} aria-label={`Relation ${n}: from column`} onChange={(e) => change(index, { from: e.target.value })}>
                    <option value="">Choose a column</option>
                    {read.header.map((column, at) => (
                      <option key={at} value={column}>
                        {column}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="field">
                  <span>{pair ? `${pair.to} in column` : "To column"}</span>
                  <select value={row.to} aria-label={`Relation ${n}: to column`} onChange={(e) => change(index, { to: e.target.value })}>
                    <option value="">Choose a column</option>
                    {read.header.map((column, at) => (
                      <option key={at} value={column}>
                        {column}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className="btn btn-quiet"
                  aria-label={`Remove relation ${n}`}
                  disabled={rows.length === 1}
                  onClick={() => {
                    setPreview(null);
                    setRows(rows.filter((_, at) => at !== index));
                  }}
                >
                  Remove
                </button>
              </div>
            );
          })}
          <div className="row form-foot">
            <button
              type="button"
              className="btn btn-quiet"
              disabled={rows.length >= MAX_MAPS}
              onClick={() => {
                setPreview(null);
                setRows([...rows, empty()]);
              }}
            >
              Add a relation
            </button>
            <button type="button" className="btn" onClick={look} disabled={busy || !complete}>
              Preview
            </button>
            <button type="button" className="btn btn-primary" onClick={importRows} disabled={busy || !complete || !preview}>
              <Glyph icon={Network} />
              Import…
            </button>
          </div>
          {!complete && <p className="small muted">Choose both columns of every relation.</p>}
          {preview && <PlanView plan={preview} />}
        </div>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}

/** One table changed since its last import (M9 T9.8): previewed and imported with the maps that
 * import was confirmed with; the import is completed only in the native confirmation. */
function WaitingImport({ waiting, onDone }: { waiting: KnowledgeImportWaitingView; onDone: () => void }) {
  const [preview, setPreview] = useState<KnowledgeImportPlanView | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const name = `${waiting.name}, version ${waiting.version}`;
  const origin = originWords(waiting);
  const args = { source_id: waiting.source_id, maps: waiting.maps };
  const look = () => {
    setBusy(true);
    setOutcome(null);
    call<{ plan: KnowledgeImportPlanView }>("knowledge_import_preview", args)
      .then((answer) => setPreview(answer.body.plan))
      .catch((error: unknown) => setOutcome(`No preview: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const importRows = () => {
    setBusy(true);
    setOutcome(null);
    call<{ plan: KnowledgeImportPlanView }>("knowledge_import", args)
      .then((answer) => {
        const plan = answer.body.plan;
        setPreview(plan);
        setOutcome(
          `Imported from ${plan.name}, version ${plan.version}: ${plural(plan.relations_new, "new relation", "new relations")} and ${plural(plan.entities_new, "new entity", "new entities")}.`,
        );
        onDone();
      })
      .catch((error: unknown) => setOutcome(`Not imported: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <li className="row-item stack" aria-label={name}>
      {/* Each text of a named row is a paragraph: a screen reader is given only the row's name for
       * text that is directly in it (M9 T9.9). */}
      <div>
        <p>{`${name} (${waiting.data_class})`}</p>
        {origin && <p className="small muted">{origin.charAt(0).toUpperCase() + origin.slice(1)}</p>}
      </div>
      <p className="small">{`Imported last as version ${waiting.imported_version}, with: ${waiting.maps.map(mapWords).join("; ")}`}</p>
      <div className="row">
        <button type="button" className="btn" onClick={look} disabled={busy} aria-label={`Preview ${name}`}>
          Preview
        </button>
        <button type="button" className="btn btn-primary" onClick={importRows} disabled={busy || !preview} aria-label={`Import ${name}…`}>
          <Glyph icon={Network} />
          Import…
        </button>
      </div>
      {preview && <PlanView plan={preview} />}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </li>
  );
}

/** "Tables changed since you imported them" (M9 T9.8): each newer version waits with its maps. */
export function WaitingImports({ imports, more, onDone }: { imports: KnowledgeImportWaitingView[]; more: boolean; onDone: () => void }) {
  if (imports.length === 0) {
    return null;
  }
  return (
    <section className="card stack" aria-label="Tables changed since you imported them">
      <h3 className="block-title">Tables changed since you imported them</h3>
      <p className="small muted">
        A newer version of each waits with the relations you last imported it with. Preview what it makes, then import it; a separate Windows window confirms it. To map it
        differently, import it below.
      </p>
      <ul className="rows">
        {imports.map((waiting) => (
          <WaitingImport key={waiting.source_id} waiting={waiting} onDone={onDone} />
        ))}
      </ul>
      {more && <p className="small">More wait than the 500 shown.</p>}
    </section>
  );
}

export function KnowledgePlace({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
  const schemas = usePolled<{ schemas: KnowledgeSchemaView[] }>("knowledge_schema_list");
  const enabled = (schemas.value?.schemas ?? []).find((schema) => schema.enabled);
  // M8 T8.7: the entity whose page is open, if any.
  const [entity, setEntity] = useState<string | null>(null);
  return (
    <div className="stack">
      {schemas.problem && <p role="alert">{`The knowledge schemas could not be read: ${schemas.problem}`}</p>}
      <ReviewCard
        schema={enabled}
        onOpenRun={onOpenRun}
        imports={(listing, reload) => <WaitingImports imports={listing.imports ?? []} more={listing.imports_more ?? false} onDone={reload} />}
      />
      {entity ? (
        <EntityPage key={entity} id={entity} schema={enabled} onOpenRun={onOpenRun} onOpenEntity={setEntity} onClose={() => setEntity(null)} />
      ) : (
        <EntitiesCard schema={enabled} onOpen={setEntity} />
      )}
      <Schemas listing={schemas.value?.schemas ?? null} onChanged={schemas.reload} />
      {enabled ? (
        <ImportCard key={enabled.digest} schema={enabled} />
      ) : (
        schemas.value && <p className="muted">Enable a knowledge schema first: it says which relations an import may make.</p>
      )}
    </div>
  );
}
