import { useCallback, useEffect, useId, useState } from "react";
import { RefreshCw } from "lucide-react";
import { call, isRejection, type KnowledgeRelatedListing, type RelatedItemView, type RelatedView, type RelationsListing } from "./core";
import { documentText, relationText, tierWords } from "./KnowledgeReview";
import { Glyph } from "./ui";
import { describe, fileWords, versionText } from "./words";

// M7 T7.13 (architecture.md §17, ADR-020): "Related" on a task's, an output's and a document's
// page. What Delego's own records state, at most two steps away and at most 50, never anything
// with secret data (Core leaves it out). A list grouped by relation, in headings and lists a
// keyboard and a screen reader walk; no drawn graph. "Retrieved", "given to its model" and
// "cited" stay apart. A task an agent's plan wrote, or a plan an agent named, is never named by
// those words here: the item says an agent proposed it.

/** M8 T8.7 (ADR-035, 13): the group a document's or a run's "Related" gains from the
 * organization's records, within the same bounds (50, nothing secret). */
export function knowledgeTitle(kind: "RUN" | "DOCUMENT"): string {
  return kind === "RUN" ? "Relations it proposed" : "The organization's relations resting on it";
}

/** A relation of the organization's records, as "Related" lists it: as it stands now. */
export function knowledgeLine(listing: KnowledgeRelatedListing, index: number): string {
  const relation = listing.relations[index];
  const now = relation.status === "CURRENT" ? tierWords(relation.tier) : relation.status.toLowerCase();
  return `${relationText(relation, listing.entities)} (${now})`;
}

/** M9 T9.12: the group a run's "Related" gains when its model said that a document states no
 * relation: that model's word, not Delego's record of the document. */
const NO_RELATIONS_TITLE = "Documents its model said state no relation";

/** Said under the heading. */
export const RELATED_NOTE = "As Delego's records state them: at most two steps away, never anything with secret data.";

/** A status in lower-case words, as in a sentence. */
function statusWords(status: string | undefined): string {
  return status ? ` (${status.toLowerCase().replace(/_/g, " ")})` : "";
}

/** An item in words. */
export function itemText(item: RelatedItemView): string {
  switch (item.kind) {
    case "RUN":
      return item.by_agent ? `A task of a plan an agent proposed${statusWords(item.status)}` : `Task "${item.name ?? item.id}"${statusWords(item.status)}`;
    case "ARTIFACT":
      return `Output ${item.name ?? item.id}${item.version ? `, version ${item.version}` : ""}`;
    case "DOCUMENT": {
      const inbox = item.from_inbox ? ", added through the inbox: content Delego cannot vouch for" : "";
      if (item.synced_from) {
        // M9 T9.9: its source, never the inbox.
        return `${versionText({ name: item.name ?? "A document", version: item.version ?? "?", synced_from: item.synced_from })}: content Delego cannot vouch for`;
      }
      // M10 T10.7: also one the person added, as such a file may hold text they never saw.
      const read = item.read_from && !item.from_inbox ? `, read from ${fileWords(item.read_from)}: content Delego cannot vouch for` : "";
      return `${item.name ?? "A document"}${item.version ? `, version ${item.version}` : ""}${inbox}${read}`;
    }
    case "SKILL":
      return item.name ? `Skill ${item.name}${item.version ? ` ${item.version}` : ""}` : `A skill not stored here (${item.id.slice(0, 12)}…)`;
    case "TOOL":
      return `Tool ${item.name ?? item.id}${item.version ? `, version ${item.version}` : ""}`;
    case "MODEL":
      return `Model ${item.name ?? "unknown"} of provider ${item.id}`;
    case "ROUTINE":
      return item.name ? `Routine "${item.name}"` : "A routine";
    case "PLAN_RUN":
      return item.by_agent
        ? `A run of a plan an agent proposed${statusWords(item.status)}`
        : `Plan run of "${item.name ?? item.id}"${statusWords(item.status)}`;
  }
}

/** A relation, said from the side of the item nearer the start: `nearIsFrom` when that item is
 * the relation's first end (the task that retrieved, the output that cites). */
export function relationLabel(relation: string, nearIsFrom: boolean): string {
  const labels: Record<string, [string, string]> = {
    USED_SKILL: ["Skill it followed", "Tasks that followed it"],
    CALLED_TOOL: ["Tools called", "Tasks that called it"],
    USED_MODEL: ["Model used", "Tasks that used it"],
    RETRIEVED: ["Documents it retrieved", "Tasks that retrieved it"],
    INCLUDED: ["Documents given to its model", "Tasks whose model was given it"],
    REFERS_TO: ["Documents it cites", "Outputs that cite it"],
    GENERATED_BY: ["Task that wrote it", "Outputs it wrote"],
    TRIGGERED: ["Tasks it started", "Routine that started it"],
    HAD_STEP: ["Its steps' tasks", "Plan run it is a step of"],
  };
  const pair = labels[relation];
  return pair ? pair[nearIsFrom ? 0 : 1] : relation;
}

/** One heading and its list: those one step away by relation, those two steps away by the item
 * they are reached through. `runs` holds, line by line, the task a line names, to open it. */
export type Group = { key: string; title: string; lines: string[]; runs: (string | null)[] };

/** The far end of `related` and whether the near one is its first end. */
function sides(related: RelatedView, near: RelatedItemView): { far: RelatedItemView; nearIsFrom: boolean } {
  const nearIsFrom = related.from.kind === near.kind && (related.step === 1 || related.from.id === near.id);
  return { far: nearIsFrom ? related.to : related.from, nearIsFrom };
}

