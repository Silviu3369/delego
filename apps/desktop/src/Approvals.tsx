import { ShieldAlert } from "lucide-react";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { call, type AccountView, type ApprovalView, type ToolServerView } from "./core";
import { DelegoCard, Facts, PageHead } from "./ui";
import { describe, localTime, reasonText } from "./words";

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

/** The account or tool server an approval acts on, as the native confirmation names it (M7
 * T7.2): by the name the person gave it, which Core read by the subject's exact id; the id itself
 * when Core names nothing for it; "none" when the subject names no account. */
export function connectionWords(approval: ApprovalView): [string, string] {
  const subject = subjectOf(approval);
  const id = typeof subject.connection === "string" && subject.connection !== "" ? subject.connection : null;
  const named = approval.connection_name;
  if (id === null || !named) {
    return ["On which account", id ?? "none"];
  }
  return [named.kind === "TOOL_SERVER" ? "On which tool server" : "On which account", named.removed ? `${named.name} (removed)` : named.name];
}

/** The lifetimes a standing permission may be given (M5 T5.17; Core and the shell check them too). */
const GRANT_CHOICES: (number | null)[] = [null, 7, 30, 90];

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
  // M5 T5.17: approving may also allow the same exact action without asking for a while; the
  // native confirmation says so. Only an action that fixes an account and a destination can.
  // M5 T5.12: for a public read that leaves this computer, Core offers instead any question to
  // the same server (its address fixed, the question free, only in tasks holding PUBLIC data).
  const [grantDays, setGrantDays] = useState<number | null>(null);
  const anyQuestion = approval.any_question === true;
  const decide = (decision: "approve" | "deny") => {
    setBusy(true);
    setOutcome(null);
    const args: Record<string, unknown> = { approval_id: approval.approval_id, decision };
    if (decision === "approve" && grantDays !== null) {
      args.grant_days = grantDays;
      if (anyQuestion) {
        args.grant_scope = "any_question";
      }
    }
    call<{ grant_id?: string }>("approval_decide", args)
      .then((answer) =>
        setOutcome(
          decision === "deny"
            ? "Denied"
            : answer.body.grant_id
              ? anyQuestion
                ? `Approved, and any question this tool sends to the same server may run without asking for ${grantDays} days, in tasks that hold only PUBLIC data (Permissions, Standing permissions).`
                : `Approved, and the same action may run without asking for ${grantDays} days (Permissions, Standing permissions).`
              : "Approved",
        ),
      )
      .catch((error: unknown) => setOutcome(`Not decided: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        onDecided();
      });
  };
  const subject = subjectOf(approval);
  // M7 T7.8: an action whose tool changed since it was asked for cannot be approved; Core says
  // why, and only Deny is offered.
  const stale = approval.needs_new_approval;
  const grantable =
    stale === undefined && typeof subject.connection === "string" && typeof subject.destination === "string" && subject.destination !== "";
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
          <button type="button" className="btn btn-auth" disabled={busy || stale !== undefined} onClick={() => decide("approve")}>
            Approve
          </button>
        </>
      }
    >
      <p className="ask-q">{approvalText(approval)}</p>
      <p>{`Why: ${reasonText(approval.reason)}`}</p>
      {stale !== undefined && (
        <p role="alert">
          {stale}
        </p>
      )}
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
            connectionWords(approval),
            ["Fingerprint (digest)", <span className="code">{`${approval.digest.slice(0, 16)}…`}</span>],
            ["Expires", `in ${minutesLeft(approval)} min`],
          ]}
        />
      )}
      {grantable && (
        <div
          className="small grant-pick"
          role="radiogroup"
          aria-label={anyQuestion ? "Also allow any question to this server without asking" : "Also allow the same action without asking"}
        >
          <span>{anyQuestion ? "Also allow any question to this server without asking, in tasks that hold only PUBLIC data:" : "Also allow the same action without asking:"}</span>
          {GRANT_CHOICES.map((days) => (
            <label key={days ?? "no"}>
              <input
                type="radio"
                name={`grant-${approval.approval_id}`}
                checked={grantDays === days}
                disabled={busy}
                onChange={() => setGrantDays(days)}
              />{" "}
              {days === null ? "no, ask me each time" : `for ${days} days`}
            </label>
          ))}
        </div>
      )}
      <p className="small muted">
        {stale === undefined
          ? "Approving opens a Windows confirmation outside this window; only that confirmation approves."
          : "Deny closes it; the task goes on without this action."}
      </p>
      {outcome && (
        <p role="status" className="outcome">
          {outcome}
        </p>
      )}
    </DelegoCard>
  );
}

/** Permissions (ux.md §4.8): what waits for the person's answer, and the standing permissions (M5 T5.17). */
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
      <StandingPermissions refresh={reads} />
      <section className="block" aria-labelledby="rules-title">
        <h3 id="rules-title" className="block-title">
          Where your documents may go, and what each agent may do
        </h3>
        <div className="later-box">
          <p>The data rules per class are in Connections; each agent's limits on its page in Agents.</p>
        </div>
      </section>
    </section>
  );
}

type GrantView = {
  grant_id: string;
  tool_id: string;
  operation: string;
  connection_id: string | null;
  destination: string | null;
  bounds: { name: string; equals?: string; at_most?: number }[];
  data_class: string;
  created_at_ms: number;
  expires_at_ms: number;
  revoked_at_ms: number | null;
  uses: number;
};

function grantState(grant: GrantView): string {
  if (grant.revoked_at_ms !== null) {
    return `Revoked ${localTime(grant.revoked_at_ms)}`;
  }
  return grant.expires_at_ms <= Date.now() ? `Expired ${localTime(grant.expires_at_ms)}` : `Active until ${localTime(grant.expires_at_ms)}`;
}

function boundsText(grant: GrantView): string {
  return grant.bounds.map((bound) => (bound.equals !== undefined ? `${bound.name} = ${bound.equals}` : `${bound.name} at most ${bound.at_most}`)).join("; ");
}

/** What a standing permission lets run without asking, in words. */
function grantReach(grant: GrantView): string {
  // M5 T5.12: no argument fixed is the permission for any question, only for PUBLIC data.
  if (grant.bounds.length === 0) {
    return "any question this tool sends to this server, in tasks that hold only PUBLIC data";
  }
  return "the same tool, on the same account and destination, with exactly these arguments";
}

/** One standing permission (M5 T5.17): what it lets run without asking, its use, revoking it.
 * `names` gives each account and tool server by the name the person gave it. */
function GrantRow({ grant, names, onChanged }: { grant: GrantView; names: Map<string, string>; onChanged: () => void }) {
  const [revoking, setRevoking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const active = grant.revoked_at_ms === null && grant.expires_at_ms > Date.now();
  const revoke = () => {
    setProblem(null);
    call("grant_revoke", { grant_id: grant.grant_id })
      .then(() => {
        setRevoking(false);
        onChanged();
      })
      .catch((error: unknown) => setProblem(`Not revoked: ${describe(error)}`));
  };
  return (
    <section className="card" aria-label={`Standing permission ${grant.tool_id} to ${grant.destination ?? "any destination"}`}>
      <div className="model-head">
        <h4 className="grow">{`${grant.tool_id} (${grant.operation}) to ${grant.destination ?? "any destination"}`}</h4>
        <span className="small">{grantState(grant)}</span>
        {active && (
          <button type="button" className="btn btn-quiet" onClick={() => setRevoking(true)} aria-expanded={revoking}>
            Revoke…
          </button>
        )}
      </div>
      <Facts
        rows={[
          ["Runs without asking", grantReach(grant)],
          ["Account or server", grant.connection_id === null ? "any" : (names.get(grant.connection_id) ?? `${grant.connection_id} (no longer an account or a tool server)`)],
          ["Arguments", <span className="code">{boundsText(grant) || "any"}</span>],
          ["Data", `up to ${grant.data_class}`],
          ["Used", grant.uses === 0 ? "not yet" : grant.uses === 1 ? "once" : `${grant.uses} times`],
          ["Made", localTime(grant.created_at_ms)],
        ]}
      />
      {revoking && (
        <div className="stack" role="group" aria-label="Revoke the permission">
          <p className="small">The same action will ask you again each time. Delego keeps the permission in its record.</p>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => setRevoking(false)}>
              Keep it
            </button>
            <button type="button" className="btn" onClick={revoke}>
              Revoke the permission
            </button>
          </div>
        </div>
      )}
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

/**
 * Standing permissions (ux.md §4.8, M5 T5.17): made with an approval, revoked here. `refresh`
 * changes when an approval was decided on this page, which may have made one.
 */
function StandingPermissions({ refresh }: { refresh: number }) {
  const [grants, setGrants] = useState<GrantView[] | null>(null);
  const [names, setNames] = useState<Map<string, string>>(new Map());
  const [problem, setProblem] = useState<string | null>(null);
  const [reads, setReads] = useState(0);
  useEffect(() => {
    let active = true;
    // Each account and tool server by the name the person gave it.
    Promise.all([
      call<{ grants: GrantView[] }>("grant_list"),
      call<{ accounts: AccountView[] }>("account_list"),
      call<{ servers: ToolServerView[] }>("tool_server_list"),
    ])
      .then(([listing, known, servers]) => {
        if (active) {
          setNames(
            new Map([
              ...known.body.accounts.map((account): [string, string] => [account.account_id, account.name]),
              ...servers.body.servers.map((server): [string, string] => [server.server_id, `tool server ${server.name}`]),
            ]),
          );
          setGrants(listing.body.grants);
          setProblem(null);
        }
      })
      .catch((error: unknown) => active && setProblem(describe(error)));
    return () => {
      active = false;
    };
  }, [reads, refresh]);
  return (
    <section className="block" aria-labelledby="grants-title">
      <h3 id="grants-title" className="block-title">
        Standing permissions
      </h3>
      <p className="small muted">An action that runs without asking you. You make one when you approve an action ("Also allow the same action without asking"); it covers only that exact action, until it expires or you revoke it. For a public search that leaves this computer it may instead cover any question to the same server, only in tasks that hold PUBLIC data.</p>
      {problem && <p role="alert">{`The permissions could not be read: ${problem}`}</p>}
      {grants !== null && grants.length === 0 && <p className="muted">No standing permission.</p>}
      <div className="stack">
        {grants?.map((grant) => (
          <GrantRow key={grant.grant_id} grant={grant} names={names} onChanged={() => setReads((n) => n + 1)} />
        ))}
      </div>
    </section>
  );
}
