import { FolderSync, Plus, ShieldCheck } from "lucide-react";
import { useState, type FormEvent } from "react";
import { call, type AccountView, type SourceShown, type SourceView, type SyncChangeView, type SyncView } from "./core";
import { usePolled } from "./poll";
import { Facts, Glyph, Pill } from "./ui";
import { dataClassText, describe, localTime, pathText, plural, removalWords } from "./words";

// M9 T9.9 (ux.md §4.6; ADR-036): Connections → Sources. A source is one folder of an account's
// repository, or all of it, that Delego reads and keeps in step: on "Sync now", or by a routine.
// Adding one is completed in the shell's native confirmation, which names the account and the
// repository from Core's record; syncing again and removing widen nothing. What a sync changed
// is Core's answer; the names in it are the repository's, shown with what they hide.

const CLASSES = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];

/** What a sync changed, by Core's counts: "2 new, 1 changed, 4 removed". */
export function changesWords(changes: Record<string, number>): string {
  const words: [string, string][] = [
    ["NEW", "new"],
    ["VERSION", "changed"],
    ["BACK", "back"],
    ["REMOVED", "removed"],
  ];
  return words
    .filter(([change]) => (changes[change] ?? 0) > 0)
    .map(([change, word]) => `${changes[change]} ${word}`)
    .join(", ");
}

const BECAUSE: Record<string, string> = {
  INTERRUPTED: "Delego stopped while it ran",
  SOURCE_REMOVED: "the source was removed while it ran",
  RATE_LIMITED: "the service asked to wait",
  ACCOUNT: "the service refused its account",
  ACCOUNT_REMOVED: "its account was removed while it ran",
  ANOTHER_REPOSITORY: "another repository answers under its name now",
  OVERLAP: "its folder overlaps another source's",
  BRANCH_GONE: "its branch is no longer there",
  FOLDER_GONE: "its folder is not there",
  LISTING_NOT_WHOLE: "the service did not list the whole folder",
  ABOVE_THE_LIMITS: "its folder holds more than a source may",
  ANSWER_NOT_READ: "an answer of the service could not be read",
  NOT_WHAT_WAS_LISTED: "a file was not what the service listed",
  FAILED: "the service could not be read",
};

/** A sync in words: what it changed, or why it did not finish. */
export function syncWords(sync: SyncView): string {
  const name = `Sync ${sync.number}`;
  const changed = changesWords(sync.changes);
  if (sync.status === "RUNNING") {
    return `${name} is running`;
  }
  if (sync.status === "INCOMPLETE") {
    const because = sync.because ? (BECAUSE[sync.because] ?? sync.because) : "no reason recorded";
    return `${name} did not finish: ${because}${changed ? `. Before that: ${changed}` : ""}`;
  }
  if (changed) {
    return `${name}: ${changed}`;
  }
  return sync.found === "CHANGED" ? `${name}: no document changed` : `${name}: nothing changed`;
}

/** Why a source syncs nothing now, and what lets it sync again; null when it can. */
export function sourceWaits(source: SourceView, now: number = Date.now()): string | null {
  if (source.account_removed) {
    return "Its account was removed, so it no longer syncs. To sync this folder again, remove this source and add it with another account.";
  }
  if (source.waits_for_account) {
    return `The service refused its account, so nothing is sent. Enter a new token for ${source.account_name} in Accounts, then sync again.`;
  }
  if (source.not_before_ms !== undefined && source.not_before_ms > now) {
    return `The service asked to wait until ${localTime(source.not_before_ms)}; nothing is sent before.`;
  }
  return null;
}

/** Where a source reads: the repository, the branch and the folder, as Core records them. */
export function placeWords(source: SourceView): string {
  return `${source.repository}, branch ${source.branch}, ${source.folder ? `folder ${source.folder}` : "the whole repository"}`;
}