function lineOf(related: RelatedView, far: RelatedItemView): string {
  const via = related.via ? `, through ${related.via}` : "";
  return `${itemText(far)}${via}`;
}

/** The listing as headings and lists, in the order Core gives: one step away first. */
export function groupsOf(listing: RelationsListing): Group[] {
  const groups: Group[] = [];
  const add = (key: string, title: string, line: string, run: string | null) => {
    let group = groups.find((each) => each.key === key);
    if (!group) {
      group = { key, title, lines: [], runs: [] };
      groups.push(group);
    }
    group.lines.push(line);
    group.runs.push(run);
  };
  for (const related of listing.related) {
    const near = related.step === 1 || !related.through ? listing.start : related.through;
    const { far, nearIsFrom } = sides(related, near);
    const run = far.kind === "RUN" ? far.id : null;
    if (related.step === 1 || !related.through) {
      add(`1|${related.relation}|${nearIsFrom}`, relationLabel(related.relation, nearIsFrom), lineOf(related, far), run);
    } else {
      const through = related.through;
      add(`2|${through.kind}|${through.id}`, `Through ${itemText(through)}`, `${relationLabel(related.relation, nearIsFrom)}: ${lineOf(related, far)}`, run);
    }
  }
  return groups;
}

export function RelatedCard({
  kind,
  id,
  onOpenRun,
}: {
  kind: "RUN" | "ARTIFACT" | "DOCUMENT";
  id: string;
  onOpenRun?: (runId: string) => void;
}) {
  const titleId = useId();
  const [listing, setListing] = useState<RelationsListing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // Core refuses what is never shown, such as a task with secret data: said, not an error.
  const [withheld, setWithheld] = useState<string | null>(null);
  const [knowledge, setKnowledge] = useState<KnowledgeRelatedListing | null>(null);
  const load = useCallback(() => {
    call<RelationsListing>("relations_get", { kind, id })
      .then((answer) => {
        setListing(answer.body);
        setProblem(null);
        setWithheld(null);
      })
      .catch((error: unknown) => {
        if (isRejection(error) && error.code === "refused") {
          setWithheld(error.message);
        } else {
          setProblem(describe(error));
        }
      });
    // M8 T8.7: the organization's relations resting on a document, or a run's proposals. Core
    // leaves out what this window may not see; a refusal shows nothing more.
    if (kind !== "ARTIFACT") {
      call<KnowledgeRelatedListing>("knowledge_related", kind === "RUN" ? { run_id: id } : { source_id: id })
        .then((answer) => setKnowledge(answer.body ?? null))
        .catch(() => setKnowledge(null));
    }
  }, [kind, id]);
  useEffect(load, [load]);
  const groups = listing ? groupsOf(listing) : [];
  return (
    <section className="block stack" aria-labelledby={titleId}>
      <h3 id={titleId} className="block-title">
        Related
      </h3>
      <p className="small muted">{RELATED_NOTE}</p>
      {withheld && <p className="muted">{`Not shown: ${withheld}.`}</p>}
      {problem && <p role="alert">{`Its relations could not be read: ${problem}`}</p>}
      {listing && listing.related.length === 0 && <p className="muted">Nothing is related to it yet.</p>}
      {groups.map((group) => (
        <section key={group.key} aria-labelledby={`${titleId}-${group.key}`}>
          <h4 id={`${titleId}-${group.key}`} className="small">
            {group.title}
          </h4>
          <ul className="rows" aria-label={group.title}>
            {group.lines.map((line, n) => {
              const run = group.runs[n];
              return (
                <li key={`${line}|${n}`} className="row-item">
                  <span className="grow">{line}</span>
                  {run && onOpenRun && (
                    <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(run)} aria-label={`Open ${line}`}>
                      Open
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      ))}
      {listing?.more && <p className="small">More are related than the 50 shown: those one step away come first.</p>}
      {kind !== "ARTIFACT" && knowledge && knowledge.relations.length > 0 && (
        <section aria-labelledby={`${titleId}-knowledge`}>
          <h4 id={`${titleId}-knowledge`} className="small">
            {knowledgeTitle(kind)}
          </h4>
          <ul className="rows" aria-label={knowledgeTitle(kind)}>
            {knowledge.relations.map((relation, n) => (
              <li key={relation.relation_version_id} className="row-item">
                {knowledgeLine(knowledge, n)}
              </li>
            ))}
          </ul>
          {knowledge.more && <p className="small">More than the 50 shown: see them in Library → Knowledge.</p>}
        </section>
      )}
      {(knowledge?.no_relations ?? []).length > 0 && (
        <section aria-labelledby={`${titleId}-none`}>
          <h4 id={`${titleId}-none`} className="small">
            {NO_RELATIONS_TITLE}
          </h4>
          <ul className="rows" aria-label={NO_RELATIONS_TITLE}>
            {(knowledge?.no_relations ?? []).map((said) => (
              <li key={said.source_id} className="row-item">
                {`${documentText(knowledge?.documents.find((each) => each.source_id === said.source_id))} (not verified)`}
              </li>
            ))}
          </ul>
          {knowledge?.no_relations_more && <p className="small">More than the 50 shown.</p>}
        </section>
      )}
      <div className="row">
        <button type="button" className="btn btn-quiet" onClick={load}>
          <Glyph icon={RefreshCw} size={14} />
          Read again
        </button>
      </div>
    </section>
  );
}
