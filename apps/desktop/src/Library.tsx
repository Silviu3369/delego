import { FileInput, FilePlus, FileText } from "lucide-react";
import { useState } from "react";
import { call, type ArtifactSummary, type DocumentView, type RunSummary } from "./core";
import { usePolled } from "./poll";
import { agentName, cap } from "./presets";
import { OutputView } from "./RunView";
import { Glyph, PageHead, Planned, Untrusted } from "./ui";
import { dataClassText, describe, localTime, sizeText } from "./words";

// M3 T3.7 (ux.md §4.7): the Library. Reports and, since M5 T5.6, tables, each with its version,
// the task that wrote it and its agent, opened in the reader with its citations (shown as text,
// never as HTML).
// Documents, each once at its latest version, by file name; adding one takes a file the person
// chooses in the shell's Windows dialog, with a class they choose. Memory arrives with M5.
// T3.9: a file for the inbox, chosen in the same kind of dialog; an agent reads it only when the
// task names it, and its text stays content Delego cannot vouch for.

type Tab = "reports" | "documents" | "memory";

function Reports({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
  const artifacts = usePolled<{ artifacts: ArtifactSummary[] }>("artifact_list");
  const runs = usePolled<{ runs: RunSummary[] }>("run_list");
  const [open, setOpen] = useState<string | null>(null);
  const runOf = (id: string | null) => (id ? (runs.value?.runs ?? []).find((run) => run.run_id === id) : undefined);
  const list = artifacts.value?.artifacts ?? [];
  return (
    <div className="stack">
      {artifacts.problem && <p role="alert">{`The outputs could not be read: ${artifacts.problem}`}</p>}
      {artifacts.value && list.length === 0 && <p className="muted">No report or table yet. An agent's task writes one.</p>}
      <ul className="rows">
        {list.map((artifact) => {
          const run = runOf(artifact.run_id);
          return (
            <li key={artifact.artifact_id} className="row-item report-row">
              <Glyph icon={FileText} />
              <span className="grow">
                {`${artifact.path}, version ${artifact.version}`}
                <span className="small muted block">
                  {`${localTime(artifact.created_at_ms)}${run ? ` · ${cap(agentName(run.skill_id))} · "${run.goal}"` : ""}`}
                </span>
              </span>
              <button type="button" className="btn btn-quiet" onClick={() => setOpen(open === artifact.artifact_id ? null : artifact.artifact_id)} aria-expanded={open === artifact.artifact_id}>
                {open === artifact.artifact_id ? "Close" : "Read"}
              </button>
              {artifact.run_id && (
                <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(artifact.run_id as string)}>
                  Open its task
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {open && (
        <section className="card" aria-label="Output">
          <OutputView artifactId={open} />
        </section>
      )}
    </div>
  );
}

const CLASSES = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];

type InboxAdded = { name: string; bytes: number; sha256: string; outcome: "ADDED" | "REPLACED" | "UNCHANGED" };

function inboxOutcomeText(added: InboxAdded): string {
  if (added.outcome === "UNCHANGED") {
    return `${added.name} is already in the inbox with the same content; nothing changed.`;
  }
  const verb = added.outcome === "REPLACED" ? "Replaced in the inbox" : "Added to the inbox";
  return `${verb}: ${added.name} (${sizeText(added.bytes)}).`;
}

/** Adding a file to the inbox (T3.9): the person chooses it in the shell's Windows dialog. */
export function useInboxAdd(onAdded?: () => void) {
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [name, setName] = useState<string | null>(null);
  const add = () => {
    setBusy(true);
    setOutcome(null);
    call<InboxAdded>("inbox_choose", {})
      .then((answer) => {
        setOutcome(inboxOutcomeText(answer.body));
        setName(answer.body.name);
        onAdded?.();
      })
      .catch((error: unknown) => setOutcome(`Not added: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return { add, busy, outcome, name };
}

export const INBOX_NOTE =
  "A file from outside, such as a note someone sent you: .md, .txt, .csv or .json, at most 1 MiB. An agent reads it only when the task's objective names it, and its text is marked as not verified.";

function InboxCard() {
  const inbox = useInboxAdd();
  return (
    <section className="card" aria-label="Add a file to the inbox">
      <div className="row">
        <button type="button" className="btn" onClick={inbox.add} disabled={inbox.busy}>
          <Glyph icon={FileInput} />
          Add to the inbox…
        </button>
      </div>
      <p className="small muted">{INBOX_NOTE}</p>
      {inbox.outcome && (
        <p className="small" role="status">
          {inbox.outcome}
        </p>
      )}
    </section>
  );
}

function Documents() {
  const listing = usePolled<{ documents: DocumentView[] }>("document_list");
  const [dataClass, setDataClass] = useState("INTERNAL");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const add = () => {
    setBusy(true);
    setOutcome(null);
    call<{ origin: string; version: number; passages: number; data_class: string }>("document_choose", { data_class: dataClass })
      .then((answer) =>
        setOutcome(
          `Added ${answer.body.origin.replace(/^file:/, "")} as ${dataClassText(answer.body.data_class).split(":")[0]}: version ${answer.body.version}, ${answer.body.passages} passages indexed.`,
        ),
      )
      .catch((error: unknown) => setOutcome(`Not added: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        listing.reload();
      });
  };
  const documents = listing.value?.documents ?? [];
  return (
    <div className="stack">
      <section className="card" aria-label="Add a document">
        <div className="row">
          <label className="field">
            <span>Its data class</span>
            <select value={dataClass} onChange={(e) => setDataClass(e.target.value)} aria-label="Data class of the new document">
              {CLASSES.map((cls) => (
                <option key={cls} value={cls}>{`${cls[0]}${cls.slice(1).toLowerCase()} (${cls})`}</option>
              ))}
            </select>
          </label>
          <button type="button" className="btn btn-primary" onClick={add} disabled={busy}>
            <Glyph icon={FilePlus} />
            Add a document…
          </button>
        </div>
        <p className="small muted">{`${dataClassText(dataClass)}. You choose the file in a Windows dialog: .md, .txt, .csv or .json. Adding it again after it changed makes a new version.`}</p>
        {outcome && (
          <p className="small" role="status">
            {outcome}
          </p>
        )}
      </section>
      <InboxCard />
      {listing.problem && <p role="alert">{`The documents could not be read: ${listing.problem}`}</p>}
      {listing.value && documents.length === 0 && <p className="muted">No document yet.</p>}
      {documents.length > 0 && (
        <table className="tbl">
          <thead>
            <tr>
              <th scope="col">Document</th>
              <th scope="col">Class</th>
              <th scope="col">Version</th>
              <th scope="col">Passages</th>
              <th scope="col">Added</th>
            </tr>
          </thead>
          <tbody>
            {documents.map((doc) => (
              <tr key={doc.source_id}>
                <td>
                  {doc.name}
                  <span className="small muted block">{sizeText(doc.bytes)}</span>
                  {doc.from_inbox && <Untrusted source="Added through the inbox">Its text is content Delego cannot vouch for.</Untrusted>}
                </td>
                <td>{dataClassText(doc.data_class).split(":")[0]}</td>
                <td>{doc.version}</td>
                <td>{doc.passages}</td>
                <td>{localTime(doc.added_at_ms)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

export function LibraryPlace({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
  const [tab, setTab] = useState<Tab>("reports");
  const tabs: [Tab, string][] = [
    ["reports", "Reports and tables"],
    ["documents", "Documents"],
    ["memory", "Memory"],
  ];
  return (
    <section className="page" aria-labelledby="library-title">
      <PageHead id="library-title" title="Library" lead="What agents may read, and what they gave back." />
      <div className="tabs" role="tablist" aria-label="Library">
        {tabs.map(([name, label]) => (
          <button key={name} type="button" role="tab" aria-selected={tab === name} className="tab" onClick={() => setTab(name)}>
            {label}
          </button>
        ))}
      </div>
      {tab === "reports" && <Reports onOpenRun={onOpenRun} />}
      {tab === "documents" && <Documents />}
      {tab === "memory" && (
        <div className="later-box">
          <p>
            Facts an agent proposes to remember, each with its passage, kept only when you say yes. <Planned when="M5" />
          </p>
        </div>
      )}
    </section>
  );
}
