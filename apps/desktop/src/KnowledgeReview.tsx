import { Check, GitMerge, ListChecks } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";
import {
  call,
  type Command,
  type DocumentRemovalView,
  type KnowledgeDocumentView,
  type KnowledgeEntityBriefView,
  type KnowledgeEntityListing,
  type KnowledgeEntityShown,
  type KnowledgeEntityView,
  type KnowledgeMergeProposalView,
  type KnowledgeRelationView,
  type KnowledgeReviewListing,
  type KnowledgeSchemaView,
  type KnowledgeSourceView,
  type PassageText,
} from "./core";
import { usePolled } from "./poll";
import { Glyph, Pill, UntrustedMark } from "./ui";
import { describe, passageFrom, plural, removalWords, versionText } from "./words";

// M8 T8.7 (ux.md §4.7; ADR-035, 2, 9, 10 and 12): Library → Knowledge's review. What runs
// proposed waits for the person's yes, grouped by the document it rests on; the person ticks
// proposals and confirms them in a batch, rejects one, corrects one (its kind and its two ends,
// among the entities Delego records) or merges two entities. A decided relation whose document
// has a newer version needs a look, cleared in batches by "Still holds". Confirming, "Still
// holds", correcting and merging open the native confirmation outside this window, which shows
// Core's own preview of the exact set and its digest; rejecting and undoing a merge narrow and
// need none. Every name shown is words from documents or a model's, never an instruction.

/** The most entities Core lists in one page. */
export const ENTITY_PAGE = 500;

/** The words of a tier, as the window says them. */
export function tierWords(tier: string): string {
  switch (tier) {
    case "SOURCE":
      return "As a document states it";
    case "CONFIRMED":
      return "Confirmed by you";
    default:
      return "Proposed by a task's model";
  }
}

/** How a name's statement came, in words: the run that read untrusted content is the proposer's,
 * also once the person confirmed the name. A SOURCE name is code's, from a table: no task
 * proposed it, and the table itself is the content Delego cannot vouch for (M9 T9.10). */
export function statementWords(statement: { tier: string; tainted: boolean }): string {
  const words = tierWords(statement.tier);
  if (!statement.tainted) {
    return words;
  }
  switch (statement.tier) {
    case "SOURCE":
      return `${words}, content Delego cannot vouch for`;
    case "INFERRED":
      return `${words}, which had read content Delego cannot vouch for`;
    default:
      return `${words}; proposed by a task that had read content Delego cannot vouch for`;
  }
}

/** An entity by the name Core gave it; one Core did not name is one this window may not see. */
export function entityName(id: string, entities: KnowledgeEntityBriefView[]): string {
  return entities.find((entity) => entity.entity_id === id)?.name || "an entity not shown here";
}

/** A relation in words: "FreightDesk RUNS_ON HFX-APP01". */
export function relationText(relation: { kind: string; from: string; to: string }, entities: KnowledgeEntityBriefView[]): string {
  return `${entityName(relation.from, entities)} ${relation.kind} ${entityName(relation.to, entities)}`;
}

export function documentText(document: KnowledgeDocumentView | undefined): string {
  return document ? versionText(document) : "a document not shown here";
}

/** Where a record rests: "row 12 of servers.csv, version 2" or "passage 3 of it-notes.md, version 1". */
export function sourceText(source: KnowledgeSourceView, documents: KnowledgeDocumentView[]): string {
  const document = documentText(documents.find((each) => each.source_id === source.source_id));
  if (source.row !== undefined && source.row !== null) {
    return `row ${source.row} of ${document}`;
  }
  return `passage ${source.passage ?? 0} of ${document}`;
}

/** Relations grouped by a document version, in Core's order: `key` says which version each
 * one's group is. */
export type DocumentGroup = {
  key: string;
  document: KnowledgeDocumentView | undefined;
  relations: KnowledgeRelationView[];
  /** M9 T9.8: the removal the group's relations need a look for, when it is one. */
  removal?: DocumentRemovalView;
};

/** The newer versions and removals a decision on `relations` names (M9 T9.8): those the window
 * showed, once each. Core refuses the decision if they changed since. Empty ones are left out. */
export function marksOf(relations: KnowledgeRelationView[]): { newer_versions?: string[]; removals?: string[] } {
  const newer = [...new Set(relations.flatMap((relation) => relation.newer_versions ?? []))];
  const removals = [...new Set(relations.flatMap((relation) => (relation.removals ?? []).map((removal) => removal.removal_id)))];
  return { ...(newer.length > 0 ? { newer_versions: newer } : {}), ...(removals.length > 0 ? { removals } : {}) };
}

