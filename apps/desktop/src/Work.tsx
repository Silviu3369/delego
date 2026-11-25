import { CornerDownRight, Plus, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { AGENTS, agentName, agentOfSkill, cap, useYourAgents, type AgentPreset } from "./presets";
import type { RunSummary } from "./core";
import { usePolled } from "./poll";
import { Glyph, PageHead, Pill } from "./ui";
import { TERMINAL, ago, eventWithKind, localTime, phaseText, stateWords, waitingText } from "./words";

// M3 T3.6b (ux.md §4.2): the Work board. Every task Core lists, in the column its status puts
// it in, with what it did last, when, and the steps so far against its limits. A filter per
// agent and a search. Core lists every unfinished run and the 20 latest finished ones.

type Column = { id: string; title: string; holds: (run: RunSummary) => boolean };

const NEEDS_YOU = ["APPROVAL", "USER_INPUT", "RECONCILIATION", "CONNECTION_REQUIRED"];

export const COLUMNS: Column[] = [
  { id: "queued", title: "Not started", holds: (run) => run.status === "QUEUED" },
  {
    id: "working",
    title: "Working",
    holds: (run) => run.status === "ACTIVE" || (run.status === "WAITING" && !NEEDS_YOU.includes(run.waiting_reason ?? "")),
  },
  { id: "needs", title: "Needs you", holds: (run) => run.status === "WAITING" && NEEDS_YOU.includes(run.waiting_reason ?? "") },
  { id: "done", title: "Done", holds: (run) => run.status === "SUCCEEDED" },
  { id: "stopped", title: "Stopped", holds: (run) => ["FAILED", "CANCELLED", "EXPIRED"].includes(run.status) },
];

/** Steps so far against the limits the run was pinned with. */
export function stepsLine(run: RunSummary): string {
  const of = (limit: number | null) => (limit === null ? "" : ` of ${limit}`);
  return `Model calls ${run.model_calls}${of(run.model_call_limit)} · Tool calls ${run.tool_calls}${of(run.tool_call_limit)}`;
}

/** What the run did last, and when, from Core's latest event. */
export function lastLine(run: RunSummary): string {
  return run.last_event_kind ? `Last: ${eventWithKind(run.last_event_kind)}, ${ago(run.last_activity_at_ms)}` : "Last: nothing yet";
}

function TaskTile({ run, runs, yours, onOpen }: { run: RunSummary; runs: RunSummary[]; yours: AgentPreset[]; onOpen: () => void }) {
  const plain = stateWords(run.status, run.waiting_reason);
  const waiting = waitingText(run.waiting_reason);
  const followed = run.follows ? runs.find((other) => other.run_id === run.follows) : undefined;
  return (
    <li className={`tile tone-${plain.tone}`}>
      <button type="button" className="tile-open" onClick={onOpen} aria-label={`Open the task ${run.goal}`}>
        <span className="tile-top">
          <span className="tile-agent">{cap(agentName(run.skill_id, yours))}</span>
          <Pill tone={plain.tone}>{plain.words}</Pill>
        </span>
        <span className="tile-goal">{run.goal}</span>
        {run.follows && (
          <span className="small muted row">
            <Glyph icon={CornerDownRight} size={13} />
            {followed ? `Follow-up of "${followed.goal}"` : "Follow-up of an earlier task"}
          </span>
        )}
        {waiting && <span className="small">{waiting}</span>}
        <span className="small muted">{TERMINAL.includes(run.status) ? stepsLine(run) : `${phaseText(run.phase)} · ${stepsLine(run)}`}</span>
        <span className="small muted" title={run.last_activity_at_ms ? localTime(run.last_activity_at_ms) : undefined}>
          {lastLine(run)}
        </span>
      </button>
    </li>
  );
}

export function WorkBoard({ onOpenRun, onAssign }: { onOpenRun: (runId: string) => void; onAssign: () => void }) {
  const listed = usePolled<{ runs: RunSummary[] }>("run_list");
  const [agent, setAgent] = useState<string>("all");
  const [query, setQuery] = useState("");
  const yours = useYourAgents().agents;
  const runs = useMemo(() => listed.value?.runs ?? [], [listed.value]);
  const shown = useMemo(() => {
    const words = query.trim().toLowerCase();
    return runs.filter((run) => {
      const ofAgent = agent === "all" || agentOfSkill(run.skill_id, yours)?.id === agent || (agent === "none" && !agentOfSkill(run.skill_id, yours));
      return ofAgent && (!words || run.goal.toLowerCase().includes(words) || run.run_id.includes(words));
    });
  }, [runs, agent, query, yours]);

  return (
    <section className="page page-wide" aria-labelledby="work-title">
      <PageHead id="work-title" title="Work" lead="Every task given to an agent, by where it stands. Open a task for its conversation, steps and record.">
        <button type="button" className="btn btn-primary" onClick={onAssign}>
          <Glyph icon={Plus} />
          Assign work
        </button>
      </PageHead>
      <div className="board-tools">
        <div className="chips" role="group" aria-label="Filter by agent">
          {[{ id: "all", name: "All agents" }, ...AGENTS.filter((a) => !a.planned), ...yours, { id: "none", name: "No agent" }].map((option) => (
            <button key={option.id} type="button" className="chip" aria-pressed={agent === option.id} onClick={() => setAgent(option.id)}>
              {option.name}
            </button>
          ))}
        </div>
        <label className="board-search">
          <Glyph icon={Search} size={15} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search tasks" aria-label="Search tasks" />
        </label>
      </div>
      {listed.problem && <p role="alert">{`The tasks could not be read: ${listed.problem}`}</p>}
      {listed.value === null && !listed.problem && <p className="muted">Reading the tasks…</p>}
      <div className="board">
        {COLUMNS.map((column) => {
          const items = shown.filter(column.holds);
          return (
            <section key={column.id} className={`column column-${column.id}`} aria-labelledby={`col-${column.id}`}>
              <h3 id={`col-${column.id}`} className="block-title">
                {column.title}
                <span className="count">{items.length}</span>
              </h3>
              {items.length === 0 ? (
                <p className="small muted">None.</p>
              ) : (
                <ul className="tiles">
                  {items.map((run) => (
                    <TaskTile yours={yours} key={run.run_id} run={run} runs={runs} onOpen={() => onOpenRun(run.run_id)} />
                  ))}
                </ul>
              )}
            </section>
          );
        })}
      </div>
      <p className="small muted">Core lists every unfinished task and the 20 latest finished ones.</p>
    </section>
  );
}
