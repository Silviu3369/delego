import { ArrowLeft, Inbox, Sparkles } from "lucide-react";
import { useEffect, useMemo, useState, type ChangeEvent } from "react";
import { AGENTS, HANDOVER_NOTE, agentById, coreAgentText, presetConfig, useCoreAgents, useYourAgents, type AgentPreset } from "./presets";
import { BriefCard } from "./Brief";
import { call, type DocumentView, type ProviderView, type Task, type TaskBriefed } from "./core";
import { INBOX_NOTE, useInboxAdd } from "./Library";
import { usePolled } from "./poll";
import { Glyph, PageHead, Planned } from "./ui";
import { dataClassText, describe, localitiesText } from "./words";

// M3 T3.6b (ux.md §4.2): Assign work. The person picks an agent, writes the objective (with
// starting points), picks a model enabled in Core, the data class and the limits; "Prepare the
// brief" asks Core what it would make of the task (task.brief) and nothing runs before Start.

type Choice = { provider: string; model: string; locality: string | null };

/** The models Core has enabled, of enabled providers. */
export function useModels(): { models: Choice[]; problem: string | null; loaded: boolean } {
  const [models, setModels] = useState<Choice[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    let active = true;
    call<{ providers: ProviderView[] }>("provider_list")
      .then((answer) => {
        if (!active) {
          return;
        }
        const enabled = answer.body.providers
          .filter((provider) => provider.enabled)
          .flatMap((provider) =>
            provider.models
              .filter((model) => model.enabled)
              .map((model) => ({ provider: provider.provider_id, model: model.model_id, locality: provider.locality })),
          );
        setModels(enabled);
        setLoaded(true);
      })
      .catch((error: unknown) => {
        if (active) {
          setProblem(describe(error));
          setLoaded(true);
        }
      });
    return () => {
      active = false;
    };
  }, []);
  return { models, problem, loaded };
}