/** "Needs a look" (M8 T8.7; M9 T9.8): grouped by the newer version, else by the removal. */
export function lookGroups(relations: KnowledgeRelationView[], documents: KnowledgeDocumentView[]): DocumentGroup[] {
  const groups: DocumentGroup[] = [];
  for (const relation of relations) {
    const newer = relation.newer_versions?.[0];
    const removal = newer === undefined ? relation.removals?.[0] : undefined;
    const key = newer !== undefined ? `newer:${newer}` : removal ? `removed:${removal.removal_id}` : "";
    let group = groups.find((each) => each.key === key);
    if (!group) {
      const source = newer ?? removal?.source_id;
      group = { key, document: documents.find((each) => each.source_id === source), relations: [], removal };
      groups.push(group);
    }
    group.relations.push(relation);
  }
  return groups;
}

export function groupsByDocument(
  relations: KnowledgeRelationView[],
  documents: KnowledgeDocumentView[],
  key: (relation: KnowledgeRelationView) => string | undefined,
): DocumentGroup[] {
  const groups: DocumentGroup[] = [];
  for (const relation of relations) {
    const source = key(relation) ?? "";
    let group = groups.find((each) => each.key === source);
    if (!group) {
      group = { key: source, document: documents.find((each) => each.source_id === source), relations: [] };
      groups.push(group);
    }
    group.relations.push(relation);
  }
  return groups;
}

/** The kinds of entity a schema's relations join, in the order it declares them. */
export function entityKinds(schema: KnowledgeSchemaView): string[] {
  const kinds: string[] = [];
  for (const kind of schema.relation_kinds) {
    for (const end of kind.ends) {
      for (const each of [end.from, end.to]) {
        if (!kinds.includes(each)) {
          kinds.push(each);
        }
      }
    }
  }
  return kinds;
}

/** The name a list shows for an entity, as Core names it: its own names before those of the
 * entities merged into it, a name an import or the person stated before a proposed one. */
export function firstName(entity: KnowledgeEntityView): string {
  const own = (name: KnowledgeEntityView["names"][number]) => name.statements.some((statement) => statement.entity_id === entity.entity_id);
  const decided = (name: KnowledgeEntityView["names"][number]) => name.statements.some((statement) => statement.tier !== "INFERRED");
  const shown =
    entity.names.find((name) => own(name) && decided(name)) ?? entity.names.find(own) ?? entity.names.find(decided) ?? entity.names[0];
  return shown?.name ?? "an entity with no name shown here";
}

/** What a decision changed, in a sentence, from Core's answer. */
function decidedWords(count: number, one: string, many: string): string {
  return `${plural(count, "relation", "relations")} ${count === 1 ? one : many}.`;
}

/** Calls a command that decides, and says how it ended. */
function useDecide(onChanged: () => void) {
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const decide = useCallback(
    <Body,>(command: Command, args: Record<string, unknown>, done: (body: Body) => string, after?: () => void) => {
      setBusy(true);
      setOutcome(null);
      call<Body>(command, args)
        .then((answer) => {
          setOutcome(done(answer.body));
          after?.();
        })
        .catch((error: unknown) => setOutcome(`Not changed: ${describe(error)}`))
        .finally(() => {
          setBusy(false);
          onChanged();
        });
    },
    [onChanged],
  );
  return { busy, outcome, decide };
}

/** The passages a record rests on, each opened on request, and the task that proposed it. */
function Grounds({
  sources,
  documents,
  run,
  onOpenRun,
}: {
  sources: KnowledgeSourceView[];
  documents: KnowledgeDocumentView[];
  run: string | null | undefined;
  onOpenRun: (runId: string) => void;
}) {
  const [passage, setPassage] = useState<PassageText | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const show = (source: KnowledgeSourceView) => {
    setProblem(null);
    call<PassageText>("passage_get", { source_id: source.source_id, passage: source.passage })
      .then((answer) => setPassage(answer.body))
      .catch((error: unknown) => setProblem(`The passage could not be read: ${describe(error)}`));
  };
  return (
    <div className="stack">
      <p className="small muted">{`Rests on ${sources.map((source) => sourceText(source, documents)).join("; ")}`}</p>
      <div className="row">
        {run && (
          <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(run)}>
            Open the task that proposed it
          </button>
        )}
        {sources
          .filter((source) => source.passage !== undefined && source.passage !== null)
          .map((source) => (
            <button key={`${source.source_id}-${source.passage}`} type="button" className="btn btn-quiet" onClick={() => show(source)}>
              {`Show passage ${source.passage}`}
            </button>
          ))}
      </div>
      {passage && (
        <blockquote className="quote">
          <p className="small muted">{`${passageFrom(passage)}:`}</p>
          <p>{passage.text}</p>
        </blockquote>
      )}
      {problem && <p role="alert">{problem}</p>}
    </div>
  );
}

