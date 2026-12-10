import { Activity, ArrowLeft, KeyRound, ListChecks, PackageCheck, Pin } from "lucide-react";
import { useEffect, useState } from "react";
import { agentById, agentName } from "./presets";
import { call, type AccountView, type ArtifactContent, type DocumentView, type EventView, type PassageText, type Pinned, type PlanView } from "./core";
import { proposalSavedWords } from "./Plans";
import { ApprovalRow } from "./Approvals";
import { useBriefFlow, useModels } from "./Assign";
import { BriefCard } from "./Brief";
import { Conversation } from "./Conversation";
import { ProofCard } from "./Proof";
import { DelegoCard, Facts, Glyph, Meter, ModelText, Pill, Untrusted } from "./ui";
import { RelatedCard } from "./Related";
import { connectionText, reportOf, stepsOf, usageOf, useRun, type Step } from "./useRun";
import { useWatchlist } from "./Watchlist";
import { EFFECT, TERMINAL, dataClassText, describe, eventWithKind, stateWords, statusText, stepName, stepStatusText, waitingText } from "./words";

// M3 T3.6, T3.6a: a run, on the task page of ux.md §4.3: goal, state, what it was given, the
// limits used, live steps, approvals, the report with clickable citations, the code check,
// cancel, the timeline. All text is shown as text (React escapes it): no HTML from a run is
// ever rendered. T3.6b: the conversation with the agent beside the work (its words, its
// questions and your answers, follow-ups), the agent's name and pinning to the watchlist.
// M4 T4.6: a report's "Publish this version…" hands that exact version over to Courier (W2)
// through the brief; a publication's receipt; what a run was handed and on which account.

// M5 T5.12: a citation is a passage of a document, or the address of a page a tool returned
// (checked by code against the run's tool answers). An address is shown as text, never opened:
// the window has no way to open anything outside it.
type Passage = { source_id: string; passage: number };
type Citation = Passage | { url: string };
type Finding = { claim: string; citations: Citation[] };
type Report = { title?: string; question?: string; summary?: string; findings?: Finding[]; gaps?: string[] };
// M5 T5.6, W3: a table whose every cell cites its passage.
type Column = { name: string; type?: string; description?: string };
type Cell = { column: string; value: unknown; source_id: string; passage: number };
type Table = { title?: string; question?: string; columns: Column[]; rows: Cell[][]; gaps?: string[] };

function parseJson(text: string | null): unknown {
  if (text === null) {
    return null;
  }
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return null;
  }
}

function parseReport(value: unknown): Report | null {
  return typeof value === "object" && value !== null ? (value as Report) : null;
}

/** A table, when the output has columns and rows (W3); anything else is shown as a report. */
function parseTable(value: unknown): Table | null {
  if (typeof value !== "object" || value === null) {
    return null;
  }
  const table = value as Partial<Table>;
  return Array.isArray(table.columns) && Array.isArray(table.rows) ? (table as Table) : null;
}

function GapsList({ gaps }: { gaps: string[] | undefined }) {
  if (!gaps || gaps.length === 0) {
    return null;
  }
  return (
    <>
      <h5>Gaps</h5>
      <ul>
        {gaps.map((gap, index) => (
          <li key={index}>{gap}</li>
        ))}
      </ul>
    </>
  );
}