/** Prepare the brief, then Start: the flow every new task goes through. */
export function useBriefFlow(onStarted: (runId: string) => void) {
  const [brief, setBrief] = useState<{ task: Task; briefed: TaskBriefed } | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const prepare = (task: Task) => {
    setBusy(true);
    setProblem(null);
    call<TaskBriefed>("task_brief", task)
      .then((answer) => setBrief({ task, briefed: answer.body }))
      .catch((error: unknown) => setProblem(`Core would not accept this task: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const start = () => {
    if (!brief) {
      return;
    }
    setBusy(true);
    setProblem(null);
    call<{ run_id: string }>("task_submit", brief.task)
      .then((answer) => onStarted(answer.body.run_id))
      .catch((error: unknown) => setProblem(`Not started: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return { brief, busy, problem, prepare, start, change: () => setBrief(null) };
}

const CLASSES = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];

function AgentPicker({ value, onPick, yours }: { value: AgentPreset; onPick: (agent: AgentPreset) => void; yours: AgentPreset[] }) {
  return (
    <div className="agent-pick" role="radiogroup" aria-label="Agent">
      {[...AGENTS, ...yours].map((agent) => (
        <button
          key={agent.id}
          type="button"
          role="radio"
          aria-checked={agent.id === value.id}
          className="agent-option"
          disabled={agent.planned !== null || agent.handover}
          onClick={() => onPick(agent)}
        >
          <span className="agent-icon" aria-hidden="true">
            <Glyph icon={agent.icon} size={18} />
          </span>
          <span className="grow">
            <strong>{agent.name}</strong>
            <span className="small muted block">{agent.role}</span>
          </span>
          {agent.planned && <Planned when={agent.planned} />}
          {agent.handover && <span className="small muted">from a report</span>}
        </button>
      ))}
    </div>
  );
}

export function AssignWork({
  agentId,
  goal: message,
  onOpenRun,
  onBack,
}: {
  agentId?: string;
  goal?: string;
  onOpenRun: (runId: string) => void;
  onBack: () => void;
}) {
  const yours = useYourAgents();
  const first = agentById(agentId) ?? AGENTS[0];
  const [agent, setAgent] = useState<AgentPreset>(first.planned || first.handover ? AGENTS[0] : first);
  // M5 T5.13: an agent the person made is known once Core's list is read.
  const [picked, setPicked] = useState(false);
  useEffect(() => {
    const mine = agentId ? yours.agents.find((candidate) => candidate.id === agentId) : undefined;
    if (!picked && mine) {
      setPicked(true);
      setAgent(mine);
      setBudgets(mine.budgets);
    }
  }, [agentId, yours.agents, picked]);
  const [goal, setGoal] = useState(message ?? "");
  const [modelKey, setModelKey] = useState("");
  const [dataClass, setDataClass] = useState("INTERNAL");
  const [askUser, setAskUser] = useState(true);
  const [budgets, setBudgets] = useState(agent.budgets);
  const { models, problem: modelProblem, loaded } = useModels();
  const flow = useBriefFlow(onOpenRun);
  const documents = usePolled<{ documents: DocumentView[] }>("document_list");
  // M5 T5.3: the agent's definition in Core: its limits to start from, its default model.
  const core = useCoreAgents();
  const defined = agent.coreId ? (core.byId.get(agent.coreId) ?? null) : null;
  const [fromCore, setFromCore] = useState<string | null>(null);
  useEffect(() => {
    if (defined && fromCore !== `${defined.agent_id}@${defined.version}`) {
      setFromCore(`${defined.agent_id}@${defined.version}`);
      setBudgets(defined.limits);
      if (defined.model) {
        const key = `${defined.model.provider_id}/${defined.model.model_id}`;
        if (models.some((m) => `${m.provider}/${m.model}` === key)) {
          setModelKey(key);
        }
      }
    }
  }, [defined, fromCore, models]);
  const inbox = useInboxAdd();
  // Those a task may read: not one removed from its source (M9 T9.9).
  const documentCount = documents.value?.documents.filter((doc) => !doc.removed).length ?? null;

  useEffect(() => {
    if (!modelKey && models.length > 0) {
      setModelKey(`${models[0].provider}/${models[0].model}`);
    }
  }, [models, modelKey]);

  const choice = useMemo(() => models.find((m) => `${m.provider}/${m.model}` === modelKey) ?? null, [models, modelKey]);

  const prepare = () => {
    const config = presetConfig(agent, choice ? { provider: choice.provider, model: choice.model } : null, dataClass, askUser, budgets);
    flow.prepare({ goal, acceptance: {}, config });
  };

  const setLimit = (name: keyof AgentPreset["budgets"]) => (event: ChangeEvent<HTMLInputElement>) => {
    const value = Number.parseInt(event.target.value, 10);
    setBudgets((current) => ({ ...current, [name]: Number.isFinite(value) && value > 0 ? value : current[name] }));
  };

  return (
    <section className="page" aria-labelledby="assign-title">
      <button type="button" className="link back" onClick={onBack}>
        <Glyph icon={ArrowLeft} size={14} />
        Back
      </button>
      <PageHead
        id="assign-title"
        title="Assign work"
        lead="Say what you need. Delego prepares a brief with what the agent may do, where your data may go and when the work is done; nothing runs before you start it."
      />

      {flow.brief ? (
        <BriefCard
          brief={flow.brief.briefed}
          actions={
            <>
              <button type="button" className="btn btn-quiet" onClick={flow.change} disabled={flow.busy}>
                Change
              </button>
              <button type="button" className="btn btn-quiet" onClick={onBack} disabled={flow.busy}>
                Discard
              </button>
              <button type="button" className="btn btn-primary" onClick={flow.start} disabled={flow.busy}>
                Start
              </button>
            </>
          }
        />
      ) : (
        <form
          className="assign-form"
          onSubmit={(event) => {
            event.preventDefault();
            prepare();
          }}
        >
          <fieldset className="card">
            <legend className="block-title">Agent</legend>
            <AgentPicker
              value={agent}
              yours={yours.agents}
              onPick={(next) => {
                setAgent(next);
                setBudgets(next.budgets);
              }}
            />
            <p className="small muted">{defined ? `${defined.purpose} ${coreAgentText(defined)}` : agent.purpose}</p>
            {core.loaded && agent.coreId && !defined && <p role="alert">{`${agent.name} is not defined in Core (retired?); it cannot be given work.`}</p>}
            <p className="small muted">{HANDOVER_NOTE}</p>
          </fieldset>

          <fieldset className="card">
            <legend className="block-title">Objective</legend>
            <label className="field">
              <span>What should {agent.name} do?</span>
              <textarea value={goal} onChange={(e) => setGoal(e.target.value)} rows={3} maxLength={8000} required aria-label="Objective" />
            </label>
            {agent.starters.length > 0 && (
              <div className="starters" aria-label="Starting points">
                <Glyph icon={Sparkles} size={14} />
                {agent.starters.map((starter) => (
                  <button key={starter} type="button" className="chip" onClick={() => setGoal(starter)}>
                    {starter}
                  </button>
                ))}
              </div>
            )}
          </fieldset>

          <div className="assign-cols">
            <fieldset className="card">
              <legend className="block-title">Inputs and output</legend>
              <p className="row">
                <Glyph icon={Inbox} />
                <span className="grow">{agent.reads}</span>
              </p>
              {documentCount !== null && (
                <p className="small muted">
                  {`${documentCount === 0 ? "No document" : documentCount === 1 ? "1 document" : `${documentCount} documents`} in the workspace. Documents are added in the Library, with the class you choose.`}
                </p>
              )}
              <div className="row">
                <button type="button" className="btn" onClick={inbox.add} disabled={inbox.busy}>
                  Add to the inbox…
                </button>
              </div>
              <p className="small muted">{INBOX_NOTE}</p>
              {inbox.outcome && (
                <p className="small" role="status">
                  {inbox.outcome}
                </p>
              )}
              {inbox.name && !goal.includes(inbox.name) && (
                <button
                  type="button"
                  className="chip"
                  onClick={() => setGoal((current) => `${current.trim()}${current.trim() ? " " : ""}Read the inbox file ${inbox.name}.`)}
                >
                  {`Name ${inbox.name} in the objective`}
                </button>
              )}
              <p>{`Expected output: ${agent.output}`}</p>
            </fieldset>

            <fieldset className="card">
              <legend className="block-title">Model and data</legend>
              <label className="field">
                <span>Model</span>
                <select value={modelKey} onChange={(e) => setModelKey(e.target.value)} aria-label="Model">
                  {models.map((m) => (
                    <option key={`${m.provider}/${m.model}`} value={`${m.provider}/${m.model}`}>
                      {`${m.model}, from ${m.provider}${m.locality ? ` (${localitiesText([m.locality])})` : ""}`}
                    </option>
                  ))}
                  <option value="">No model</option>
                </select>
              </label>
              {loaded && models.length === 0 && (
                <p className="small muted">{modelProblem ? `The models could not be read: ${modelProblem}` : "No model is enabled yet. Models get their screen in Connections (T3.7)."}</p>
              )}
              <label className="field">
                <span>The most sensitive data it reads</span>
                <select value={dataClass} onChange={(e) => setDataClass(e.target.value)} aria-label="Data class">
                  {CLASSES.map((cls) => (
                    <option key={cls} value={cls}>
                      {`${cls[0]}${cls.slice(1).toLowerCase()} (${cls})`}
                    </option>
                  ))}
                </select>
              </label>
              <p className="small muted">{dataClassText(dataClass)}</p>
              <label className="check">
                <input type="checkbox" checked={askUser} onChange={(e) => setAskUser(e.target.checked)} />
                <span>{`${agent.name} may ask me questions while it works`}</span>
              </label>
            </fieldset>

            <fieldset className="card">
              <legend className="block-title">Limits</legend>
              <div className="limits">
                <label className="field">
                  <span>Model calls</span>
                  <input type="number" min={1} value={budgets.model_calls} onChange={setLimit("model_calls")} />
                </label>
                <label className="field">
                  <span>Tool calls</span>
                  <input type="number" min={1} value={budgets.tool_calls} onChange={setLimit("tool_calls")} />
                </label>
                <label className="field">
                  <span>Tokens</span>
                  <input type="number" min={1} value={budgets.total_tokens} onChange={setLimit("total_tokens")} />
                </label>
              </div>
              <p className="small muted">The skill caps each limit; the brief shows the limits Core will apply.</p>
            </fieldset>
          </div>

          <div className="row form-foot">
            <button type="submit" className="btn btn-primary" disabled={flow.busy || goal.trim() === ""}>
              Prepare the brief
            </button>
          </div>
        </form>
      )}
      {flow.problem && <p role="alert">{flow.problem}</p>}
    </section>
  );
}