/** The entities of one kind, first page, for a choice of an end or a merge. */
function useEntitiesOf(kind: string | undefined) {
  const [listing, setListing] = useState<KnowledgeEntityListing | null>(null);
  useEffect(() => {
    if (!kind) {
      setListing(null);
      return;
    }
    let active = true;
    call<KnowledgeEntityListing>("knowledge_entity_list", { kind })
      .then((answer) => active && setListing(answer.body))
      .catch(() => active && setListing({ entities: [], more: false }));
    return () => {
      active = false;
    };
  }, [kind]);
  return listing;
}

function EntityChoice({ label, kind, value, onChange, except }: { label: string; kind: string | undefined; value: string; onChange: (id: string) => void; except?: string[] }) {
  const listing = useEntitiesOf(kind);
  const choices = (listing?.entities ?? []).filter((entity) => !(except ?? []).includes(entity.entity_id));
  return (
    <label className="field">
      <span>{label}</span>
      <select value={value} aria-label={label} onChange={(e) => onChange(e.target.value)}>
        <option value="">Choose an entity</option>
        {choices.map((entity) => (
          <option key={entity.entity_id} value={entity.entity_id}>
            {firstName(entity)}
          </option>
        ))}
      </select>
    </label>
  );
}

/** "Correct…": the person's statement, a kind of the schema and two entities Delego records. */
function CorrectForm({
  relation,
  schema,
  entities,
  busy,
  onCorrect,
}: {
  relation: KnowledgeRelationView;
  schema: KnowledgeSchemaView;
  entities: KnowledgeEntityBriefView[];
  busy: boolean;
  onCorrect: (args: { relation_version_id: string; kind: string; from: string; to: string }) => void;
}) {
  const kindOf = (id: string) => entities.find((entity) => entity.entity_id === id)?.kind;
  const startPair = (kind: string) =>
    Math.max(
      0,
      schema.relation_kinds.find((declared) => declared.kind === kind)?.ends.findIndex((end) => end.from === kindOf(relation.from) && end.to === kindOf(relation.to)) ?? 0,
    );
  const [kind, setKind] = useState(relation.kind);
  const [pair, setPair] = useState(startPair(relation.kind));
  const [from, setFrom] = useState(relation.from);
  const [to, setTo] = useState(relation.to);
  const declared = schema.relation_kinds.find((each) => each.kind === kind);
  const ends = declared?.ends[pair];
  const changed = kind !== relation.kind || from !== relation.from || to !== relation.to;
  return (
    <div className="stack review-form" role="group" aria-label={`Correct ${relationText(relation, entities)}`}>
      <p className="small">Your statement</p>
      <div className="row">
        <label className="field">
          <span>Relation</span>
          <select
            value={kind}
            aria-label="Your statement: relation"
            onChange={(e) => {
              setKind(e.target.value);
              setPair(0);
              setFrom("");
              setTo("");
            }}
          >
            {schema.relation_kinds.map((each) => (
              <option key={each.kind} value={each.kind}>{`${each.kind}: ${each.says}`}</option>
            ))}
          </select>
        </label>
        {declared && declared.ends.length > 1 && (
          <label className="field">
            <span>Between</span>
            <select
              value={pair}
              aria-label="Your statement: between"
              onChange={(e) => {
                setPair(Number(e.target.value));
                setFrom("");
                setTo("");
              }}
            >
              {declared.ends.map((end, at) => (
                <option key={at} value={at}>{`${end.from} and ${end.to}`}</option>
              ))}
            </select>
          </label>
        )}
        <EntityChoice label={`Your statement: ${ends?.from ?? "from"}`} kind={ends?.from} value={from} onChange={setFrom} />
        <EntityChoice label={`Your statement: ${ends?.to ?? "to"}`} kind={ends?.to} value={to} onChange={setTo} />
      </div>
      <p className="small muted">Its ends are entities Delego already records. If the right one is not among them, reject the proposal.</p>
      <div className="row form-foot">
        <button
          type="button"
          className="btn btn-primary"
          disabled={busy || !changed || !from || !to || from === to}
          onClick={() => onCorrect({ relation_version_id: relation.relation_version_id, kind, from, to })}
        >
          Confirm my statement…
        </button>
      </div>
    </div>
  );
}

/** One relation of a list, with its grounds, a tick when it can be decided in a batch, and its
 * own decisions. */