/** A table's cells with their citations (M5 T5.6); a cell the documents do not give shows a dash. */
function TableView({ table, names, open }: { table: Table; names: Record<string, string>; open: (citation: Passage) => void }) {
  return (
    <>
      <h4 className="report-title">{table.title ?? "Table"}</h4>
      {table.question && <p>{`Question: ${table.question}`}</p>}
      <div className="table-scroll">
        <table className="tbl output-table">
          <thead>
            <tr>
              {table.columns.map((column) => (
                <th key={column.name} scope="col" title={column.description}>
                  {column.name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {table.rows.map((row, index) => (
              <tr key={index}>
                {table.columns.map((column) => {
                  const cell = Array.isArray(row) ? row.find((item) => item.column === column.name) : undefined;
                  if (!cell) {
                    return (
                      <td key={column.name} className="muted" aria-label={`${column.name} in row ${index + 1}: not given`}>
                        —
                      </td>
                    );
                  }
                  return (
                    <td key={column.name}>
                      <span>{String(cell.value)}</span>{" "}
                      <button
                        type="button"
                        className="citation"
                        onClick={() => open({ source_id: cell.source_id, passage: cell.passage })}
                        aria-label={`Open the passage of ${column.name} in row ${index + 1}`}
                      >
                        {`[${names[cell.source_id] ?? "a document"}, passage ${cell.passage}]`}
                      </button>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <GapsList gaps={table.gaps} />
    </>
  );
}

/** "Save a CSV copy…" (M5 T5.6): the shell reads the table from Core, asks where in the Windows
 * save dialog and writes the file; this page never writes one and learns only its name. */
function SaveCsv({ artifactId }: { artifactId: string }) {
  const [outcome, setOutcome] = useState<string | null>(null);
  const save = () => {
    setOutcome(null);
    call<{ name: string; rows: number }>("table_save_csv", { artifact_id: artifactId })
      .then((answer) => setOutcome(`Saved ${answer.body.name}: ${answer.body.rows === 1 ? "1 row" : `${answer.body.rows} rows`} as CSV. The table in Delego stays the source; the copy is not kept in step.`))
      .catch((error: unknown) => setOutcome(`Not saved: ${describe(error)}`));
  };
  return (
    <div className="row">
      <button type="button" className="btn" onClick={save}>
        Save a CSV copy…
      </button>
      {outcome && (
        <span className="small" role="status">
          {outcome}
        </span>
      )}
    </div>
  );
}

/** An output of a run: a table (W3) or a report (W1), read back from Core with its citations. */
export function OutputView({ artifactId }: { artifactId: string }) {
  const [content, setContent] = useState<ArtifactContent | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [passage, setPassage] = useState<PassageText | null>(null);
  const [passageProblem, setPassageProblem] = useState<string | null>(null);
  // T3.9: each citation names its document, so citations of different documents are told apart.
  const [names, setNames] = useState<Record<string, string>>({});

  useEffect(() => {
    let active = true;
    call<ArtifactContent>("artifact_get", { artifact_id: artifactId })
      .then((answer) => active && setContent(answer.body))
      .catch((error: unknown) => active && setProblem(describe(error)));
    call<{ documents: DocumentView[] }>("document_list")
      .then((answer) => active && setNames(Object.fromEntries(answer.body.documents.map((doc) => [doc.source_id, doc.name]))))
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [artifactId]);

  const open = (citation: Passage) => {
    setPassageProblem(null);
    call<PassageText>("passage_get", citation)
      .then((answer) => setPassage(answer.body))
      .catch((error: unknown) => setPassageProblem(describe(error)));
  };

  if (problem) {
    return <p role="alert">{`The output could not be read: ${problem}`}</p>;
  }
  if (!content) {
    return <p className="muted">Reading the output…</p>;
  }
  const parsed = parseJson(content.text);
  const table = parseTable(parsed);
  const report = table ? null : parseReport(parsed);
  return (
    <div className="report">
      <p className="small muted">{`${content.path}, version ${content.version}, ${content.bytes} bytes, sha256 ${content.sha256.slice(0, 16)}…`}</p>
      {table === null && report === null && <pre className="plain">{content.text ?? "(not text)"}</pre>}
      {table && (
        <ModelText>
          <TableView table={table} names={names} open={open} />
        </ModelText>
      )}
      {table && <SaveCsv artifactId={artifactId} />}
      {report && (
        <ModelText>
          <h4 className="report-title">{report.title ?? "Report"}</h4>
          {report.question && <p>{`Question: ${report.question}`}</p>}
          {report.summary && <p className="report-summary">{report.summary}</p>}
          <ol className="findings">
            {(report.findings ?? []).map((finding, index) => (
              <li key={index}>
                <p>{finding.claim}</p>
                {(finding.citations ?? []).map((citation, n) =>
                  "url" in citation ? (
                    <p key={n} className="small code">{`[page: ${citation.url}]`}</p>
                  ) : (
                    <button
                      key={n}
                      type="button"
                      className="citation"
                      onClick={() => open(citation)}
                      aria-label={`Open the cited passage ${citation.passage} of finding ${index + 1}`}
                    >
                      {`[${names[citation.source_id] ?? "a document"}, passage ${citation.passage}]`}
                    </button>
                  ),
                )}
              </li>
            ))}
          </ol>
          <GapsList gaps={report.gaps} />
        </ModelText>
      )}
      <div role="region" aria-live="polite" aria-label="Cited passage">
        {passageProblem && <p role="alert">{`The passage could not be read: ${passageProblem}`}</p>}
        {passage && (
          <blockquote className="quote">
            <p className="small muted">{`From ${passage.name} (version ${passage.version}), passage ${passage.passage}:`}</p>
            <p className="plain">{passage.text}</p>
          </blockquote>
        )}
      </div>
    </div>
  );
}

/** What the check by code proves, and what it says when it passes, for the run's skill. */
function checkWords(skill: string | null | undefined): { proves: string; passed: string } {
  if (skill === "delego/publish-report") {
    return {
      proves: "The check proves exactly the handed-over version was published, once, at a path Delego chose, and that nothing else left Delego.",
      passed: "Check passed: exactly the handed-over version was published, once.",
    };
  }
  // M6 T6.7: a plan proposed from the person's goal.
  if (skill === PLANNING_SKILL) {
    return {
      proves: "The check proves the proposal has a plan's shape and names no tool, memory, account or hand-over in its steps; Delego checks its agents and its steps when you save it.",
      passed: "Check passed: the proposal has a plan's shape.",
    };
  }
  // M5 T5.6, W3.
  if (skill === "delego/extract-table") {
    return {
      proves: "The check proves every cell names a column the table declares, is written as that column's type says and cites a passage the run read; it does not prove the values are right.",
      passed: "Check passed: the table and its citations hold.",
    };
  }
  return {
    proves: "The check proves every citation names a passage the run read; it does not prove the conclusions.",
    passed: "Check passed: the report and its citations hold.",
  };
}

/** What a run's output is called on its page, from its skill. */
function outputName(skill: string | null | undefined): string {
  if (skill === PLANNING_SKILL) {
    return "Plan proposal";
  }
  return skill === "delego/extract-table" ? "Table" : "Report";
}

/** The first-party planning skill (M6 T6.7): its run reads nothing and proposes a plan. */
const PLANNING_SKILL = "delego/plan-proposal";

/** M6 T6.7 (Silviu, 5 Dec 2026): the person saves a planning run's proposal as a plan draft.
 * Core checks it as any plan they write; nothing runs until they approve a run of it in
 * Workflows, in the native confirmation. */
function SaveProposal({ runId }: { runId: string }) {
  const { models } = useModels();
  const [modelKey, setModelKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const model = models.find((m) => `${m.provider}/${m.model}` === modelKey) ?? models[0];
  const save = () => {
    setBusy(true);
    setProblem(null);
    const config = model ? { model: { provider: model.provider, model: model.model } } : {};
    call<{ plan: PlanView }>("plan_propose", { run_id: runId, config })
      .then((answer) => setOutcome(proposalSavedWords(answer.body.plan)))
      .catch((error: unknown) => setProblem(`Not saved: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card" aria-label="Save as a plan draft">
      <h4 className="block-title">Save as a plan draft</h4>
      <p className="small muted">Delego checks the proposal as any plan you write: its agents, what each step may do, its data and its limits. Nothing runs until you approve a run of it in Workflows.</p>
      <label className="field">
        <span>Model for its steps that name none</span>
        <select value={model ? `${model.provider}/${model.model}` : ""} onChange={(event) => setModelKey(event.target.value)} disabled={busy}>
          {models.length === 0 && <option value="">No model enabled: add one in Connections</option>}
          {models.map((m) => (
            <option key={`${m.provider}/${m.model}`} value={`${m.provider}/${m.model}`}>
              {`${m.model} of ${m.provider}`}
            </option>
          ))}
        </select>
      </label>
      <div className="row form-foot">
        <button type="button" className="btn btn-primary" disabled={busy || outcome !== null} onClick={save}>
          Save as a plan draft
        </button>
      </div>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

function CheckView({ runId, skill }: { runId: string; skill?: string | null }) {
  const words = checkWords(skill);
  const [result, setResult] = useState<{ passed: boolean; problems: string[] } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const check = () => {
    setProblem(null);
    call<{ passed: boolean; problems: string[] }>("run_check", { run_id: runId })
      .then((answer) => setResult(answer.body))
      .catch((error: unknown) => setProblem(describe(error)));
  };
  return (
    <DelegoCard
      label="Check by code"
      icon={ListChecks}
      tone={result ? (result.passed ? "ok" : "bad") : "plain"}
      actions={
        <button type="button" className="btn" onClick={check}>
          Check the run by code
        </button>
      }
    >
      <p className="small muted">{words.proves}</p>
      {problem && <p role="alert">{`The check could not run: ${problem}`}</p>}
      {result && result.passed && <p role="status">{words.passed}</p>}
      {result && !result.passed && (
        <div role="status">
          <p>Check failed:</p>
          <ul>
            {result.problems.map((p, i) => (
              <li key={i}>{p}</li>
            ))}
          </ul>
        </div>
      )}
    </DelegoCard>
  );
}

/** The receipt of a publication (M4 T4.4), as its step recorded it. */
type Publication = {
  repository?: string;
  path?: string;
  commit?: string | null;
  size?: number | null;
  address?: string | null;
  artifact_id?: string;
  artifact_version?: number;
  artifact_sha256?: string;
  found_by?: string;
};

/** A publication's receipt: where, which commit, which bytes. The address is text, never a
 * link: nothing opens from this window (ux.md, M3). */
function PublicationView({ step }: { step: Step }) {
  const receipt = (step.receipt ?? {}) as Publication;
  return (
    <DelegoCard label="Published" icon={PackageCheck} tone="ok">
      <p className="ask-q">{`Published to ${receipt.repository ?? "the account's repository"}`}</p>
      <Facts
        rows={[
          ["File", <span className="code">{receipt.path ?? "unknown"}</span>],
          ["Commit", receipt.commit ? <span className="code">{receipt.commit.slice(0, 12)}</span> : "not reported (found by reading the file back)"],
          ["Version", receipt.artifact_version ? `version ${receipt.artifact_version} of artifact ${receipt.artifact_id ?? ""}` : "unknown"],
          ["Published bytes", receipt.artifact_sha256 ? <span className="code">{`sha256 ${receipt.artifact_sha256.slice(0, 16)}…, ${receipt.size ?? "?"} bytes`}</span> : "unknown"],
          ["Address", <span className="code">{receipt.address ?? "unknown"}</span>],
        ]}
      />
      <p className="small muted">The address is shown as text; copy it into your browser to look at the file. Delego opens nothing from this window.</p>
    </DelegoCard>
  );
}

/** A publication that failed: why, and what the person can do (a refused token: enter a new
 * one, then hand the version over again; a run waiting for its account comes later, ideas.md
 * I-10). */
function NotPublishedView({ step }: { step: Step }) {
  const reason = step.reason ?? "no reason recorded";
  const account = /token|account/i.test(reason);
  return (
    <DelegoCard label="Not published" icon={PackageCheck} tone="bad">
      <p>{`The publication failed: ${reason}`}</p>
      {account && (
        <p className="small">Enter a new token for the account in Connections, Accounts; then use "Publish this version…" again on the report's task page. A new publication asks for your approval again.</p>
      )}
    </DelegoCard>
  );
}

/** A run waiting for its account (ADR-033, M5 T5.1): which account, why, and what to do. The
 * account's name comes from the token the run pinned (`delego/account/<name>`), the reason from
 * the connector's words that Core recorded. */
/** M7 T7.4: the model call where a run went on in a new segment after a restore, and why, from
 * its `model.segment_started` event; null when it never did. */
export function newSegmentOf(events: EventView[]): { fromModelStep: number; error: string | null } | null {
  const found = [...events].reverse().find((event) => event.kind === "model.segment_started");
  if (!found) {
    return null;
  }
  const body = (typeof found.payload === "object" && found.payload !== null ? found.payload : {}) as { from_model_step?: number; error?: string };
  return { fromModelStep: body.from_model_step ?? 1, error: body.error ?? null };
}

/** What the run's page says about a new segment (M7 T7.4). */
export function newSegmentWords(segment: { fromModelStep: number; error: string | null }): string {
  return `This run was restored from a backup made on another computer. The model provider's own state of its model calls before call ${segment.fromModelStep} (hidden reasoning a provider asks to get back) cannot be opened on this computer, so the run went on from there with what any model can read: the conversation, the tool results and their sources. Nothing failed.`;
}

/** A run that waits for its model provider's key (M7 T7.4): entering it lets the run go on. */
function ProviderKeyWaitView({ detail, onEntered }: { detail: unknown; onEntered: () => void }) {
  const wait = (detail ?? {}) as { detail?: { provider?: string | null; error_class?: string | null; reason?: string | null } };
  const provider = wait.detail?.provider ?? null;
  const [outcome, setOutcome] = useState<string | null>(null);
  if (wait.detail?.error_class !== "auth" || !provider) {
    return null;
  }
  const enter = () => {
    setOutcome(null);
    call<{ credential_ref: string; resumed_runs?: number }>("key_enter", { provider_id: provider })
      .then((answer) => setOutcome(`Key stored in Windows Credential Manager as ${answer.body.credential_ref}. Delego never shows it. The run goes on.`))
      .catch((error: unknown) => setOutcome(`Not stored: ${describe(error)}`))
      .finally(onEntered);
  };
  return (
    <DelegoCard label="Waiting for a key" icon={KeyRound} tone="auth"
      actions={
        <button type="button" className="btn" onClick={enter}>
          Enter the key…
        </button>
      }
    >
      <p>{`It waits for the key of the model provider ${provider}: it is not stored on this computer, or the provider refused it.`}</p>
      <p className="small">Once you enter it in the Windows prompt, the run makes its model call again. Nothing else was sent.</p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </DelegoCard>
  );
}

function AccountWaitView({ detail, pinned }: { detail: unknown; pinned: Pinned | null | undefined }) {
  const wait = (detail ?? {}) as { detail?: { account?: string | null; reason?: string | null } };
  const accountId = wait.detail?.account ?? null;
  const binding = Object.values(pinned?.connections ?? {}).find((connection) => connection.account === accountId);
  const name = binding?.credential.startsWith("delego/account/") ? binding.credential.slice("delego/account/".length) : accountId ?? "its account";
  return (
    <DelegoCard label="Waiting for an account" icon={KeyRound} tone="auth">
      <p>{`It waits for the account ${name}${binding?.destination ? ` (${binding.destination})` : ""}.`}</p>
      {wait.detail?.reason && <p className="small">{`Why: ${wait.detail.reason}`}</p>}
      <p className="small">Enter a new token for it in Connections, Accounts. Nothing was sent; once the token is stored, Delego asks you again to approve before it acts.</p>
    </DelegoCard>
  );
}

/** "Publish this version…" (M4 T4.6): a task for Courier with exactly this report version,
 * through the brief. The version, the account and the model are chosen here; Core checks the
 * artifact and the account, and pins both, when it reads the task. */
function HandOver({ runId, artifactId, pinned, onOpenRun }: { runId: string; artifactId: string; pinned: Pinned | null | undefined; onOpenRun: (runId: string) => void }) {
  const [open, setOpen] = useState(false);
  const [content, setContent] = useState<ArtifactContent | null>(null);
  const [accounts, setAccounts] = useState<AccountView[] | null>(null);
  const [account, setAccount] = useState("");
  const [modelKey, setModelKey] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const { models } = useModels();
  const flow = useBriefFlow(onOpenRun);
  const courier = agentById("courier");

  useEffect(() => {
    if (!open) {
      return;
    }
    let active = true;
    call<ArtifactContent>("artifact_get", { artifact_id: artifactId })
      .then((answer) => active && setContent(answer.body))
      .catch((error: unknown) => active && setProblem(describe(error)));
    call<{ accounts: AccountView[] }>("account_list")
      .then((answer) => {
        if (active) {
          setAccounts(answer.body.accounts);
          setAccount((current) => current || (answer.body.accounts[0]?.account_id ?? ""));
        }
      })
      .catch((error: unknown) => active && setProblem(describe(error)));
    return () => {
      active = false;
    };
  }, [open, artifactId]);

  useEffect(() => {
    if (!modelKey && models.length > 0) {
      setModelKey(`${models[0].provider}/${models[0].model}`);
    }
  }, [models, modelKey]);

  if (!open) {
    return (
      <button type="button" className="btn" onClick={() => setOpen(true)}>
        <Glyph icon={PackageCheck} size={14} />
        Publish this version…
      </button>
    );
  }
  const chosen = accounts?.find((a) => a.account_id === account) ?? null;
  const model = models.find((m) => `${m.provider}/${m.model}` === modelKey) ?? null;
  const prepare = () => {
    if (!chosen || !content || !courier) {
      return;
    }
    flow.prepare({
      goal: `Publish ${content.path} (version ${content.version}) to ${chosen.destination}.`,
      acceptance: {},
      follows: runId,
      config: {
        data_class: pinned?.data_class ?? "INTERNAL",
        budgets: courier.budgets,
        ask_user: false,
        agent: { id: courier.coreId },
        ...(model ? { model: { provider: model.provider, model: model.model } } : {}),
        connections: { "repository.publish": { connection_id: chosen.account_id } },
        handover: { artifact_id: artifactId },
      },
    });
  };
  if (flow.brief) {
    return (
      <>
        <BriefCard
          brief={flow.brief.briefed}
          follows={runId}
          actions={
            <>
              <button type="button" className="btn btn-quiet" onClick={flow.change} disabled={flow.busy}>
                Change
              </button>
              <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)} disabled={flow.busy}>
                Discard
              </button>
              <button type="button" className="btn btn-primary" onClick={flow.start} disabled={flow.busy}>
                Start
              </button>
            </>
          }
        />
        {flow.problem && <p role="alert">{flow.problem}</p>}
      </>
    );
  }
  return (
    <section className="card" aria-label="Publish this version">
      <h4 className="block-title">Publish this version</h4>
      {content && (
        <p className="small">{`Exactly ${content.path}, version ${content.version}, sha256 ${content.sha256.slice(0, 16)}…: these bytes and no others.`}</p>
      )}
      {accounts !== null && accounts.length === 0 && <p className="muted">No account yet: add one in Connections, Accounts.</p>}
      {accounts !== null && accounts.length > 0 && (
        <label className="field">
          <span>Account</span>
          <select value={account} onChange={(e) => setAccount(e.target.value)} aria-label="Account">
            {accounts.map((a) => (
              <option key={a.account_id} value={a.account_id}>
                {`${a.name}: ${a.connector_label}, ${a.destination}`}
              </option>
            ))}
          </select>
        </label>
      )}
      <label className="field">
        <span>Model for Courier</span>
        <select value={modelKey} onChange={(e) => setModelKey(e.target.value)} aria-label="Model for Courier">
          {models.map((m) => (
            <option key={`${m.provider}/${m.model}`} value={`${m.provider}/${m.model}`}>
              {`${m.model}, from ${m.provider}`}
            </option>
          ))}
        </select>
      </label>
      <p className="small muted">Courier publishes this version once you approve it in the Windows confirmation; the repository and the file's path come from the account and from Delego.</p>
      <div className="row form-foot">
        <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)}>
          Cancel
        </button>
        <button
          type="button"
          className="btn btn-primary"
          onClick={prepare}
          disabled={!chosen || !content || !courier || flow.busy}
          aria-label="Prepare the brief for Courier"
        >
          Prepare the brief
        </button>
      </div>
      {(problem || flow.problem) && <p role="alert">{problem ?? flow.problem}</p>}
    </section>
  );
}

export function RunView({
  runId,
  onBack,
  backLabel,
  onOpenRun,
}: {
  runId: string;
  onBack: () => void;
  backLabel: string;
  onOpenRun: (runId: string) => void;
}) {
  const run = useRun(runId);
  const watch = useWatchlist();
  const pinnedToWatch = watch.has({ kind: "run", id: runId });
  const [cancelOutcome, setCancelOutcome] = useState<string | null>(null);
  const steps = stepsOf(run.events);
  const usage = usageOf(steps);
  const report = reportOf(steps);
  const publications = steps.filter((step) => step.tool === "repository.publish" && step.status === "SUCCEEDED");
  const failedPublications = steps.filter((step) => step.tool === "repository.publish" && step.status === "FAILED");
  const state = run.state;
  const pinned = state?.pinned;
  const budgets = pinned?.budgets ?? {};
  const finished = state ? TERMINAL.includes(state.status) : false;
  const plain = state ? stateWords(state.status, state.waiting_reason) : null;
  const segment = newSegmentOf(run.events);

  const cancel = () => {
    call("run_cancel", { run_id: runId })
      .then(() => setCancelOutcome("Cancel requested."))
      .catch((error: unknown) => setCancelOutcome(`Not cancelled: ${describe(error)}`))
      .finally(run.refresh);
  };

  return (
    <section className="page" aria-labelledby="run-title">
      <button type="button" className="link back" onClick={onBack}>
        <Glyph icon={ArrowLeft} size={14} />
        {backLabel}
      </button>
      <header className="task-head">
        <div className="grow">
          <p className="eyebrow">{`Task for ${pinned?.agent?.name ?? agentName(pinned?.skill?.id)}`}</p>
          {/* M6 T6.7 (independent review, finding 6): a plan step's task an agent proposed is a
              model's words, even once the person approved the plan. */}
          {pinned?.plan_goal_by ? (
            <>
              <h2 id="run-title" className="page-title">
                {`A task of a plan ${pinned.plan_goal_by} proposed`}
              </h2>
              <Untrusted source={`its task, written by ${pinned.plan_goal_by}`}>{state?.goal ?? ""}</Untrusted>
            </>
          ) : (
            <h2 id="run-title" className="page-title">
              {state?.goal ?? "Run"}
            </h2>
          )}
          <div className="task-lines">
            <p>{`Run ${runId}`}</p>
            {state && <p>{`Status: ${statusText(state.status, state.waiting_reason)}`}</p>}
            <p>{`Live updates: ${connectionText(run.connection)}`}</p>
          </div>
        </div>
        {plain && <Pill tone={plain.tone}>{plain.words}</Pill>}
        <button type="button" className="btn btn-quiet" aria-pressed={pinnedToWatch} onClick={() => watch.toggle({ kind: "run", id: runId })}>
          <Glyph icon={Pin} size={14} />
          {pinnedToWatch ? "Pinned" : "Pin to watchlist"}
        </button>
      </header>
      {state && waitingText(state.waiting_reason) && <p className="muted">{waitingText(state.waiting_reason)}</p>}
      {state?.status === "WAITING" && state.waiting_reason === "CONNECTION_REQUIRED" && <AccountWaitView detail={state.detail} pinned={pinned} />}
      {state?.status === "WAITING" && state.waiting_reason === "PROVIDER_UNAVAILABLE" && <ProviderKeyWaitView detail={state.detail} onEntered={run.refresh} />}
      {segment && (
        <p className="small" role="note">
          {newSegmentWords(segment)}
        </p>
      )}

      <div className="task-cols">
        <div className="task-main">
          <Conversation run={run} onOpenRun={onOpenRun} />

          {run.approvals.length > 0 && (
            <section className="block" aria-label="Waiting for your approval">
              <h3 className="block-title">Waiting for your approval</h3>
              <div className="stack">
                {run.approvals.map((approval) => (
                  <ApprovalRow key={approval.approval_id} approval={approval} onDecided={run.refresh} detailed />
                ))}
              </div>
            </section>
          )}

          <DelegoCard label={finished ? "Steps" : "Steps so far"} icon={Activity} tone={finished ? "plain" : "live"} aside={`${steps.length} ${steps.length === 1 ? "step" : "steps"}`}>
            {steps.length === 0 && <p className="muted">No step yet.</p>}
            {steps.length > 0 && (
              <table className="tbl">
                <thead>
                  <tr>
                    <th scope="col">Step</th>
                    <th scope="col">What it may do</th>
                    <th scope="col">Status</th>
                  </tr>
                </thead>
                <tbody>
                  {steps.map((step) => (
                    <tr key={step.operationId}>
                      <td>{stepName(step.kind, step.tool)}</td>
                      <td>{step.kind === "MODEL" ? "sends context to the model, after the data policy allows it" : step.toolClass ? `${EFFECT[step.toolClass] ?? step.toolClass} (${step.toolClass})` : "—"}</td>
                      <td>{stepStatusText(step.status) === step.status ? step.status : `${stepStatusText(step.status)} (${step.status})`}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {!finished && <p className="small muted">The model chooses each next step; policy decides it before it runs.</p>}
          </DelegoCard>

          {report && (
            <section className="block" aria-label={outputName(pinned?.skill?.id)}>
              <h3 className="block-title">{outputName(pinned?.skill?.id)}</h3>
              <OutputView artifactId={report} />
              {finished && <CheckView runId={runId} skill={pinned?.skill?.id} />}
              {finished && pinned?.skill?.id === PLANNING_SKILL && state?.status === "SUCCEEDED" && <SaveProposal runId={runId} />}
              {finished && pinned?.skill?.id !== PLANNING_SKILL && <HandOver runId={runId} artifactId={report} pinned={pinned} onOpenRun={onOpenRun} />}
            </section>
          )}

          {(publications.length > 0 || failedPublications.length > 0) && (
            <section className="block" aria-label="Publication">
              <h3 className="block-title">Publication</h3>
              {publications.map((step) => (
                <PublicationView key={step.operationId} step={step} />
              ))}
              {failedPublications.map((step) => (
                <NotPublishedView key={step.operationId} step={step} />
              ))}
            </section>
          )}
          {!report && finished && pinned?.handover && <CheckView runId={runId} skill={pinned?.skill?.id} />}
          {/* M7 T7.10: the task's proof, once it ended. */}
          {finished && <ProofCard runId={runId} dataClass={pinned?.data_class} />}
          {/* M7 T7.13: what Delego's records relate to this task; read again once it ends. */}
          <RelatedCard key={finished ? "ended" : "running"} kind="RUN" id={runId} onOpenRun={onOpenRun} />

          <details className="block timeline-box">
            <summary className="block-title">{`Timeline (${run.events.length} events)`}</summary>
            <ol className="timeline">
              {run.events.map((event) => (
                <li key={event.gseq}>{`${event.seq}. ${eventWithKind(event.kind)}`}</li>
              ))}
            </ol>
          </details>
        </div>

        <aside className="task-side" aria-label="Details">
          <section className="card">
            <h3 className="block-title">What it was given</h3>
            <Facts
              rows={[
                [
                  "Skill",
                  pinned?.skill ? `${pinned.skill.id}, version ${pinned.skill.version} (fingerprint ${pinned.skill.digest.slice(0, 16)}…)` : "none",
                ],
                ["Model", pinned?.model ? `${pinned.model.model}, from provider ${pinned.model.provider} (format ${pinned.model.protocol})` : "none"],
                ["Data class", dataClassText(pinned?.data_class)],
                ["Most it may do", pinned?.max_class ? `${EFFECT[pinned.max_class] ?? pinned.max_class} (${pinned.max_class})` : "unknown"],
                ["Tools it may use", (pinned?.tools ?? []).join(", ") || "none"],
                ...(pinned?.handover
                  ? ([["Handed over", `${pinned.handover.path}, version ${pinned.handover.version}, sha256 ${pinned.handover.sha256.slice(0, 16)}…`]] as [string, string][])
                  : []),
                ...Object.entries(pinned?.connections ?? {}).map(
                  ([tool, binding]) => [`Account for ${tool}`, `${binding.destination ?? "no destination"} (account ${binding.account})`] as [string, string],
                ),
              ]}
            />
          </section>
          <section className="card">
            <h3 className="block-title">Used so far</h3>
            <Meter label="Model calls" used={usage.modelCalls} limit={budgets.model_calls} />
            <Meter label="Tool calls" used={usage.toolCalls} limit={budgets.tool_calls} />
            <Meter label="Tokens" used={usage.tokens} limit={budgets.total_tokens} />
            <p className="small muted">Cost: not known. The provider reports tokens, not prices, and no price is configured for this model.</p>
          </section>
          {state && !finished && (
            <section className="card">
              <button type="button" className="btn btn-stop" onClick={cancel} disabled={state.cancel_requested}>
                Cancel the run
              </button>
              {state.cancel_requested && <p className="small">A cancel is requested.</p>}
              {cancelOutcome && (
                <p className="small" role="status">
                  {cancelOutcome}
                </p>
              )}
            </section>
          )}
        </aside>
      </div>
    </section>
  );
}
