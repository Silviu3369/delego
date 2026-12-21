import { Brain } from "lucide-react";
import { useState } from "react";
import { call, type MemoryItemView, type PassageText } from "./core";
import { usePolled } from "./poll";
import { Facts, Glyph, Pill, Untrusted, type Tone } from "./ui";
import { describe, localTime, removalWords } from "./words";

// M5 T5.8 (ux.md §4.7): Library → Memory. A model only proposes a fact, with the passages it
// rests on and the task that proposed it; the person keeps it (for no end, or for a while),
// corrects it (a new version, the old one kept in its history) or rejects it. Keeping and
// correcting reach every later task as the person's statement, so the shell completes them in
// the native confirmation, which shows the text from Core's record (Silviu, 21 Nov 2026).
// Rejecting needs none. Everything shown is Core's answer.

const DAY_MS = 86_400_000;

/** How long to keep a fact (Silviu, 21 Nov 2026): no end by default, or for a while. */
const KEEP_FOR: [string, number | null][] = [
  ["No end", null],
  ["30 days", 30],
  ["90 days", 90],
  ["1 year", 365],
];

/** A fact's status, in plain words. */
function statusWords(status: string): { words: string; tone: Tone } {
  switch (status) {
    case "PROPOSED":
      return { words: "Proposed: waiting for your yes", tone: "auth" };
    case "KEPT":
      return { words: "Kept", tone: "ok" };
    case "REVIEW":
      return { words: "A document it rests on changed: look again", tone: "auth" };
    case "EXPIRED":
      return { words: "Expired", tone: "plain" };
    case "REJECTED":
      return { words: "Rejected", tone: "plain" };
    default:
      return { words: "Replaced by a correction", tone: "plain" };
  }
}

/** The first words of a statement, to name its buttons. */
function short(statement: string): string {
  const flat = statement.replace(/\s+/g, " ").trim();
  return flat.length > 48 ? `${flat.slice(0, 48)}…` : flat;
}

function sourcesOf(item: MemoryItemView): { source_id: string; passage: number }[] {
  return Array.isArray(item.sources) ? (item.sources as { source_id: string; passage: number }[]) : [];
}