function RelationItem({
  relation,
  entities,
  documents,
  schema,
  ticked,
  onTick,
  busy,
  onReject,
  onCorrect,
  onOpenRun,
  onOpenEntity,
}: {
  relation: KnowledgeRelationView;
  entities: KnowledgeEntityBriefView[];
  documents: KnowledgeDocumentView[];
  schema: KnowledgeSchemaView | undefined;
  ticked?: boolean;
  onTick?: (on: boolean) => void;
  busy: boolean;
  onReject?: () => void;
  onCorrect?: (args: { relation_version_id: string; kind: string; from: string; to: string }) => void;
  onOpenRun: (runId: string) => void;
  onOpenEntity?: (entityId: string) => void;
}) {
  const [correcting, setCorrecting] = useState(false);
  const text = relationText(relation, entities);
  const voice = relation.tier === "INFERRED" ? `${tierWords(relation.tier)}${relation.tainted ? ", which had read content Delego cannot vouch for" : ""} · not verified` : tierWords(relation.tier);
  return (
    <li className="row-item stack" aria-label={text}>
      <div className="row">
        {onTick && <input type="checkbox" checked={ticked ?? false} disabled={busy} aria-label={`Choose ${text}`} onChange={(e) => onTick(e.target.checked)} />}
        {/* Paragraphs, so that a screen reader is given them besides the row's name (M9 T9.9). */}
        <div className="grow">
          <p>{text}</p>
          <p className="small muted">{`${voice} · ${relation.data_class}`}</p>
        </div>
        {relation.needs_look && <Pill tone="warn">Needs a look</Pill>}
        {onOpenEntity && (
          <>
            <button type="button" className="btn btn-quiet" onClick={() => onOpenEntity(relation.from)} aria-label={`Open ${entityName(relation.from, entities)}`}>
              {entityName(relation.from, entities)}
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => onOpenEntity(relation.to)} aria-label={`Open ${entityName(relation.to, entities)}`}>
              {entityName(relation.to, entities)}
            </button>
          </>
        )}
      </div>
      <Grounds sources={relation.sources} documents={documents} run={relation.proposed_by_run} onOpenRun={onOpenRun} />
      {(relation.newer_versions ?? []).length > 0 && (
        <p className="small">{`Newer since: ${(relation.newer_versions ?? []).map((id) => documentText(documents.find((each) => each.source_id === id))).join("; ")}`}</p>
      )}
      {(relation.removals ?? []).length > 0 && (
        <p className="small">{`Removed from its source: ${(relation.removals ?? [])
          .map((removal) => `${documentText(documents.find((each) => each.source_id === removal.source_id))} (${removalWords(removal.reason)})`)
          .join("; ")}`}</p>
      )}
      {(onReject || onCorrect) && (
        <div className="row">
          {onReject && (
            <button type="button" className="btn btn-quiet" disabled={busy} onClick={onReject} aria-label={`Reject ${text}`}>
              Reject
            </button>
          )}
          {onCorrect && schema && (
            <button type="button" className="btn btn-quiet" disabled={busy} aria-expanded={correcting} onClick={() => setCorrecting((on) => !on)} aria-label={`Correct ${text}…`}>
              Correct…
            </button>
          )}
        </div>
      )}
      {correcting && onCorrect && schema && <CorrectForm relation={relation} schema={schema} entities={entities} busy={busy} onCorrect={onCorrect} />}
    </li>
  );
}

