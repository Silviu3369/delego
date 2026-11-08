import { useEffect, useState } from "react";
import { call, type ArtifactContent, type PassageText } from "./core";
import { ApprovalRow } from "./Approvals";
import { connectionText, reportOf, stepsOf, usageOf, useRun } from "./useRun";
import { TERMINAL, describe, eventText, statusText, waitingText } from "./words";

// M3 T3.6, the Run screen: goal, skill, model, limits, live timeline, steps and receipts,
// approvals, tokens used, the report with clickable citations, the code check, cancel. All
// text is shown as text (React escapes it): no HTML from a run is ever rendered.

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

function ReportView({ artifactId }: { artifactId: string }) {
  const [content, setContent] = useState<ArtifactContent | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [passage, setPassage] = useState<PassageText | null>(null);
  const [passageProblem, setPassageProblem] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    call<ArtifactContent>("artifact_get", { artifact_id: artifactId })
      .then((answer) => active && setContent(answer.body))
      .catch((error: unknown) => active && setProblem(describe(error)));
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
    return <p>Reading the report…</p>;
  }
  const report = parseReport(content.text);
  return (
    <div className="report">
      <p>{`${content.path}, version ${content.version}, ${content.bytes} bytes, sha256 ${content.sha256.slice(0, 16)}…`}</p>
      {report === null && <pre className="plain">{content.text ?? "(not text)"}</pre>}
      {report && (
        <>
          <h3>{report.title ?? "Report"}</h3>
          {report.question && <p>{`Question: ${report.question}`}</p>}
          {report.summary && <p>{report.summary}</p>}
          <ol>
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
                    {`[passage ${citation.passage}]`}
                  </button>
                ))}
              </li>
            ))}
          </ol>
          {(report.gaps ?? []).length > 0 && (
            <>
              <h4>Gaps</h4>
              <ul>
                {(report.gaps ?? []).map((gap, index) => (
                  <li key={index}>{gap}</li>
                ))}
              </ul>
            </>
          )}
        </>
      )}
      <div role="region" aria-live="polite" aria-label="Cited passage">
        {passageProblem && <p role="alert">{`The passage could not be read: ${passageProblem}`}</p>}
        {passage && (
          <blockquote>
            <p>{`From ${passage.name} (version ${passage.version}), passage ${passage.passage}:`}</p>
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
    <div>
      <button type="button" onClick={check}>
        Check the run by code
      </button>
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
    </div>
  );
}

export function RunView({ runId, onBack }: { runId: string; onBack: () => void }) {
  const run = useRun(runId);
  const [cancelOutcome, setCancelOutcome] = useState<string | null>(null);
  const steps = stepsOf(run.events);
  const usage = usageOf(steps);
  const report = reportOf(steps);
  const state = run.state;
  const pinned = state?.pinned;
  const budgets = pinned?.budgets ?? {};
  const finished = state ? TERMINAL.includes(state.status) : false;

  const cancel = () => {
    call("run_cancel", { run_id: runId })
      .then(() => setCancelOutcome("Cancel requested."))
      .catch((error: unknown) => setCancelOutcome(`Not cancelled: ${describe(error)}`))
      .finally(run.refresh);
  };

  return (
    <section aria-labelledby="run-title">
      <button type="button" className="link" onClick={onBack}>
        Back to Home
      </button>
      <h2 id="run-title">{state?.goal ?? "Run"}</h2>
      <p>{`Run ${runId}`}</p>
      {state && <p>{`Status: ${statusText(state.status, state.waiting_reason)}`}</p>}
      {state && waitingText(state.waiting_reason) && <p>{waitingText(state.waiting_reason)}</p>}
      <p>{`Connection: ${connectionText(run.connection)}`}</p>
      {state && !finished && (
        <p>
          <button type="button" onClick={cancel} disabled={state.cancel_requested}>
            Cancel the run
          </button>
          {state.cancel_requested && " A cancel is requested."}
          {cancelOutcome && <span role="status">{` ${cancelOutcome}`}</span>}
        </p>
      )}

      <h3>What it was given</h3>
      <dl>
        <dt>Skill</dt>
        <dd>
          {pinned?.skill
            ? `${pinned.skill.id} ${pinned.skill.version} (digest ${pinned.skill.digest.slice(0, 16)}…)`
            : "none"}
        </dd>
        <dt>Model</dt>
        <dd>{pinned?.model ? `${pinned.model.model} at ${pinned.model.provider} (${pinned.model.protocol})` : "none"}</dd>
        <dt>Data class</dt>
        <dd>{pinned?.data_class ?? "unknown"}</dd>
        <dt>Highest action class</dt>
        <dd>{pinned?.max_class ?? "unknown"}</dd>
        <dt>Tools</dt>
        <dd>{(pinned?.tools ?? []).join(", ") || "none"}</dd>
      </dl>

      <h3>Used so far</h3>
      <ul>
        <li>{`Model calls: ${usage.modelCalls} of ${budgets.model_calls ?? "?"}`}</li>
        <li>{`Tool calls: ${usage.toolCalls} of ${budgets.tool_calls ?? "?"}`}</li>
        <li>{`Tokens: ${usage.tokens} of ${budgets.total_tokens ?? "?"}`}</li>
        <li>Cost: not known (no price is configured for the model).</li>
      </ul>

      {run.approvals.length > 0 && (
        <>
          <h3>Waiting for your approval</h3>
          {run.approvals.map((approval) => (
            <ApprovalRow key={approval.approval_id} approval={approval} onDecided={run.refresh} detailed />
          ))}
        </>
      )}

      <h3>Steps</h3>
      <table>
        <thead>
          <tr>
            <th scope="col">Step</th>
            <th scope="col">Class</th>
            <th scope="col">Status</th>
          </tr>
        </thead>
        <tbody>
          {steps.map((step) => (
            <tr key={step.operationId}>
              <td>{step.kind === "MODEL" ? "Model call" : step.tool ?? "Tool call"}</td>
              <td>{step.toolClass ?? "—"}</td>
              <td>{step.status}</td>
            </tr>
          ))}
        </tbody>
      </table>

      {report && (
        <>
          <h3>Report</h3>
          <ReportView artifactId={report} />
          {finished && <CheckView runId={runId} />}
        </>
      )}

      <h3>{`Timeline (${run.events.length} events)`}</h3>
      <ol className="timeline">
        {run.events.map((event) => (
          <li key={event.gseq}>{`${event.seq}. ${eventText(event.kind)}`}</li>
        ))}
      </ol>
    </section>
  );
}
