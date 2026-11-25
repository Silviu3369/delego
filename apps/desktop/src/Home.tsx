import { CircleCheck, CircleQuestionMark, FileText, KeyRound, Wrench } from "lucide-react";
import { AGENTS, agentName, cap, useYourAgents, type AgentPreset } from "./presets";
import { AgentTile } from "./Agents";
import type { ApprovalView, ArtifactSummary, RunSummary, ToolServerView } from "./core";
import { changedTools } from "./ToolServers";
import { ApprovalRow } from "./Approvals";
import { QuestionCard } from "./Conversation";
import { usePolled } from "./poll";
import { DelegoCard, Glyph, PageHead, Pill } from "./ui";
import { connectionText, useRun } from "./useRun";
import { lastLine, stepsLine } from "./Work";
import { TERMINAL, eventWithKind, localTime, stateWords, statusText, waitingText } from "./words";

// M3 T3.6, T3.6a, T3.6b: the Control room (ux.md §4.1). What needs the person (approvals,
// questions from agents, unknown outcomes, runs waiting for an account, tools changed since the
// person reviewed them: M5 T5.12) always first, then the agents, the work in progress
// with what each did last, what finished recently, the latest outputs and the engine. All read
// from Core, nothing kept between openings.

function RunCard({ summary, yours, onOpen }: { summary: RunSummary; yours: AgentPreset[]; onOpen: () => void }) {
  const run = useRun(summary.run_id);
  const status = run.state ?? summary;
  const waiting = waitingText(status.waiting_reason);
  const last = run.events.length > 0 ? run.events[run.events.length - 1] : null;
  const plain = stateWords(status.status, status.waiting_reason);
  return (
    <article className={`run-card tone-${plain.tone}`} aria-label={`Run ${summary.run_id}`}>
      <div className="run-card-top">
        <h4>{summary.goal}</h4>
        <Pill tone={plain.tone}>{plain.words}</Pill>
      </div>
      {waiting && <p className={status.waiting_reason === "RECONCILIATION" ? "warning" : "muted"}>{waiting}</p>}
      {/* One text per line, so a screen reader (and the Q12 test) reads each as a whole. */}
      <div className="run-facts">
        <p>{`Run ${summary.run_id}`}</p>
        <p>{`Status: ${statusText(status.status, status.waiting_reason)}`}</p>
        <p>{`Events: ${run.events.length}`}</p>
        <p>{`Last event: ${last ? eventWithKind(last.kind) : "none yet"}`}</p>
        <p>{`Pending approvals: ${run.approvals.length}`}</p>
        <p>{`Live updates: ${connectionText(run.connection)}`}</p>
      </div>
      <p className="small muted">{`${cap(agentName(summary.skill_id, yours))} · ${stepsLine(summary)} · ${lastLine(summary)}`}</p>
      <button type="button" className="btn" onClick={onOpen} aria-label={`Open run ${summary.goal}`}>
        Open
      </button>
    </article>
  );
}