/** A group of relations of one document, ticked and decided together. */
function BatchGroup({
  title,
  group,
  listing,
  schema,
  action,
  busy,
  decide,
  onOpenRun,
}: {
  title: string;
  group: DocumentGroup;
  listing: KnowledgeReviewListing;
  schema: KnowledgeSchemaView | undefined;
  action: "CONFIRM" | "LOOK";
  busy: boolean;
  decide: ReturnType<typeof useDecide>["decide"];
  onOpenRun: (runId: string) => void;
}) {
  const [ticked, setTicked] = useState<string[]>([]);
  // Only what is still listed counts: a decided proposal leaves the list, and its tick with it.
  const chosen = ticked.filter((id) => group.relations.some((relation) => relation.relation_version_id === id));
  const all = group.relations.length > 0 && chosen.length === group.relations.length;
  const tick = (id: string, on: boolean) => setTicked(on ? [...chosen, id] : chosen.filter((each) => each !== id));
  const n = chosen.length;
  // A decision names the newer versions and removals the window showed for the relations ticked
  // (M9 T9.8): Core refuses it if a document changed since, so the person never decides against
  // a version or a removal they were not shown.
  const shownMarks = marksOf(group.relations.filter((relation) => chosen.includes(relation.relation_version_id)));
  return (
    <section className="card stack" aria-label={title}>
      <div className="row">
        <h4 className="block-title grow">{title}</h4>
        <label className="small">
          <input type="checkbox" checked={all} disabled={busy} onChange={(e) => setTicked(e.target.checked ? group.relations.map((relation) => relation.relation_version_id) : [])} />{" "}
          Choose all
        </label>
      </div>
      <ul className="rows">
        {group.relations.map((relation) => (
          <RelationItem
            key={relation.relation_version_id}
            relation={relation}
            entities={listing.entities}
            documents={listing.documents}
            schema={schema}
            ticked={chosen.includes(relation.relation_version_id)}
            onTick={(on) => tick(relation.relation_version_id, on)}
            busy={busy}
            onReject={
              action === "CONFIRM"
                ? () => decide("knowledge_reject", { relation_version_id: relation.relation_version_id }, () => `Rejected: ${relationText(relation, listing.entities)}.`)
                : undefined
            }
            onCorrect={action === "CONFIRM" ? (args) => decide("knowledge_correct", { ...args, ...marksOf([relation]) }, () => "Corrected: your statement is confirmed.") : undefined}
            onOpenRun={onOpenRun}
          />
        ))}
      </ul>
      <div className="row form-foot">
        {action === "CONFIRM" ? (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || n === 0}
            onClick={() =>
              decide<{ relations: KnowledgeRelationView[] }>("knowledge_confirm", { relation_version_ids: chosen, ...shownMarks }, (body) => decidedWords(body.relations.length, "confirmed", "confirmed"), () => setTicked([]))
            }
          >
            <Glyph icon={Check} />
            {`Confirm ${n}…`}
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || n === 0}
            onClick={() =>
              decide<{ relations: KnowledgeRelationView[] }>("knowledge_look", { relation_version_ids: chosen, ...shownMarks }, (body) => decidedWords(body.relations.length, "still holds", "still hold"), () => setTicked([]))
            }
          >
            <Glyph icon={ListChecks} />
            {`Still holds ${n}…`}
          </button>
        )}
      </div>
    </section>
  );
}

function MergeProposal({
  proposal,
  listing,
  busy,
  decide,
  onOpenRun,
}: {
  proposal: KnowledgeMergeProposalView;
  listing: KnowledgeReviewListing;
  busy: boolean;
  decide: ReturnType<typeof useDecide>["decide"];
  onOpenRun: (runId: string) => void;
}) {
  const [kept, setKept] = useState(proposal.one);
  const one = entityName(proposal.one, listing.entities);
  const other = entityName(proposal.other, listing.entities);
  const kind = listing.entities.find((entity) => entity.entity_id === proposal.one)?.kind ?? "";
  const title = `${one} and ${other}${kind ? ` (${kind})` : ""}`;
  const merged = kept === proposal.one ? proposal.other : proposal.one;
  return (
    <li className="row-item stack" aria-label={`Merge ${title}`}>
      <div className="row">
        <div className="grow">
          <p>{`Proposed to be one: ${title}`}</p>
          <p className="small muted">{`${tierWords("INFERRED")}${proposal.tainted ? ", which had read content Delego cannot vouch for" : ""} · not verified · ${proposal.data_class}`}</p>
        </div>
        {proposal.already_one && <Pill tone="ok">Already one</Pill>}
      </div>
      <Grounds sources={proposal.sources} documents={listing.documents} run={proposal.proposed_by_run} onOpenRun={onOpenRun} />
      {proposal.already_one ? (
        <p className="small">You merged them already: nothing is left to merge. Reject the proposal to clear it.</p>
      ) : (
        <div className="small grant-pick" role="radiogroup" aria-label={`Which to keep of ${title}`}>
          <span>Keep:</span>
          {[proposal.one, proposal.other].map((id) => (
            <label key={id}>
              <input type="radio" name={`keep-${proposal.merge_proposal_id}`} checked={kept === id} disabled={busy} onChange={() => setKept(id)} /> {entityName(id, listing.entities)}
            </label>
          ))}
        </div>
      )}
      <div className="row form-foot">
        <button
          type="button"
          className="btn btn-quiet"
          disabled={busy}
          onClick={() => decide("knowledge_merge_reject", { merge_proposal_id: proposal.merge_proposal_id }, () => `The proposal to merge ${title} is rejected.`)}
          aria-label={`Reject the merge of ${title}`}
        >
          Reject
        </button>
        {!proposal.already_one && (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy}
            onClick={() =>
              decide("knowledge_merge", { kept, merged, merge_proposal_id: proposal.merge_proposal_id }, () => `Merged: ${entityName(merged, listing.entities)} is read as ${entityName(kept, listing.entities)}.`)
            }
            aria-label={`Merge ${title}…`}
          >
            <Glyph icon={GitMerge} />
            Merge…
          </button>
        )}
      </div>
    </li>
  );
}

/** The documents a task's model said state no relation (M9 T9.12): apart from the proposals, closed
 * until the person opens it, and never as known. */
