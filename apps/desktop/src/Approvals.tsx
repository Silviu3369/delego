import { useCallback, useEffect, useState } from "react";
import { call, type ApprovalView } from "./core";
import { describe, reasonText } from "./words";

// M3 T3.4, T3.6: the window asks; the shell decides. Approve opens the native confirmation
// outside the WebView (ADR-012), which shows what Core recorded; only a confirmation there
// approves. Each approval says why the policy asks for it, in plain words (T3.5).

type Subject = { tool?: unknown; destination?: unknown; arguments?: unknown; connection?: unknown };

function subjectOf(approval: ApprovalView): Subject {
  return (approval.subject ?? {}) as Subject;
}

/** What an approval authorises, in one line, from Core's record. */
export function approvalText(approval: ApprovalView): string {
  const subject = subjectOf(approval);
  const tool = typeof subject.tool === "string" ? subject.tool : "an action";
  const destination =
    typeof subject.destination === "string" && subject.destination !== ""
      ? ` to ${subject.destination}`
      : "";
  return `Approval needed: ${tool}${destination}`;
}

function minutesLeft(approval: ApprovalView): number {
  return Math.max(0, Math.ceil((approval.expires_at_ms - Date.now()) / 60_000));
}

export function ApprovalRow({
  approval,
  onDecided,
  detailed = false,
}: {
  approval: ApprovalView;
  onDecided: () => void;
  detailed?: boolean;
}) {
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
  const subject = subjectOf(approval);
  return (
    <div className="approval" role="group" aria-label={approvalText(approval)}>
      <p>{approvalText(approval)}</p>
      <p>{`Why: ${reasonText(approval.reason)}`}</p>
      {detailed && (
        <>
          <p>{`Payload: ${JSON.stringify(subject.arguments ?? null)}`}</p>
          <p>{`Account: ${typeof subject.connection === "string" ? subject.connection : "none"}`}</p>
          <p>{`Digest: ${approval.digest.slice(0, 16)}…`}</p>
          <p>{`Expires: in ${minutesLeft(approval)} min`}</p>
        </>
      )}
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

/** The Approvals screen: every approval waiting for the user. */
export function Approvals({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
  const [approvals, setApprovals] = useState<ApprovalView[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [reads, setReads] = useState(0);
  const reload = useCallback(() => setReads((n) => n + 1), []);

  useEffect(() => {
    let active = true;
    call<{ approvals: ApprovalView[] }>("approval_list")
      .then((answer) => {
        if (active) {
          setApprovals(answer.body.approvals);
          setProblem(null);
        }
      })
      .catch((error: unknown) => {
        if (active) {
          setProblem(describe(error));
        }
      });
    return () => {
      active = false;
    };
  }, [reads]);

  return (
    <section aria-labelledby="approvals-title">
      <h2 id="approvals-title">Approvals</h2>
      {problem && <p role="alert">{`The approvals could not be read: ${problem}`}</p>}
      {approvals !== null && approvals.length === 0 && <p>Nothing waits for your approval.</p>}
      {approvals?.map((approval) => (
        <article key={approval.approval_id} className="card">
          <ApprovalRow approval={approval} onDecided={reload} detailed />
          <button type="button" className="link" onClick={() => onOpenRun(approval.run_id)}>
            Open its run
          </button>
        </article>
      ))}
    </section>
  );
}
