import { useEffect, useState } from "react";
import {
  call,
  isRejection,
  watchRun,
  type ApprovalView,
  type EventView,
  type RunState,
  type RunSummary,
} from "./core";

// M3 T3.3: the runs, rebuilt only from Core. A window that opens, or opens again after it was
// closed or killed, asks Core for the runs, then for each run its state, its pending approvals
// and every event from the first, and watches the unfinished ones live. Nothing is kept in the
// window between openings, and a run is shown as finished only when Core says so.

const RETRY_MS = 2000;
const LIST_REFRESH_MS = 5000;

function describe(error: unknown): string {
  if (isRejection(error)) {
    return error.message;
  }
  return typeof error === "string" ? error : "unknown error";
}

type Connection = "live" | "reconnecting" | "finished" | { unreachable: string };

function connectionText(connection: Connection): string {
  if (connection === "live") {
    return "live";
  }
  if (connection === "reconnecting") {
    return "reconnecting to the engine…";
  }
  if (connection === "finished") {
    return "the run has finished";
  }
  return `the engine is not reachable (${connection.unreachable}); trying again`;
}

function statusText(status: string, waitingReason: string | null): string {
  return waitingReason ? `${status} (${waitingReason})` : status;
}

/** What an approval authorises, in one line, from Core's record. */
function approvalText(approval: ApprovalView): string {
  const subject = (approval.subject ?? {}) as { tool?: unknown; destination?: unknown };
  const tool = typeof subject.tool === "string" ? subject.tool : "an action";
  const destination =
    typeof subject.destination === "string" && subject.destination !== ""
      ? ` to ${subject.destination}`
      : "";
  return `Approval needed: ${tool}${destination}`;
}

// T3.4: the window asks; the shell decides. Approve opens the native confirmation outside the
// WebView (ADR-012), which shows what Core recorded; only a confirmation there approves.
function ApprovalRow({ approval, onDecided }: { approval: ApprovalView; onDecided: () => void }) {
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const decide = (decision: "approve" | "deny") => {
    setBusy(true);
    setOutcome(null);
    call("approval_decide", { approval_id: approval.approval_id, decision })
      .then(() => setOutcome(decision === "approve" ? "Approved" : "Denied"))
      .catch((error: unknown) => setOutcome(`Not decided: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        onDecided();
      });
  };
  return (
    <div className="approval">
      <p>{approvalText(approval)}</p>
      <button type="button" disabled={busy} onClick={() => decide("approve")}>
        Approve
      </button>
      <button type="button" disabled={busy} onClick={() => decide("deny")}>
        Deny
      </button>
      {outcome && <p role="status">{outcome}</p>}
    </div>
  );
}

function RunCard({ summary }: { summary: RunSummary }) {
  const runId = summary.run_id;
  const [state, setState] = useState<RunState | null>(null);
  const [approvals, setApprovals] = useState<ApprovalView[]>([]);
  const [events, setEvents] = useState<EventView[]>([]);
  const [connection, setConnection] = useState<Connection>("live");
  const [refreshes, setRefreshes] = useState(0);

  useEffect(() => {
    let active = true;
    let after = 0;
    let timer: number | undefined;

    const refresh = () => {
      Promise.all([
        call<RunState>("run_get", { run_id: runId }),
        call<{ approvals: ApprovalView[] }>("approval_list"),
      ])
        .then(([run, pending]) => {
          if (active) {
            setState(run.body);
            setApprovals(pending.body.approvals.filter((a) => a.run_id === runId));
          }
        })
        .catch(() => {
          // The watch reports the connection; the next batch refreshes again.
        });
    };

    const watch = () => {
      watchRun(runId, after, (item) => {
        if (!active) {
          return;
        }
        if (item.kind === "run.events") {
          const fresh = item.body.events.filter((event) => event.gseq > after);
          if (fresh.length > 0) {
            after = fresh[fresh.length - 1].gseq;
            setEvents((known) => [...known, ...fresh]);
          }
          setConnection("live");
          refresh();
        } else if (item.kind === "link.lost") {
          setConnection("reconnecting");
        } else {
          setConnection("live");
        }
      })
        .then((end) => {
          if (active) {
            setConnection(end.finished ? "finished" : "live");
            refresh();
          }
        })
        .catch((error: unknown) => {
          if (active) {
            setConnection({ unreachable: describe(error) });
            timer = window.setTimeout(watch, RETRY_MS);
          }
        });
    };

    refresh();
    watch();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [runId]);

  // After a decision: the state and the approvals again, from Core.
  useEffect(() => {
    if (refreshes === 0) {
      return;
    }
    let active = true;
    Promise.all([
      call<RunState>("run_get", { run_id: runId }),
      call<{ approvals: ApprovalView[] }>("approval_list"),
    ])
      .then(([run, pending]) => {
        if (active) {
          setState(run.body);
          setApprovals(pending.body.approvals.filter((a) => a.run_id === runId));
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [refreshes, runId]);

  const status = state ?? summary;
  const last = events.length > 0 ? events[events.length - 1] : null;
  return (
    <article className="run" aria-label={`Run ${runId}`}>
      <h2>{summary.goal}</h2>
      {/* One text per line, so a screen reader (and the Q12 test) reads each as a whole. */}
      <p>{`Run ${runId}`}</p>
      <p>{`Status: ${statusText(status.status, status.waiting_reason)}`}</p>
      <p>{`Events: ${events.length}`}</p>
      <p>{`Last event: ${last ? last.kind : "none yet"}`}</p>
      <p>{`Pending approvals: ${approvals.length}`}</p>
      <p>{`Connection: ${connectionText(connection)}`}</p>
      {approvals.map((approval) => (
        <ApprovalRow
          key={approval.approval_id}
          approval={approval}
          onDecided={() => setRefreshes((n) => n + 1)}
        />
      ))}
    </article>
  );
}

export function Runs() {
  const [runs, setRuns] = useState<RunSummary[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const load = () => {
      call<{ runs: RunSummary[] }>("run_list")
        .then((answer) => {
          if (active) {
            setRuns(answer.body.runs);
            setProblem(null);
          }
        })
        .catch((error: unknown) => {
          if (active) {
            setProblem(describe(error));
          }
        });
    };
    load();
    const timer = window.setInterval(load, LIST_REFRESH_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  return (
    <section className="runs" aria-labelledby="runs-title">
      <h2 id="runs-title">Runs</h2>
      {problem && <p role="alert">The runs could not be read: {problem}</p>}
      {runs === null && !problem && <p>Reading the runs…</p>}
      {runs !== null && runs.length === 0 && <p>No runs yet.</p>}
      {runs?.map((run) => (
        <RunCard key={run.run_id} summary={run} />
      ))}
    </section>
  );
}