function SaidToStateNothing({ listing, onOpenRun }: { listing: KnowledgeReviewListing; onOpenRun: (runId: string) => void }) {
  const said = listing.no_relations ?? [];
  if (said.length === 0) {
    return null;
  }
  // The style shows it in capitals, which Windows would read out as they are: its name says it.
  const title = `Said to state no relation: ${listing.no_relations_more ? "more than " : ""}${plural(said.length, "document", "documents")}`;
  return (
    <details className="card" aria-label={title}>
      <summary className="block-title" aria-label={title}>
        {title}
      </summary>
      <p className="small muted">
        Delego checked only that the task read the whole document. A document leaves this list once a relation or a merge rests on it, once it changes or is removed, or once you enable another schema.
      </p>
      <ul className="rows" aria-label="Documents said to state no relation">
        {said.map((one) => {
          const document = documentText(listing.documents.find((each) => each.source_id === one.source_id));
          return (
            <li key={one.source_id} className="row-item">
              <span className="grow">
                <UntrustedMark source="A task's model said so">{document}</UntrustedMark>
              </span>
              <button type="button" className="btn btn-quiet" aria-label={`Open the task that said so of ${document}`} onClick={() => onOpenRun(one.run_id)}>
                Open the task
              </button>
            </li>
          );
        })}
      </ul>
      {listing.no_relations_more && <p className="small">More than the 500 shown.</p>}
    </details>
  );
}

/** "Proposed, waiting for your yes" and "Needs a look". */
export function ReviewCard({
  schema,
  onOpenRun,
  imports,
}: {
  schema: KnowledgeSchemaView | undefined;
  onOpenRun: (runId: string) => void;
  /** M9 T9.8: the tables waiting to be imported again, drawn by Library → Knowledge. Above
   * "Needs a look": importing one settles what its rows still state (M9 T9.10). */
  imports?: (listing: KnowledgeReviewListing, reload: () => void) => ReactNode;
}) {
  const review = usePolled<KnowledgeReviewListing>("knowledge_review");
  const { busy, outcome, decide } = useDecide(review.reload);
  const listing = review.value;
  const proposals = listing ? groupsByDocument(listing.proposals, listing.documents, (relation) => relation.sources[0]?.source_id) : [];
  const looks = listing ? lookGroups(listing.to_look_at, listing.documents) : [];
  return (
    <div className="stack">
      {review.problem && <p role="alert">{`What waits could not be read: ${review.problem}`}</p>}
      <section className="stack" aria-label="Proposed, waiting for your yes">
        <h3 className="block-title">Proposed, waiting for your yes</h3>
        <p className="small muted">
          What a task's model proposed from your documents. Tick the ones that hold and confirm them; Delego asks in a separate Windows window, which shows how many,
          from which document and the new entities they name. Rejecting needs no confirmation.
        </p>
        {listing && listing.proposals.length === 0 && listing.merges.length === 0 && <p className="muted">Nothing waits for your yes.</p>}
        {listing &&
          proposals.map((group) => (
            <BatchGroup
              key={group.key}
              title={`From ${documentText(group.document)}`}
              group={group}
              listing={listing}
              schema={schema}
              action="CONFIRM"
              busy={busy}
              decide={decide}
              onOpenRun={onOpenRun}
            />
          ))}
        {listing?.proposals_more && <p className="small">More wait than the 500 shown: decide these first.</p>}
        {listing && listing.merges.length > 0 && (
          <section className="card stack" aria-label="Entities proposed to be one">
            <h4 className="block-title">Entities proposed to be one</h4>
            <ul className="rows">
              {listing.merges.map((proposal) => (
                <MergeProposal key={proposal.merge_proposal_id} proposal={proposal} listing={listing} busy={busy} decide={decide} onOpenRun={onOpenRun} />
              ))}
            </ul>
            {listing.merges_more && <p className="small">More wait than the 500 shown.</p>}
          </section>
        )}
        {listing && <SaidToStateNothing listing={listing} onOpenRun={onOpenRun} />}
      </section>
      {listing && imports?.(listing, review.reload)}
      <section className="stack" aria-label="Needs a look">
        <h3 className="block-title">Needs a look</h3>
        <p className="small muted">
          Relations whose document has a newer version, or was removed from its source. If they still hold, say so; a separate Windows window confirms it. If one no longer
          holds, import the new version of a table, or correct or reject it on its entity's page.
        </p>
        {listing && listing.to_look_at.length === 0 && <p className="muted">Nothing needs a look.</p>}
        {listing &&
          looks.map((group) => (
            <BatchGroup
              key={group.key}
              title={group.removal ? `${documentText(group.document)} was removed: ${removalWords(group.removal.reason)}` : `${documentText(group.document)} is newer`}
              group={group}
              listing={listing}
              schema={schema}
              action="LOOK"
              busy={busy}
              decide={decide}
              onOpenRun={onOpenRun}
            />
          ))}
        {listing?.to_look_at_more && <p className="small">More need a look than the 500 shown.</p>}
      </section>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </div>
  );
}