function changeWords(change: SyncChangeView): string {
  const path = pathText(change.path);
  switch (change.change) {
    case "NEW":
      return `${path}: new`;
    case "VERSION":
      return `${path}: changed, now version ${change.version}`;
    case "BACK":
      return `${path}: back in its source`;
    default:
      return `${path}: removed, ${removalWords(change.reason ?? "", change.refusal)}`;
  }
}

/** What a source's last sync changed, and what it left out and why. */
function LastSync({ sourceId }: { sourceId: string }) {
  const read = usePolled<SourceShown>("source_get", { sync_source_id: sourceId });
  const shown = read.value;
  if (read.problem) {
    return <p role="alert">{`Its last sync could not be read: ${read.problem}`}</p>;
  }
  if (!shown) {
    return <p className="muted">Reading its last sync…</p>;
  }
  const last = shown.syncs[0];
  const others = last?.skipped.OTHER_TYPE ?? 0;
  const left = Object.entries(last?.skipped ?? {}).filter(([reason]) => reason !== "OTHER_TYPE");
  const named = last?.skipped_files ?? [];
  const leftOut = left.reduce((total, [, count]) => total + count, 0);
  return (
    <div className="stack">
      <p className="small">{`${plural(shown.documents, "document", "documents")} now${shown.removed_documents > 0 ? `, and ${shown.removed_documents} removed` : ""}.`}</p>
      {shown.changes.length === 0 && <p className="small muted">Its last sync changed no document.</p>}
      {shown.changes.length > 0 && (
        <ul className="brief-list small" aria-label="Changed by its last sync">
          {shown.changes.map((change) => (
            <li key={`${change.path}-${change.change}`}>{changeWords(change)}</li>
          ))}
        </ul>
      )}
      {shown.same_content.map((pair) => (
        <p key={`${pair.removed}-${pair.new}`} className="small">{`${pathText(pair.removed)} was removed and ${pathText(pair.new)} is new, with the same content: probably one file, renamed.`}</p>
      ))}
      {(leftOut > 0 || others > 0) && (
        <div className="small">
          <p>Left out:</p>
          <ul className="brief-list" aria-label="Left out by its last sync">
            {named.map((file) => (
              <li key={`${file.path}-${file.reason}`}>{`${pathText(file.path)}: ${removalWords(file.reason, file.refusal)}`}</li>
            ))}
            {leftOut > named.length && <li>{`and ${leftOut - named.length} more`}</li>}
            {others > 0 && <li>{`${plural(others, "file", "files")} of another type`}</li>}
          </ul>
        </div>
      )}
      <p className="small muted">What rests on a changed or removed document waits for you in Library: relations and tables in Knowledge, facts in Memory.</p>
    </div>
  );
}

