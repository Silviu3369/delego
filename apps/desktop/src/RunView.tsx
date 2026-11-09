import { Activity, ArrowLeft, ListChecks, Pin } from "lucide-react";
import { useEffect, useState } from "react";
import { agentName } from "./presets";
import { call, type ArtifactContent, type DocumentView, type PassageText } from "./core";
import { ApprovalRow } from "./Approvals";
import { Conversation } from "./Conversation";
import { DelegoCard, Facts, Glyph, Meter, ModelText, Pill } from "./ui";
import { connectionText, reportOf, stepsOf, usageOf, useRun } from "./useRun";
import { useWatchlist } from "./Watchlist";
import { EFFECT, TERMINAL, dataClassText, describe, eventWithKind, stateWords, statusText, stepName, stepStatusText, waitingText } from "./words";

// M3 T3.6, T3.6a: a run, on the task page of ux.md §4.3: goal, state, what it was given, the
// limits used, live steps, approvals, the report with clickable citations, the code check,
// cancel, the timeline. All text is shown as text (React escapes it): no HTML from a run is
// ever rendered. T3.6b: the conversation with the agent beside the work (its words, its
// questions and your answers, follow-ups), the agent's name and pinning to the watchlist.

type Citation = { source_id: string; passage: number };
type Finding = { claim: string; citations: Citation[] };
type Report = { title?: string; question?: string; summary?: string; findings?: Finding[]; gaps?: string[] };

function parseReport(text: string | null): Report | null {
  if (text === null) {
    return null;
  }
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" && value !== null ? (value as Report) : null;
  } catch {
    return null;
  }
}

export function ReportView({ artifactId }: { artifactId: string }) {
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

  const open = (citation: Citation) => {
    setPassageProblem(null);
    call<PassageText>("passage_get", citation)
      .then((answer) => setPassage(answer.body))
      .catch((error: unknown) => setPassageProblem(describe(error)));
  };

  if (problem) {
    return <p role="alert">{`The report could not be read: ${problem}`}</p>;
  }
  if (!content) {
    return <p className="muted">Reading the report…</p>;
  }
  const report = parseReport(content.text);
  return (
    <div className="report">
      <p className="small muted">{`${content.path}, version ${content.version}, ${content.bytes} bytes, sha256 ${content.sha256.slice(0, 16)}…`}</p>
      {report === null && <pre className="plain">{content.text ?? "(not text)"}</pre>}
      {report && (
        <ModelText>
          <h4 className="report-title">{report.title ?? "Report"}</h4>
          {report.question && <p>{`Question: ${report.question}`}</p>}
          {report.summary && <p className="report-summary">{report.summary}</p>}
          <ol className="findings">
            {(report.findings ?? []).map((finding, index) => (
              <li key={index}>
                <p>{finding.claim}</p>
                {(finding.citations ?? []).map((citation, n) => (
                  <button
                    key={n}
                    type="button"
                    className="citation"
                    onClick={() => open(citation)}
                    aria-label={`Open the cited passage ${citation.passage} of finding ${index + 1}`}
                  >
                    {`[${names[citation.source_id] ?? "a document"}, passage ${citation.passage}]`}
                  </button>
                ))}
              </li>
            ))}
          </ol>
          {(report.gaps ?? []).length > 0 && (
            <>
              <h5>Gaps</h5>
              <ul>
                {(report.gaps ?? []).map((gap, index) => (
                  <li key={index}>{gap}</li>
                ))}
              </ul>
            </>
          )}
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

function CheckView({ runId }: { runId: string }) {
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
      <p className="small muted">The check proves every citation names a passage the run read; it does not prove the conclusions.</p>
      {problem && <p role="alert">{`The check could not run: ${problem}`}</p>}
      {result && result.passed && <p role="status">Check passed: the report and its citations hold.</p>}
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
  const state = run.state;
  const pinned = state?.pinned;
  const budgets = pinned?.budgets ?? {};
  const finished = state ? TERMINAL.includes(state.status) : false;
  const plain = state ? stateWords(state.status, state.waiting_reason) : null;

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
          <p className="eyebrow">{`Task for ${agentName(pinned?.skill?.id)}`}</p>
          <h2 id="run-title" className="page-title">
            {state?.goal ?? "Run"}
          </h2>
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
            <section className="block" aria-label="Report">
              <h3 className="block-title">Report</h3>
              <ReportView artifactId={report} />
              {finished && <CheckView runId={runId} />}
            </section>
          )}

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
