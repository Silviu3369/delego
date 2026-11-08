import { useCallback, useEffect, useState } from "react";
import { call, type ApprovalView, type ArtifactSummary, type RunSummary } from "./core";
import { ApprovalRow } from "./Approvals";
import { connectionText, useRun } from "./useRun";
import { describe, localTime, statusText, waitingText } from "./words";

// M3 T3.6, Home: what needs the user (approvals, unknown outcomes), the runs with the reason
// they wait in plain words, the recent reports. All read from Core, nothing kept between
// openings.

const REFRESH_MS = 5000;

/** Reads `command` now and every few seconds. */
function usePolled<T>(command: "run_list" | "approval_list" | "artifact_list") {
  const [value, setValue] = useState<T | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [reads, setReads] = useState(0);
  const reload = useCallback(() => setReads((n) => n + 1), []);
  useEffect(() => {
    let active = true;
    const load = () =>
      call<T>(command)
        .then((answer) => {
          if (active) {
            setValue(answer.body);
            setProblem(null);
          }
        })
        .catch((error: unknown) => {
          if (active) {
            setProblem(describe(error));
          }
        });
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [command, reads]);
  return { value, problem, reload };
}

function RunCard({ summary, onOpen }: { summary: RunSummary; onOpen: () => void }) {
  const run = useRun(summary.run_id);
  const status = run.state ?? summary;
  const waiting = waitingText(status.waiting_reason);
  const last = run.events.length > 0 ? run.events[run.events.length - 1] : null;
  return (
    <article className="card" aria-label={`Run ${summary.run_id}`}>
      <h3>{summary.goal}</h3>
      {/* One text per line, so a screen reader (and the Q12 test) reads each as a whole. */}
      <p>{`Run ${summary.run_id}`}</p>
      <p>{`Status: ${statusText(status.status, status.waiting_reason)}`}</p>
      {waiting && <p className={status.waiting_reason === "RECONCILIATION" ? "warning" : ""}>{waiting}</p>}
      <p>{`Events: ${run.events.length}`}</p>
      <p>{`Last event: ${last ? last.kind : "none yet"}`}</p>
      <p>{`Pending approvals: ${run.approvals.length}`}</p>
      <p>{`Connection: ${connectionText(run.connection)}`}</p>
      <button type="button" onClick={onOpen} aria-label={`Open run ${summary.goal}`}>
        Open
      </button>
    </article>
  );
}

export function Home({
  version,
  onOpenRun,
  onOpenApprovals,
}: {
  version: string;
  onOpenRun: (runId: string) => void;
  onOpenApprovals: () => void;
}) {
  const runs = usePolled<{ runs: RunSummary[] }>("run_list");
  const approvals = usePolled<{ approvals: ApprovalView[] }>("approval_list");
  const reports = usePolled<{ artifacts: ArtifactSummary[] }>("artifact_list");
  const pending = approvals.value?.approvals ?? [];
  const unknown = (runs.value?.runs ?? []).filter((r) => r.waiting_reason === "RECONCILIATION");

  return (
    <>
      <section aria-labelledby="needs-title">
        <h2 id="needs-title">Needs you</h2>
        {approvals.problem && <p role="alert">{`The approvals could not be read: ${approvals.problem}`}</p>}
        {pending.length === 0 && unknown.length === 0 && <p>Nothing needs you now.</p>}
        {pending.map((approval) => (
          <ApprovalRow
            key={approval.approval_id}
            approval={approval}
            onDecided={() => {
              approvals.reload();
              runs.reload();
            }}
          />
        ))}
        {pending.length > 0 && (
          <button type="button" className="link" onClick={onOpenApprovals}>
            Every approval, in detail
          </button>
        )}
        {unknown.map((run) => (
          <p key={run.run_id} className="warning">
            {`Unknown outcome in "${run.goal}": Delego is checking what really happened.`}
          </p>
        ))}
      </section>

      <section aria-labelledby="runs-title">
        <h2 id="runs-title">Runs</h2>
        {runs.problem && <p role="alert">{`The runs could not be read: ${runs.problem}`}</p>}
        {runs.value === null && !runs.problem && <p>Reading the runs…</p>}
        {runs.value !== null && runs.value.runs.length === 0 && <p>No runs yet.</p>}
        {runs.value?.runs.map((run) => (
          <RunCard key={run.run_id} summary={run} onOpen={() => onOpenRun(run.run_id)} />
        ))}
      </section>

      <section aria-labelledby="reports-title">
        <h2 id="reports-title">Recent reports</h2>
        {reports.value !== null && reports.value.artifacts.length === 0 && <p>No reports yet.</p>}
        <ul>
          {reports.value?.artifacts.slice(0, 5).map((artifact) => (
            <li key={artifact.artifact_id}>
              {`${artifact.path} (version ${artifact.version}, ${localTime(artifact.created_at_ms)})`}
              {artifact.run_id && (
                <button
                  type="button"
                  className="link"
                  onClick={() => onOpenRun(artifact.run_id as string)}
                  aria-label={`Open the run that wrote ${artifact.path}`}
                >
                  Open its run
                </button>
              )}
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="engine-title">
        <h2 id="engine-title">Engine</h2>
        <p>{`Delego engine ${version}, connected.`}</p>
      </section>
    </>
  );
}