function FactCard({
  item,
  history,
  onChanged,
  onOpenRun,
}: {
  item: MemoryItemView;
  history: MemoryItemView[];
  onChanged: (outcome: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  const [days, setDays] = useState<number | null>(null);
  const [correcting, setCorrecting] = useState(false);
  const [statement, setStatement] = useState(item.statement);
  const [passage, setPassage] = useState<PassageText | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const status = statusWords(item.status);
  const open = ["PROPOSED", "KEPT", "REVIEW", "EXPIRED"].includes(item.status);
  const name = short(item.statement);
  const expiry = () => (days === null ? undefined : Date.now() + days * DAY_MS);
  // M9 T9.8: keeping or correcting names the newer versions and removals the window showed; Core
  // refuses it if they changed since.
  const newer = item.newer_versions ?? [];
  const removals = item.removals ?? [];
  const marks = {
    ...(newer.length > 0 ? { newer_versions: newer } : {}),
    ...(removals.length > 0 ? { removals: removals.map((removal) => removal.removal_id) } : {}),
  };
  const act = (command: "memory_keep" | "memory_correct" | "memory_reject", args: Record<string, unknown>, done: string) => {
    setBusy(true);
    setProblem(null);
    call(command, { memory_item_id: item.memory_item_id, ...args })
      .then(() => onChanged(done))
      .catch((error: unknown) => setProblem(`Not changed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const showPassage = (source: { source_id: string; passage: number }) => {
    setProblem(null);
    call<PassageText>("passage_get", source)
      .then((answer) => setPassage(answer.body))
      .catch((error: unknown) => setProblem(`The passage could not be read: ${describe(error)}`));
  };
  const until = item.expires_at_ms === null ? "no end" : `until ${localTime(item.expires_at_ms)}`;
  return (
    <section className="card" aria-label={`Fact ${name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={Brain} size={18} />
        </span>
        <h4 className="grow">{`Fact, version ${item.version}`}</h4>
        <Pill tone={status.tone}>{status.words}</Pill>
      </div>
      {item.status === "PROPOSED" ? (
        <Untrusted source={item.note ? `A note of step ${item.note.step}, written by its model` : "Proposed by a task's model"}>{item.statement}</Untrusted>
      ) : (
        <p className="memory-statement">{item.statement}</p>
      )}
      <Facts
        rows={[
          [
            "Where it comes from",
            memoryOriginWords(item),
          ],
          ["Data class", item.data_class],
          ...(item.decided_at_ms !== null && item.status !== "PROPOSED"
            ? ([item.status === "REJECTED" ? ["Rejected", localTime(item.decided_at_ms)] : ["Kept", `${localTime(item.decided_at_ms)}, ${until}`]] as [string, string][])
            : []),
        ]}
      />
      <div className="row">
        {item.proposed_by_run !== null && (
          <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(item.proposed_by_run as string)}>
            {item.note ? "Open the task that wrote it" : "Open the task that proposed it"}
          </button>
        )}
        {sourcesOf(item).map((source) => (
          <button key={`${source.source_id}-${source.passage}`} type="button" className="btn btn-quiet" onClick={() => showPassage(source)}>
            {`Show passage ${source.passage}`}
          </button>
        ))}
        {sourcesOf(item).length === 0 && <span className="small muted">It rests on no passage of your documents.</span>}
      </div>
      {newer.length > 0 && <p className="small">A document it rests on has a newer version: keeping it again says it still holds against it.</p>}
      {removals.map((removal) => (
        <p key={removal.removal_id} className="small">{`A document it rests on was removed from its source: ${removalWords(removal.reason)}.`}</p>
      ))}
      {passage && (
        <blockquote className="quote">
          <p className="small muted">{`From ${passage.name} (version ${passage.version}), passage ${passage.passage}:`}</p>
          <p>{passage.text}</p>
        </blockquote>
      )}
      {open && (
        <div className="stack review-form" role="group" aria-label={`Decide on the fact ${name}`}>
          <div className="small grant-pick" role="radiogroup" aria-label="How long to keep it">
            <span>Keep it for:</span>
            {KEEP_FOR.map(([label, value]) => (
              <label key={label}>
                <input type="radio" name={`keep-${item.memory_item_id}`} checked={days === value} disabled={busy} onChange={() => setDays(value)} /> {label}
              </label>
            ))}
          </div>
          <div className="row form-foot">
            <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => act("memory_reject", {}, `Rejected: later tasks are not told “${name}”.`)} aria-label={`Reject “${name}”`}>
              Reject
            </button>
            <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => setCorrecting((on) => !on)} aria-expanded={correcting} aria-label={`Correct “${name}”…`}>
              Correct…
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={busy}
              onClick={() => act("memory_keep", { expires_at_ms: expiry(), ...marks }, `Kept: later tasks are told “${name}” as your statement.`)}
              aria-label={`Keep “${name}”…`}
            >
              Keep…
            </button>
          </div>
          {correcting && (
            <div className="stack">
              <label className="field">
                <span>Your statement</span>
                <textarea value={statement} onChange={(event) => setStatement(event.target.value)} maxLength={1000} rows={3} disabled={busy} />
              </label>
              <div className="row form-foot">
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={busy || !statement.trim()}
                  onClick={() => act("memory_correct", { statement: statement.trim(), expires_at_ms: expiry(), ...marks }, `Corrected: later tasks are told “${short(statement)}” instead.`)}
                >
                  Keep the correction…
                </button>
              </div>
            </div>
          )}
          <p className="small muted">Keeping or correcting opens a Windows confirmation outside this window; only that confirmation keeps a fact. Later tasks are told it as your statement.</p>
        </div>
      )}
      {history.length > 0 && (
        <div className="stack">
          <p className="small muted">Earlier versions:</p>
          {history.map((old) => (
            <p key={old.memory_item_id} className="small">{`Version ${old.version}: ${old.statement}`}</p>
          ))}
        </div>
      )}
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

/** Library → Memory: the facts proposed and kept, each item at its latest version with its history. */
export function MemoryPlace({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
  const listing = usePolled<{ items: MemoryItemView[] }>("memory_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const changed = (text: string) => {
    setOutcome(text);
    listing.reload();
  };
  const byItem = new Map<string, MemoryItemView[]>();
  for (const item of listing.value?.items ?? []) {
    byItem.set(item.memory_id, [...(byItem.get(item.memory_id) ?? []), item]);
  }
  const facts = [...byItem.values()].map((versions) => {
    const sorted = [...versions].sort((a, b) => b.version - a.version);
    return { latest: sorted[0], history: sorted.slice(1) };
  });
  const group = (statuses: string[]) => facts.filter((fact) => statuses.includes(fact.latest.status));
  const sections: [string, string[]][] = [
    ["Proposed, waiting for your yes", ["PROPOSED"]],
    ["Needs a look", ["REVIEW", "EXPIRED"]],
    ["Kept", ["KEPT"]],
    ["Rejected", ["REJECTED"]],
  ];
  return (
    <div className="stack">
      <p className="muted">A task's model may propose a fact worth remembering, with the passages it rests on. Nothing is remembered until you keep it; then later tasks are told it as your statement, until you reject or correct it.</p>
      {listing.problem && <p role="alert">{`The memory could not be read: ${listing.problem}`}</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {listing.value && facts.length === 0 && <p className="muted">No fact proposed yet.</p>}
      {sections.map(([title, statuses]) => {
        const shown = group(statuses);
        return shown.length === 0 ? null : (
          <section key={title} className="block" aria-label={title}>
            <h3 className="block-title">{title}</h3>
            <div className="stack">
              {shown.map((fact) => (
                <FactCard key={fact.latest.memory_item_id} item={fact.latest} history={fact.history} onChanged={changed} onOpenRun={onOpenRun} />
              ))}
            </div>
          </section>
        );
      })}
    </div>
  );
}

/** Where a memory item comes from, in words (M5 T5.8; M6 T6.8: a plan step's note proposed as
 * memory, its words that step's model's until you correct it; who proposed it is not said, as
 * Core cannot know it). */
export function memoryOriginWords(item: Pick<MemoryItemView, "proposed_by_run" | "tainted" | "version" | "note">): string {
  const read = item.tainted ? ", after it read content Delego cannot vouch for" : "";
  if (item.note && item.proposed_by_run !== null) {
    // M7 T7.9: the fact's words are all that is left of a note deleted under retention.
    const deleted = item.note.source_deleted ? "; the note itself was deleted under retention" : "";
    return item.version > 1
      ? `your correction of note ${item.note.seq} of step ${item.note.step} in a plan run, which that step's model wrote${read}${deleted}`
      : `note ${item.note.seq} of step ${item.note.step} in a plan run; its words are that step's model's${read}${deleted}`;
  }
  return item.proposed_by_run === null ? "your own statement" : `proposed by a task's model${read}`;
}