export function Home({
  version,
  onOpenRun,
  onOpenAgent,
  onAssign,
  onOpenPermissions,
  onOpenToolServers,
}: {
  version: string;
  onOpenRun: (runId: string) => void;
  onOpenAgent: (agentId: string) => void;
  onAssign: (agentId?: string) => void;
  onOpenPermissions: () => void;
  onOpenToolServers: () => void;
}) {
  const runs = usePolled<{ runs: RunSummary[] }>("run_list");
  const yours = useYourAgents();
  const approvals = usePolled<{ approvals: ApprovalView[] }>("approval_list");
  const reports = usePolled<{ artifacts: ArtifactSummary[] }>("artifact_list");
  const servers = usePolled<{ servers: ToolServerView[] }>("tool_server_list");
  const changed = (servers.value?.servers ?? []).map((server) => ({ server, tools: changedTools(server) })).filter((entry) => entry.tools.length > 0);
  const pending = approvals.value?.approvals ?? [];
  const all = runs.value?.runs ?? [];
  const unknown = all.filter((r) => r.waiting_reason === "RECONCILIATION");
  const questions = all.filter((r) => r.waiting_reason === "USER_INPUT");
  const accounts = all.filter((r) => r.waiting_reason === "CONNECTION_REQUIRED");
  const live = all.filter((r) => !TERMINAL.includes(r.status));
  const finished = all.filter((r) => TERMINAL.includes(r.status));
  const needs = pending.length + unknown.length + questions.length + accounts.length + changed.length;

  return (
    <section className="page" aria-labelledby="control-title">
      <PageHead id="control-title" title="Control room" lead={`${new Date().toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })} · Personal workspace`}>
        <span className="sys-chip">
          <span className="dot dot-ok" aria-hidden="true" />
          {`Engine ${version}`}
        </span>
      </PageHead>

      <section className={needs ? "needs" : "needs needs-calm"} aria-labelledby="needs-title">
        <h3 id="needs-title" className="block-title">
          Needs you
          {needs > 0 && <span className="count">{needs}</span>}
        </h3>
        {approvals.problem && <p role="alert">{`The approvals could not be read: ${approvals.problem}`}</p>}
        {needs === 0 && (
          <p className="calm-line">
            <Glyph icon={CircleCheck} />
            Nothing needs you now.
          </p>
        )}
        <div className="stack">
          {pending.map((approval) => (
            <ApprovalRow
              key={approval.approval_id}
              approval={approval}
              onOpenRun={onOpenRun}
              onDecided={() => {
                approvals.reload();
                runs.reload();
              }}
            />
          ))}
          {pending.length > 0 && (
            <button type="button" className="link" onClick={onOpenPermissions}>
              Every approval, in detail
            </button>
          )}
          {questions.map((run) => (
            <QuestionCard
              key={run.run_id}
              runId={run.run_id}
              goal={run.goal}
              agent={agentName(run.skill_id, yours.agents)}
              onOpenRun={onOpenRun}
              onAnswered={runs.reload}
            />
          ))}
          {unknown.map((run) => (
            <DelegoCard key={run.run_id} label="Outcome unknown" icon={CircleQuestionMark} tone="warn"
              actions={
                <button type="button" className="btn" onClick={() => onOpenRun(run.run_id)}>
                  Open its run
                </button>
              }
            >
              <p className="warning">{`Unknown outcome in "${run.goal}": Delego is checking what really happened.`}</p>
            </DelegoCard>
          ))}
          {accounts.map((run) => (
            <DelegoCard key={run.run_id} label="Waiting for an account" icon={KeyRound} tone="auth"
              actions={
                <button type="button" className="btn" onClick={() => onOpenRun(run.run_id)}>
                  Open its run
                </button>
              }
            >
              <p>{`"${run.goal}" waits for an account: enter a new token for it in Connections, Accounts. Nothing was sent.`}</p>
            </DelegoCard>
          ))}
          {changed.map(({ server, tools }) => (
            <DelegoCard key={server.server_id} label="A tool changed" icon={Wrench} tone="auth"
              actions={
                <button type="button" className="btn" onClick={onOpenToolServers}>
                  Open Tool servers
                </button>
              }
            >
              <p>{`${server.name} changed ${tools.length === 1 ? `the tool ${tools[0].name}` : `${tools.length} tools`} since you reviewed ${tools.length === 1 ? "it" : "them"}: agents cannot use ${tools.length === 1 ? "it" : "them"} until you look again.`}</p>
            </DelegoCard>
          ))}
        </div>
      </section>

      <section className="block" aria-labelledby="agents-title">
        <h3 id="agents-title" className="block-title">
          Agents
        </h3>
        <div className="agent-grid">
          {[...AGENTS, ...yours.agents].map((agent) => (
            <AgentTile key={agent.id} agent={agent} runs={all} onOpen={() => onOpenAgent(agent.id)} onAssign={() => onAssign(agent.id)} />
          ))}
        </div>
      </section>

      <section className="block" aria-labelledby="runs-title">
        <h3 id="runs-title" className="block-title">
          Work in progress
          {live.length > 0 && <span className="count">{live.length}</span>}
        </h3>
        {runs.problem && <p role="alert">{`The runs could not be read: ${runs.problem}`}</p>}
        {runs.value === null && !runs.problem && <p className="muted">Reading the runs…</p>}
        {runs.value !== null && live.length === 0 && <p className="muted">No run is working now.</p>}
        <div className="run-grid">
          {live.map((run) => (
            <RunCard key={run.run_id} summary={run} yours={yours.agents} onOpen={() => onOpenRun(run.run_id)} />
          ))}
        </div>
      </section>

      {finished.length > 0 && (
        <section className="block" aria-labelledby="finished-title">
          <h3 id="finished-title" className="block-title">
            Recently finished
          </h3>
          <div className="run-grid">
            {finished.map((run) => (
              <RunCard key={run.run_id} summary={run} yours={yours.agents} onOpen={() => onOpenRun(run.run_id)} />
            ))}
          </div>
        </section>
      )}

      <section className="block" aria-labelledby="reports-title">
        <h3 id="reports-title" className="block-title">
          Latest outputs
        </h3>
        {reports.value !== null && reports.value.artifacts.length === 0 && <p className="muted">No outputs yet.</p>}
        <ul className="rows">
          {reports.value?.artifacts.slice(0, 5).map((artifact) => (
            <li key={artifact.artifact_id} className="row-item">
              <Glyph icon={FileText} />
              <span className="grow">{`${artifact.path} (version ${artifact.version}, ${localTime(artifact.created_at_ms)})`}</span>
              {artifact.run_id && (
                <button
                  type="button"
                  className="btn btn-quiet"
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

      <section className="block" aria-labelledby="engine-title">
        <h3 id="engine-title" className="block-title">
          Engine
        </h3>
        <p>{`Delego engine ${version}, connected.`}</p>
      </section>
    </section>
  );
}
