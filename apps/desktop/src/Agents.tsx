import { ArrowLeft, MessageSquare, Pin, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { AGENTS, HANDOVER_NOTE, agentById, agentState, presetConfig, useCoreAgents, useYourAgents, type AgentPreset } from "./presets";
import { AgentStudio } from "./Studio";
import { Authority } from "./Brief";
import { ToolsCatalogue } from "./Connections";
import { SkillsList } from "./Skills";
import { call, type RunSummary, type TaskBriefed } from "./core";
import { usePolled } from "./poll";
import { Facts, Glyph, PageHead, Pill } from "./ui";
import { useWatchlist } from "./Watchlist";
import { lastLine, stepsLine } from "./Work";
import { TERMINAL, describe, effectText, plural, stateWords } from "./words";

// M3 T3.6b (ux.md §4.1, §4.4): the agents, as presets of the app, and an agent's page: what it
// is doing now, what it may do (derived by Core, task.brief), its work, its configuration, its
// record, and Talk to {agent}, which starts a new conversation through Assign work.

export function AgentTile({
  agent,
  runs,
  onOpen,
  onAssign,
}: {
  agent: AgentPreset;
  runs: RunSummary[];
  onOpen: () => void;
  onAssign: () => void;
}) {
  const state = agentState(agent, runs);
  const current = state.waiting[0] ?? state.live[0];
  return (
    <article className={`agent-tile tone-${state.tone}`} aria-label={`Agent ${agent.name}`}>
      <div className="agent-tile-top">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={agent.icon} size={18} />
        </span>
        <span className="grow">
          <h4>{agent.name}</h4>
          <span className="small muted">{agent.role}</span>
        </span>
        <Pill tone={state.tone}>{state.words}</Pill>
      </div>
      <p className="small">{current ? `Now: ${current.goal}` : agent.planned ? agent.purpose : "No task now."}</p>
      {!agent.planned && state.live.length > 0 && <p className="small muted">{`${plural(state.live.length, "task", "tasks")} in progress`}</p>}
      <div className="row">
        <button type="button" className="btn btn-quiet" onClick={onOpen} aria-label={`Open the agent ${agent.name}`}>
          Open
        </button>
        {!agent.planned && !agent.handover && (
          <button type="button" className="btn" onClick={onAssign} aria-label={`Assign work to ${agent.name}`}>
            Assign
          </button>
        )}
      </div>
    </article>
  );
}

export function AgentsPlace({
  onOpenAgent,
  onAssign,
  onOpenRun,
}: {
  onOpenAgent: (id: string) => void;
  onAssign: (agentId?: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  const listed = usePolled<{ runs: RunSummary[] }>("run_list");
  const runs = listed.value?.runs ?? [];
  const yours = useYourAgents();
  const [tab, setTab] = useState<"agents" | "skills" | "studio">("agents");
  return (
    <section className="page" aria-labelledby="agents-title">
      <PageHead
        id="agents-title"
        title="Agents"
        lead="Each agent is a skill, a model you choose per task, its limits and what it reads. What it may do comes from its skill's tools and your rules, as Core decides it."
      />
      <div className="tabs" role="tablist" aria-label="Agents">
        {(
          [
            ["agents", "Agents"],
            ["skills", "Skills"],
            ["studio", "Agent Studio"],
          ] as const
        ).map(([name, label]) => (
          <button key={name} type="button" role="tab" aria-selected={tab === name} className="tab" onClick={() => setTab(name)}>
            {label}
          </button>
        ))}
      </div>
      {tab === "skills" && <SkillsList />}
      {tab === "studio" && <AgentStudio onOpenRun={onOpenRun} onAssign={(agentId) => onAssign(agentId)} />}
      {tab === "agents" && listed.problem && <p role="alert">{`The tasks could not be read: ${listed.problem}`}</p>}
      {tab === "agents" && (
      <div className="agent-grid">
        {[...AGENTS, ...yours.agents].map((agent) => (
          <AgentTile key={agent.id} agent={agent} runs={runs} onOpen={() => onOpenAgent(agent.id)} onAssign={() => onAssign(agent.id)} />
        ))}
        <article className="agent-tile agent-new" aria-label="Build a new agent">
          <div className="agent-tile-top">
            <span className="agent-icon" aria-hidden="true">
              <Glyph icon={Plus} size={18} />
            </span>
            <span className="grow">
              <h4>Build a new agent</h4>
              <span className="small muted">Agent Studio: write a skill, try it, enable it, then make an agent with it</span>
            </span>
            <button type="button" className="btn" onClick={() => setTab("studio")}>
              Open Agent Studio
            </button>
          </div>
        </article>
      </div>
      )}
      {tab === "agents" && <p className="small muted">Each agent is defined in Core, versioned like a skill; its authority is derived from its skill's tools, never typed in.</p>}
    </section>
  );
}

type Tab = "overview" | "work" | "tools" | "configuration" | "record";

/** What the agent may do, as Core derives it for a task with internal data and no model yet. */
function useAuthority(agent: AgentPreset) {
  const [brief, setBrief] = useState<TaskBriefed | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (agent.planned) {
      return;
    }
    let active = true;
    call<TaskBriefed>("task_brief", {
      goal: agent.purpose,
      acceptance: {},
      config: presetConfig(agent, null, "INTERNAL", true, agent.budgets),
    })
      .then((answer) => active && setBrief(answer.body))
      .catch((error: unknown) => active && setProblem(describe(error)));
    return () => {
      active = false;
    };
  }, [agent]);
  return { brief, problem };
}

export function AgentPage({
  agentId,
  onBack,
  onOpenRun,
  onTalk,
}: {
  agentId: string;
  onBack: () => void;
  onOpenRun: (runId: string) => void;
  onTalk: (agentId: string, message: string) => void;
}) {
  const yours = useYourAgents();
  const agent = agentById(agentId, yours.agents) ?? AGENTS[0];
  const core = useCoreAgents();
  const defined = agent.coreId ? (core.byId.get(agent.coreId) ?? null) : null;
  const listed = usePolled<{ runs: RunSummary[] }>("run_list");
  const runs = (listed.value?.runs ?? []).filter((run) => run.skill_id === agent.skill && agent.skill !== null);
  const state = agentState(agent, listed.value?.runs ?? []);
  const authority = useAuthority(agent);
  const [tab, setTab] = useState<Tab>("overview");
  const [message, setMessage] = useState("");
  const watch = useWatchlist();
  const pinned = watch.has({ kind: "agent", id: agent.id });
  const finished = runs.filter((run) => TERMINAL.includes(run.status));

  return (
    <section className="page" aria-labelledby="agent-title">
      <button type="button" className="link back" onClick={onBack}>
        <Glyph icon={ArrowLeft} size={14} />
        Back to Agents
      </button>
      <PageHead id="agent-title" title={agent.name} lead={`${agent.role}. ${agent.purpose}`}>
        <Pill tone={state.tone}>{state.words}</Pill>
        <button type="button" className="btn btn-quiet" aria-pressed={pinned} onClick={() => watch.toggle({ kind: "agent", id: agent.id })}>
          <Glyph icon={Pin} size={14} />
          {pinned ? "Pinned" : "Pin to watchlist"}
        </button>
      </PageHead>

      {agent.handover && <p className="muted">{HANDOVER_NOTE}</p>}
      {!agent.planned && !agent.handover && (
        <section className="card talk" aria-labelledby="talk-title">
          <h3 id="talk-title" className="block-title">
            <Glyph icon={MessageSquare} size={14} />
            {`Talk to ${agent.name}`}
          </h3>
          <form
            className="talk-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (message.trim()) {
                onTalk(agent.id, message.trim());
              }
            }}
          >
            <textarea
              value={message}
              onChange={(e) => setMessage(e.target.value)}
              rows={2}
              maxLength={8000}
              placeholder={agent.starters[0] ?? "What should it do?"}
              aria-label={`Message to ${agent.name}`}
            />
            <button type="submit" className="btn btn-primary" disabled={message.trim() === ""}>
              Prepare the brief
            </button>
          </form>
          <p className="small muted">Your message starts a new conversation: Delego prepares a brief from it, and nothing runs before you start it.</p>
        </section>
      )}

      <div className="tabs" role="tablist" aria-label="Agent">
        {(["overview", "work", "tools", "configuration", "record"] as Tab[]).map((name) => (
          <button key={name} type="button" role="tab" aria-selected={tab === name} className="tab" onClick={() => setTab(name)}>
            {name[0].toUpperCase() + name.slice(1)}
          </button>
        ))}
      </div>

      {tab === "overview" && (
        <div className="stack">
          <section className="card">
            <h3 className="block-title">Now</h3>
            {state.live.length === 0 && <p className="muted">{agent.planned ? `Arrives with ${agent.planned}.` : "No task in progress."}</p>}
            {state.live.map((run) => (
              <button key={run.run_id} type="button" className="row-button" onClick={() => onOpenRun(run.run_id)}>
                <span className="grow">{run.goal}</span>
                <span className="small muted">{stateWords(run.status, run.waiting_reason).words}</span>
              </button>
            ))}
          </section>
          <section className="card">
            <h3 className="block-title">What it may do</h3>
            {agent.planned && <p className="muted">Its authority is derived when its skill exists.</p>}
            {authority.problem && <p role="alert">{`Core could not derive it: ${authority.problem}`}</p>}
            {authority.brief && (
              <>
                <p className="small muted">As Core derives it from the skill's tools and your rules, for a task with internal data.</p>
                <Authority tools={authority.brief.tools} asksUser={authority.brief.asks_user} />
              </>
            )}
          </section>
        </div>
      )}

      {tab === "work" && (
        <section className="card">
          <h3 className="block-title">Its tasks</h3>
          {runs.length === 0 && <p className="muted">No task yet.</p>}
          {runs.map((run) => (
            <button key={run.run_id} type="button" className="row-button" onClick={() => onOpenRun(run.run_id)}>
              <span className="grow">
                {run.goal}
                <span className="small muted block">{`${stepsLine(run)} · ${lastLine(run)}`}</span>
              </span>
              <Pill tone={stateWords(run.status, run.waiting_reason).tone}>{stateWords(run.status, run.waiting_reason).words}</Pill>
            </button>
          ))}
        </section>
      )}

      {tab === "configuration" && (
        <section className="card">
          <h3 className="block-title">{defined ? `Configuration (in Core, version ${defined.version})` : "Configuration"}</h3>
          <Facts
            rows={[
              ["Skill", defined?.skill_id ?? agent.skill ?? `none yet (${agent.planned})`],
              ["Tools", defined ? defined.tools.map((tool) => `${tool.tool_id} (${tool.class}${tool.egress ? ", sends data off this computer" : ""})`).join(", ") : "—"],
              ["Model", defined?.model ? `${defined.model.model_id} on ${defined.model.provider_id}, unless a task chooses another` : "chosen for each task among the models enabled in Core"],
              ["Most it may do", effectText(defined?.max_class ?? agent.maxClass)],
              ["Reads", agent.reads],
              ["Hands back", agent.output],
              [
                "Starting limits",
                (() => {
                  const limits = defined?.limits ?? agent.budgets;
                  return `${limits.model_calls} model calls, ${limits.tool_calls} tool calls, ${limits.total_tokens.toLocaleString()} tokens; within the skill's`;
                })(),
              ],
            ]}
          />
          <p className="small muted">Changing an agent arrives with Agent Studio; each change will be a new version, and a task keeps the version it started with.</p>
        </section>
      )}

      {tab === "tools" && (
        <section className="card">
          <h3 className="block-title">Its tools</h3>
          {agent.skill ? (
            <>
              <p className="small muted">{`The tools its skill (${agent.skill}) requests, with what each may do and how often it was called, allowed, asked about or refused.`}</p>
              <ToolsCatalogue only={agent.skill} />
            </>
          ) : (
            <p className="muted">{`Its tools arrive with its skill (${agent.planned}).`}</p>
          )}
        </section>
      )}

      {tab === "record" && (
        <section className="card">
          <h3 className="block-title">Record</h3>
          <Facts
            rows={[
              ["Done", plural(finished.filter((r) => r.status === "SUCCEEDED").length, "task", "tasks")],
              ["Stopped", plural(finished.filter((r) => r.status === "FAILED" || r.status === "EXPIRED").length, "task", "tasks")],
              ["Cancelled", plural(finished.filter((r) => r.status === "CANCELLED").length, "task", "tasks")],
            ]}
          />
          <p className="small muted">Among the 20 latest finished tasks Core lists; a full record arrives with Activity.</p>
        </section>
      )}
    </section>
  );
}