function SourceCard({ source, onChanged, onRemoved }: { source: SourceView; onChanged: () => void; onRemoved: (outcome: string) => void }) {
  const [open, setOpen] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const last = source.last_sync;
  const running = last?.status === "RUNNING";
  const waits = sourceWaits(source);
  const syncNow = () => {
    setBusy(true);
    setOutcome(null);
    call<{ sync: SyncView }>("source_sync", { sync_source_id: source.sync_source_id })
      .then((answer) => {
        setOutcome(`Sync ${answer.body.sync.number} started.`);
        onChanged();
      })
      .catch((error: unknown) => setOutcome(`Not synced: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const remove = () => {
    setBusy(true);
    setOutcome(null);
    call<{ documents: number }>("source_remove", { sync_source_id: source.sync_source_id })
      .then((answer) => {
        const { documents } = answer.body;
        const marked = documents === 1 ? "its 1 document is marked as removed" : `its ${documents} documents are marked as removed`;
        onRemoved(`Removed ${source.name}: ${marked}, and Delego reads the repository for it no more.`);
      })
      .catch((error: unknown) => setOutcome(`Not removed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card" aria-label={`Source ${source.name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={FolderSync} size={18} />
        </span>
        <h3 className="grow provider-name">{source.name}</h3>
        {running && <Pill tone="live">Syncing</Pill>}
        {!running && waits && <Pill tone="warn">Waiting</Pill>}
        {!running && !waits && last?.status === "INCOMPLETE" && <Pill tone="warn">Not complete</Pill>}
        <button type="button" className="btn btn-quiet" onClick={() => setRemoving(true)} aria-expanded={removing} aria-label={`Remove ${source.name}…`}>
          Remove…
        </button>
      </div>
      <Facts
        rows={[
          ["Reads", placeWords(source)],
          ["Account", source.account_name],
          ["Data", dataClassText(source.data_class)],
          ["Last sync", last ? `${syncWords(last)} (${localTime(last.ended_at_ms ?? last.started_at_ms)})` : "none yet"],
          ...(last?.status === "INCOMPLETE" && last.detail ? ([["In detail", pathText(last.detail)]] as [string, string][]) : []),
          ...(waits ? ([["Waits", waits]] as [string, string][]) : []),
        ]}
      />
      {last?.status === "INCOMPLETE" && <p className="small">Until a sync finishes, some of its documents may be as they were before.</p>}
      <div className="row">
        <button type="button" className="btn" onClick={syncNow} disabled={busy || running || source.account_removed} aria-label={`Sync ${source.name} now`}>
          Sync now
        </button>
        <button type="button" className="btn btn-quiet" onClick={() => setOpen((on) => !on)} aria-expanded={open} aria-label={`What the last sync of ${source.name} changed`}>
          What it changed
        </button>
      </div>
      {open && <LastSync key={`${last?.sync_id}-${last?.status}`} sourceId={source.sync_source_id} />}
      {removing && (
        <div className="stack" role="group" aria-label={`Remove the source ${source.name}`}>
          <p className="small">Delego stops syncing it and marks its documents as removed: no task reads them any more, and what rests on them needs a look. Their versions stay, so you can still open them. Nothing is deleted, here or in the repository.</p>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => setRemoving(false)}>
              Keep it
            </button>
            <button type="button" className="btn" onClick={remove} disabled={busy}>
              Remove the source
            </button>
          </div>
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

const NEW_SOURCE = { name: "", accountId: "", branch: "main", folder: "", dataClass: "" };

function AddSource({ accounts, onAdded }: { accounts: AccountView[]; onAdded: (outcome: string) => void }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [form, setForm] = useState(NEW_SOURCE);
  // The whole repository is said as such, never by an empty folder: Q8, and the native
  // confirmation says it in words too.
  const [whole, setWhole] = useState(false);
  const set = (name: keyof typeof form) => (event: { target: { value: string } }) => setForm((f) => ({ ...f, [name]: event.target.value }));
  const account = accounts.find((each) => each.account_id === form.accountId) ?? accounts[0];
  const complete = form.name.trim() !== "" && form.branch.trim() !== "" && form.dataClass !== "" && (whole || form.folder.trim() !== "");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!complete || busy) {
      return;
    }
    setBusy(true);
    setProblem(null);
    call<{ source: SourceView; sync?: SyncView; not_started?: string }>("source_add", {
      name: form.name.trim(),
      account_id: account.account_id,
      branch: form.branch.trim(),
      ...(whole ? { whole_repository: true } : { folder: form.folder.trim() }),
      data_class: form.dataClass,
    })
      .then((answer) => {
        const { source, sync, not_started } = answer.body;
        setOpen(false);
        setForm(NEW_SOURCE);
        setWhole(false);
        onAdded(`Added ${source.name}. ${sync ? "Its first sync started." : `Its first sync did not start: ${not_started ?? "no reason given"}`}`);
      })
      .catch((error: unknown) => setProblem(`Not added: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  if (!open) {
    return (
      <button type="button" className="btn" onClick={() => setOpen(true)}>
        <Glyph icon={Plus} />
        Add a source…
      </button>
    );
  }
  return (
    <form className="card" onSubmit={submit} aria-label="Add a source">
      <h3 className="block-title">Add a source</h3>
      <div className="assign-cols">
        <label className="field">
          <span>Source name</span>
          <input value={form.name} onChange={set("name")} required maxLength={80} disabled={busy} />
        </label>
        <label className="field">
          <span>Read with the account</span>
          <select value={account.account_id} onChange={set("accountId")} disabled={busy}>
            {accounts.map((each) => (
              <option key={each.account_id} value={each.account_id}>
                {`${each.name}: ${each.destination}`}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Branch</span>
          <input value={form.branch} onChange={set("branch")} required maxLength={250} disabled={busy} />
        </label>
      </div>
      <div className="row" role="radiogroup" aria-label="What Delego reads">
        <label className="small">
          <input type="radio" name="source-reads" checked={!whole} onChange={() => setWhole(false)} disabled={busy} /> One folder
        </label>
        <label className="small">
          <input type="radio" name="source-reads" checked={whole} onChange={() => setWhole(true)} disabled={busy} /> The whole repository
        </label>
      </div>
      <div className="assign-cols">
        {!whole && (
          <label className="field">
            <span>Folder</span>
            <input value={form.folder} onChange={set("folder")} required maxLength={1024} placeholder="docs/policies" disabled={busy} />
          </label>
        )}
        <label className="field">
          <span>Data class of its documents</span>
          <select value={form.dataClass} onChange={set("dataClass")} required disabled={busy}>
            <option value="">Choose a class</option>
            {CLASSES.map((cls) => (
              <option key={cls} value={cls}>
                {dataClassText(cls)}
              </option>
            ))}
          </select>
        </label>
      </div>
      <p className="small muted">Every text file in it (.md, .txt, .csv, .json) and every PDF, Word and Excel file (.pdf, .docx, .xlsx) becomes a document of this class, as content Delego cannot vouch for. The folder, the branch, the account and the class cannot be changed later: remove the source and add another.</p>
      <p className="small muted">Delego only reads from it. For a repository Delego only reads, give the account a token that may only read (“Contents: read”).</p>
      <div className="row form-foot">
        <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary" disabled={!complete || busy}>
          Add the source…
        </button>
      </div>
      <p className="small muted">Adding opens a Windows confirmation outside this window; only that confirmation adds it, and its first sync follows.</p>
      {problem && <p role="alert">{problem}</p>}
    </form>
  );
}

/** Connections → Sources: each source, its last sync, "Sync now" and "Remove…", and a new one. */
export function Sources() {
  const listing = usePolled<{ sources: SourceView[] }>("source_list");
  const accountList = usePolled<{ accounts: AccountView[] }>("account_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const changed = (text: string) => {
    setOutcome(text);
    listing.reload();
  };
  const sources = listing.value?.sources ?? [];
  const accounts = accountList.value?.accounts ?? [];
  return (
    <div className="stack">
      <p className="muted">
        <Glyph icon={ShieldCheck} size={14} /> A source is a folder of an account's repository that Delego reads and keeps as documents. It syncs when you ask, or when a routine you enable says so. It only reads: nothing is written there.
      </p>
      {listing.problem && <p role="alert">{`The sources could not be read: ${listing.problem}`}</p>}
      {sources.map((source) => (
        <SourceCard key={source.sync_source_id} source={source} onChanged={listing.reload} onRemoved={changed} />
      ))}
      {listing.value && sources.length === 0 && <p className="muted">No source yet.</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {accountList.problem && <p role="alert">{`The accounts could not be read: ${accountList.problem}`}</p>}
      {accountList.value && accounts.length === 0 && <p className="muted">A source is read with an account: add one in Accounts first, and enter its token there.</p>}
      {accounts.length > 0 && <AddSource accounts={accounts} onAdded={changed} />}
    </div>
  );
}
