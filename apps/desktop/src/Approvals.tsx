import { ShieldAlert } from "lucide-react";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { call, type ApprovalView } from "./core";
import { DelegoCard, Facts, PageHead, Planned } from "./ui";
import { describe, reasonText } from "./words";

// M3 T3.4, T3.6, T3.6a: the window asks; the shell decides. Approve opens the native
// confirmation outside the WebView (ADR-012), which shows what Core recorded; only a
// confirmation there approves. Each approval says why the policy asks for it, in plain words
// (T3.5). An approval is Delego's voice: a card drawn from Core's record (ux.md §2.2).

type Subject = {
  tool?: unknown;
  destination?: unknown;
  arguments?: unknown;
  connection?: unknown;
  artifacts?: { path_id?: string; version?: number; sha256?: string }[];
};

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
  onOpenRun,
  detailed = false,
}: {
  approval: ApprovalView;
  onDecided: () => void;
  onOpenRun?: (runId: string) => void;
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
    <DelegoCard
      label="Delego asks you"
      icon={ShieldAlert}
      tone="auth"
      aside={`expires in ${minutesLeft(approval)} min`}
      actions={
        <>
          {onOpenRun && (
            <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(approval.run_id)}>
              Open its run
            </button>
          )}
          <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => decide("deny")}>
            Deny
          </button>
          <button type="button" className="btn btn-auth" disabled={busy} onClick={() => decide("approve")}>
            Approve
          </button>
        </>
      }
    >
      <p className="ask-q">{approvalText(approval)}</p>
      <p>{`Why: ${reasonText(approval.reason)}`}</p>
      {detailed && (
        <Facts
          rows={[
            ["Exactly what (payload)", <span className="code">{JSON.stringify(subject.arguments ?? null)}</span>],
            ...(subject.artifacts ?? []).map(
              (artifact) =>
                [
                  "The exact bytes",
                  <span className="code">{`${artifact.path_id ?? "?"}, version ${artifact.version ?? "?"}, sha256 ${(artifact.sha256 ?? "").slice(0, 16)}…`}</span>,
                ] as [string, ReactNode],
            ),
            ["On which account", typeof subject.connection === "string" ? subject.connection : "none"],
            ["Fingerprint (digest)", <span className="code">{`${approval.digest.slice(0, 16)}…`}</span>],
            ["Expires", `in ${minutesLeft(approval)} min`],
          ]}
        />
      )}
      <p className="small muted">Approving opens a Windows confirmation outside this window; only that confirmation approves.</p>
      {outcome && (
        <p role="status" className="outcome">
          {outcome}
        </p>
      )}
    </DelegoCard>
  );
}

/** Permissions (ux.md §4.8): what waits for the person's answer; the rest arrives with T3.7. */
export function Permissions({ onOpenRun }: { onOpenRun: (runId: string) => void }) {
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
    <section className="page" aria-labelledby="permissions-title">
      <PageHead
        id="permissions-title"
        title="Permissions"
        lead="What Delego and its agents may do. Each question is about one exact action, used once; approving happens only in the Windows confirmation, saying no works from here."
      />
      <section className="block" aria-labelledby="waiting-title">
        <h3 id="waiting-title" className="block-title">
          Waiting for your answer
        </h3>
        {problem && <p role="alert">{`The approvals could not be read: ${problem}`}</p>}
        {approvals !== null && approvals.length === 0 && <p className="muted">Nothing waits for your approval.</p>}
        <div className="stack">
          {approvals?.map((approval) => (
            <ApprovalRow key={approval.approval_id} approval={approval} onDecided={reload} onOpenRun={onOpenRun} detailed />
          ))}
        </div>
      </section>
      <section className="block" aria-labelledby="rules-title">
        <h3 id="rules-title" className="block-title">
          Where your documents may go, and what each agent may do
        </h3>
        <div className="later-box">
          <p>
            The data rules per class, each agent's limits and standing permissions get their screens in T3.7 and later. <Planned when="T3.7" />
          </p>
        </div>
      </section>
    </section>
  );
}