/** An entity's page: its names, its relations by tier, what it rests on, and merging. */
export function EntityPage({
  id,
  schema,
  onOpenRun,
  onOpenEntity,
  onClose,
}: {
  id: string;
  schema: KnowledgeSchemaView | undefined;
  onOpenRun: (runId: string) => void;
  onOpenEntity: (entityId: string) => void;
  onClose: () => void;
}) {
  const [shown, setShown] = useState<KnowledgeEntityShown | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [reads, setReads] = useState(0);
  const reload = useCallback(() => setReads((n) => n + 1), []);
  const { busy, outcome, decide } = useDecide(reload);
  const [mergeWith, setMergeWith] = useState("");
  useEffect(() => {
    let active = true;
    call<KnowledgeEntityShown>("knowledge_entity_show", { entity_id: id })
      .then((answer) => {
        if (active) {
          setShown(answer.body);
          setProblem(null);
        }
      })
      .catch((error: unknown) => active && setProblem(describe(error)));
    return () => {
      active = false;
    };
  }, [id, reads]);
  if (problem) {
    return (
      <section className="card stack" aria-label="Entity">
        <p role="alert">{`The entity could not be read: ${problem}`}</p>
        <button type="button" className="btn btn-quiet" onClick={onClose}>
          Back to the entities
        </button>
      </section>
    );
  }
  if (!shown) {
    return null;
  }
  const entity = shown.entity;
  const name = firstName(entity);
  const entities = shown.entities.some((each) => each.entity_id === entity.entity_id)
    ? shown.entities
    : [...shown.entities, { entity_id: entity.entity_id, kind: entity.kind, name, proposed_only: false }];
  const tiers: ["SOURCE" | "CONFIRMED" | "INFERRED", string][] = [
    ["SOURCE", "As your documents state them"],
    ["CONFIRMED", "Confirmed by you"],
    ["INFERRED", "Proposed, waiting for your yes"],
  ];
  const runs = [...new Set(shown.relations.map((relation) => relation.proposed_by_run).filter((run): run is string => !!run))];
  const namesOf = (merged: string) =>
    entity.names
      .filter((each) => each.statements.some((statement) => statement.entity_id === merged))
      .map((each) => each.name)
      .join(", ") || "an entity";
  return (
    <section className="card stack" aria-label={`Entity ${name}`}>
      <div className="row">
        <h3 className="block-title grow">{`${name} (${entity.kind})`}</h3>
        <button type="button" className="btn btn-quiet" onClick={onClose}>
          Back to the entities
        </button>
      </div>
      <section aria-label="Its names">
        <h4 className="small">Its names</h4>
        <ul className="rows">
          {entity.names.map((each) => (
            <li key={each.name} className="row-item">
              <span className="grow">
                {each.name}
                {each.statements.map((statement) => (
                  <span key={statement.name_statement_id} className="small muted block">
                    {`${statementWords(statement)}: ${sourceText(statement.source, shown.documents)}`}
                  </span>
                ))}
              </span>
            </li>
          ))}
        </ul>
      </section>
      {entity.merged.length > 0 && (
        <section aria-label="Read as it">
          <h4 className="small">Read as it, since you merged them</h4>
          <ul className="rows">
            {entity.merged.map((merged) => (
              <li key={merged} className="row-item">
                <span className="grow">{namesOf(merged)}</span>
                <button
                  type="button"
                  className="btn btn-quiet"
                  disabled={busy}
                  onClick={() => decide("knowledge_merge_undo", { merged }, () => `The merge is undone: ${namesOf(merged)} is an entity of its own again.`)}
                  aria-label={`Undo the merge of ${namesOf(merged)}`}
                >
                  Undo the merge
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {tiers.map(([tier, title]) => {
        const relations = shown.relations.filter((relation) => relation.tier === tier);
        return (
          relations.length > 0 && (
            <section key={tier} aria-label={title}>
              <h4 className="small">{title}</h4>
              <ul className="rows">
                {relations.map((relation) => (
                  <RelationItem
                    key={relation.relation_version_id}
                    relation={relation}
                    entities={entities}
                    documents={shown.documents}
                    schema={schema}
                    busy={busy}
                    onReject={() => decide("knowledge_reject", { relation_version_id: relation.relation_version_id }, () => `Rejected: ${relationText(relation, entities)}.`)}
                    onCorrect={(args) => decide("knowledge_correct", { ...args, ...marksOf([relation]) }, () => "Corrected: your statement is confirmed.")}
                    onOpenRun={onOpenRun}
                    onOpenEntity={(other) => other !== entity.entity_id && onOpenEntity(other)}
                  />
                ))}
              </ul>
            </section>
          )
        );
      })}
      {shown.relations.length === 0 && <p className="muted">No relation of it yet.</p>}
      {shown.more && <p className="small">It has more relations than the 500 shown.</p>}
      <section className="stack" aria-label="Related">
        <h4 className="small">Related</h4>
        <p className="small muted">The documents its names and relations rest on, and the tasks that proposed them.</p>
        <ul className="rows" aria-label="Documents they rest on">
          {shown.documents.map((document) => (
            <li key={document.source_id} className="row-item">{`${documentText(document)} (${document.data_class})`}</li>
          ))}
        </ul>
        {runs.length > 0 && (
          <ul className="rows" aria-label="Tasks that proposed them">
            {runs.map((run, n) => (
              <li key={run} className="row-item">
                <span className="grow">{`A task that proposed some of them (${n + 1} of ${runs.length})`}</span>
                <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(run)}>
                  Open
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
      <section className="stack review-form" aria-label={`Merge with ${name}`}>
        <div className="row">
          <EntityChoice label={`Merge into ${name}`} kind={entity.kind} value={mergeWith} onChange={setMergeWith} except={[entity.entity_id, ...entity.merged]} />
          <button
            type="button"
            className="btn"
            disabled={busy || !mergeWith}
            onClick={() => decide("knowledge_merge", { kept: entity.entity_id, merged: mergeWith }, () => `Merged into ${name}.`, () => setMergeWith(""))}
          >
            <Glyph icon={GitMerge} />
            Merge with…
          </button>
        </div>
        <p className="small muted">{`The entity you choose is read as ${name} from then on; a separate Windows window confirms it, and you can undo it here.`}</p>
      </section>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}

/** Entities, listed by kind, 500 a page. */
export function EntitiesCard({ schema, onOpen }: { schema: KnowledgeSchemaView | undefined; onOpen: (entityId: string) => void }) {
  const [kind, setKind] = useState("");
  const [offset, setOffset] = useState(0);
  const listing = usePolled<KnowledgeEntityListing>("knowledge_entity_list", kind ? { kind, offset } : { offset });
  const kinds = schema ? entityKinds(schema) : [];
  const entities = listing.value?.entities ?? [];
  const groups = (kind ? [kind] : [...new Set(entities.map((entity) => entity.kind))]).map((each) => ({
    kind: each,
    entities: entities.filter((entity) => entity.kind === each),
  }));
  return (
    <section className="card stack" aria-label="Entities">
      <div className="row">
        <h3 className="block-title grow">Entities</h3>
        <label className="field">
          <span>Kind</span>
          <select
            value={kind}
            aria-label="Kind of entity"
            onChange={(e) => {
              setKind(e.target.value);
              setOffset(0);
            }}
          >
            <option value="">Every kind</option>
            {kinds.map((each) => (
              <option key={each} value={each}>
                {each}
              </option>
            ))}
          </select>
        </label>
      </div>
      {listing.problem && <p role="alert">{`The entities could not be read: ${listing.problem}`}</p>}
      {listing.value && entities.length === 0 && <p className="muted">No entity yet: import a table or confirm what a task proposed.</p>}
      {groups.map((group) =>
        group.entities.length > 0 ? (
          <section key={group.kind} aria-label={group.kind}>
            <h4 className="small">{group.kind}</h4>
            <ul className="rows">
              {group.entities.map((entity) => (
                <li key={entity.entity_id} className="row-item">
                  <span className="grow">
                    {firstName(entity)}
                    {entity.names.length > 1 && (
                      <span className="small muted block">{`Also: ${entity.names
                        .map((each) => each.name)
                        .filter((each) => each !== firstName(entity))
                        .join(", ")}`}</span>
                    )}
                  </span>
                  <button type="button" className="btn btn-quiet" onClick={() => onOpen(entity.entity_id)} aria-label={`Open ${firstName(entity)}`}>
                    Open
                  </button>
                </li>
              ))}
            </ul>
          </section>
        ) : null,
      )}
      <div className="row">
        <button type="button" className="btn btn-quiet" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - ENTITY_PAGE))}>
          {`Previous ${ENTITY_PAGE}`}
        </button>
        <button type="button" className="btn btn-quiet" disabled={!listing.value?.more} onClick={() => setOffset(offset + ENTITY_PAGE)}>
          {`Next ${ENTITY_PAGE}`}
        </button>
      </div>
    </section>
  );
}
