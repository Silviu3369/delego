import { CalendarClock } from "lucide-react";
import { useState } from "react";
import { useModels } from "./Assign";
import { call, type CoreAgent, type FiringView, type RoutineView, type SourceShown, type SourceView } from "./core";
import { PlansPart } from "./Plans";
import { usePolled } from "./poll";
import { placeWords, sourceWaits } from "./Sources";
import { Facts, Glyph, PageHead, Pill, type Tone } from "./ui";
import { dataClassText, describe, effectText, localitiesText } from "./words";

// M5 T5.10 (ux.md §4.5): Workflows. A routine is an agent's task on a schedule (ADR-019): each
// firing creates an ordinary task. Each routine is shown with what it may do (its agent's tools
// and their classes), when it fires next, what it does when the PC was off or asleep (said
// plainly) and what each firing created. Enabling one lets tasks run with no one watching, so
// the shell completes it in the native confirmation from Core's record (Silviu, 21 Nov 2026);
// pausing needs none. Everything shown is Core's answer. A routine may sync a source instead of
// giving an agent a task (ADR-036, 10; M9 T9.13): the form then names only the source, when it
// fires and what a missed firing does.

const WEEKDAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

function capitalised(word: string): string {
  return word.charAt(0).toUpperCase() + word.slice(1);
}

/** When a routine fires, in words: "Every Monday at 09:00 (Europe/Brussels)". */
export function triggerWords(routine: Pick<RoutineView, "trigger" | "time_zone">): string {
  const every = routine.trigger.every === "week" && routine.trigger.on ? `Every ${capitalised(routine.trigger.on)}` : "Every day";
  return `${every} at ${routine.trigger.at} (${routine.time_zone})`;
}

/** An instant as the routine's zone shows it. */
function zoned(ms: number, zone: string): string {
  try {
    return new Intl.DateTimeFormat(undefined, { timeZone: zone, dateStyle: "full", timeStyle: "short" }).format(new Date(ms));
  } catch {
    return new Date(ms).toLocaleString();
  }
}

export function statusWords(status: string): { words: string; tone: Tone } {
  switch (status) {
    case "ENABLED":
      return { words: "Enabled: runs on its own", tone: "live" };
    case "PAUSED":
      return { words: "Paused", tone: "plain" };
    case "NEEDS_REVIEW":
      // Its reason is Core's, in "Why it stopped" (sixteenth independent review, 1 Dec 2026).
      return { words: "Stopped: it needs your review", tone: "warn" };
    case "SUPERSEDED":
      return { words: "Replaced by a newer version", tone: "plain" };
    default:
      return { words: "Draft: not running", tone: "plain" };
  }
}

/**
 * A firing's outcome in words, with Core's reason where it has one: why a firing was missed
 * (sixteenth independent review, 1 Dec 2026: never a cause Delego does not know).
 */
export function outcomeWords(firing: Pick<FiringView, "outcome" | "reason">, syncs = false): { words: string; tone: Tone } {
  switch (firing.outcome) {
    case "ON_TIME":
      return { words: "Ran on time", tone: "ok" };
    case "LATE":
      return { words: "Run once, after its time", tone: "ok" };
    case "MISSED":
      return { words: `Missed: ${firing.reason ?? "not decided in time"}`, tone: "plain" };
    case "OVERLAP":
      return { words: syncs ? "Skipped: its source was still syncing" : "Skipped: its previous task was still running", tone: "plain" };
    case "NOTHING_NEW":
      return { words: "Nothing new in the inbox: no task", tone: "plain" };
    default:
      return { words: `Refused: ${firing.reason ?? "no reason given"}`, tone: "bad" };
  }
}

/** What a firing that ran adds to its outcome: why its retry was given up, in Core's words. */
export function firingNote(firing: Pick<FiringView, "outcome" | "reason">): string | null {
  return firing.outcome === "ON_TIME" || firing.outcome === "LATE" ? firing.reason : null;
}

function missedWords(missed: string): string {
  return missed === "LATEST_ONCE"
    ? "Nothing runs then; the latest firing that could not run runs once, later (when Delego runs again, or the error passed)."
    : "Nothing runs; the firing is shown as missed, with the error if there was one.";
}

function retryWords(retries: number): string {
  if (retries === 0) {
    return "It is not tried again; the next firing runs as usual.";
  }
  return retries === 1
    ? "It is tried again once, 15 minutes later, only within an hour and before the next firing."
    : `It is tried again up to ${retries} times, 15 minutes apart, each only within an hour and before the next firing.`;
}

/** The definition of a version, as `routine.update` takes it. */
function definitionOf(routine: RoutineView): Record<string, unknown> {
  return {
    name: routine.name,
    agent_id: routine.agent_id,
    goal: routine.goal,
    config: routine.config,
    acceptance: routine.acceptance,
    trigger: routine.trigger,
    time_zone: routine.time_zone,
    missed: routine.missed,
    retries: routine.retries,
    ...(routine.inbox ? { inbox: routine.inbox } : {}),
  };
}

function Firings({ routineId, zone, syncs, onOpenRun }: { routineId: string; zone: string; syncs: boolean; onOpenRun: (runId: string) => void }) {
  const shown = usePolled<{ firings: FiringView[] }>("routine_get", { routine_id: routineId });
  const firings = (shown.value?.firings ?? []).slice(0, 10);
  if (shown.problem) {
    return <p role="alert">{`Its firings could not be read: ${shown.problem}`}</p>;
  }
  if (firings.length === 0) {
    return <p className="small muted">No firing yet.</p>;
  }
  return (
    <div className="stack" role="group" aria-label="Its firings, newest first">
      {firings.map((firing) => {
        const outcome = outcomeWords(firing, syncs);
        const when = zoned(firing.scheduled_at_ms, zone);
        const run = firing.runs[firing.runs.length - 1];
        return (
          <section key={`${firing.version}-${firing.scheduled_at_ms}`} className="row firing" aria-label={`Firing of ${firing.local_time}`}>
            <span className="small grow">{when}</span>
            <Pill tone={outcome.tone}>{outcome.words}</Pill>
            {firing.sync_id && <span className="small">It began a sync: see the source in Connections, Sources.</span>}
            {firing.inputs.length > 0 && <span className="small">{`Read ${firing.inputs.join(", ")}`}</span>}
            {firing.runs.length > 1 && <span className="small">{`Tried ${firing.runs.length} times`}</span>}
            {firingNote(firing) && (
              // A run whose retry was given up says why (sixteenth independent review).
              <span className="small">{firingNote(firing)}</span>
            )}
            {run && (
              <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(run)} aria-label={`Open the task of ${firing.local_time}`}>
                Open the task
              </button>
            )}
          </section>
        );
      })}
    </div>
  );
}

/** What a routine that syncs a source does (M9 T9.7, T9.9): it has no agent, task or model. */
function SyncedSource({ sourceId }: { sourceId: string }) {
  const read = usePolled<SourceShown>("source_get", { sync_source_id: sourceId });
  const source = read.value?.source;
  return (
    <Facts
      rows={[
        ["Syncs", source ? `the source ${source.name}: ${placeWords(source)}${source.removed_at_ms !== undefined ? "; removed from Delego" : ""}` : read.problem ? `a source that could not be read: ${read.problem}` : "reading its source…"],
        ["What it may do", "Only reads: Delego reads the source and keeps what changed as documents. No agent and no model takes part."],
        ...(source ? ([["Data", dataClassText(source.data_class)]] as [string, string][]) : []),
      ]}
    />
  );
}

function RoutineCard({
  versions,
  agents,
  onChanged,
  onOpenRun,
}: {
  versions: RoutineView[];
  agents: Map<string, CoreAgent>;
  onChanged: (outcome: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const sorted = [...versions].sort((a, b) => b.version - a.version);
  const latest = sorted[0];
  const running = sorted.find((version) => version.status === "ENABLED");
  const shown = running ?? latest;
  const status = statusWords(shown.status);
  const agent = agents.get(shown.agent_id);
  const name = shown.name;
  const act = (command: "routine_enable" | "routine_disable" | "routine_update", args: Record<string, unknown>, done: string) => {
    setBusy(true);
    setProblem(null);
    call(command, args)
      .then(() => onChanged(done))
      .catch((error: unknown) => setProblem(`Not changed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  // The tools the version recorded (fourth independent review, 28 Nov 2026): all a firing may
  // use, as enabling it shows; never the agent's tools of today.
  const recorded = shown.tools ?? [];
  const tools =
    recorded.length > 0
      ? recorded.map((tool) => `${tool.tool_id}: ${effectText(tool.class)}${tool.egress ? `, leaves this computer${tool.destination ? ` for ${tool.destination}` : ""}` : ""}`).join("; ")
      : "none recorded: write it again to run it";
  // M9 T9.7: a routine that syncs a source has no agent, and its config is empty.
  const syncs = shown.sync_source_id !== undefined;
  const model = syncs ? undefined : (shown.config.model as { provider: string; model: string } | undefined);
  return (
    <section className="card" aria-label={`Routine ${name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={CalendarClock} size={18} />
        </span>
        <h4 className="grow">{`${name}, version ${shown.version}`}</h4>
        <Pill tone={status.tone}>{status.words}</Pill>
      </div>
      <Facts
        rows={[
          ["When", triggerWords(shown)],
          ...(shown.status === "ENABLED" && shown.next_firing_ms !== null ? ([["Next", zoned(shown.next_firing_ms, shown.time_zone)]] as [string, string][]) : []),
          ...(syncs
            ? []
            : ([
                ["Agent", `${agent?.name ?? shown.agent_id}, version ${shown.agent_version}`],
                ["What it may do", tools],
                ["Task", shown.goal],
                ["Model", model ? `${model.model} of ${model.provider}` : "the agent's"],
                ["Data", dataClassText((shown.config.data_class as string | undefined) ?? null)],
              ] as [string, string][])),
          ...(shown.inbox ? ([["Inbox", "Reads the files new in the inbox since it last looked (up to 20); when nothing is new, no task."]] as [string, string][]) : []),
          ["When it cannot run at its time", missedWords(shown.missed)],
          syncs ? ["If a sync fails", "It is not tried again; the next firing syncs again."] : ["If a task fails", retryWords(shown.retries)],
          ...(shown.status_reason ? ([["Why it stopped", shown.status_reason]] as [string, string][]) : []),
          ...(running && latest.version !== running.version ? ([["Newer version", `Version ${latest.version} is a draft: enable it to replace this one.`]] as [string, string][]) : []),
        ]}
      />
      {shown.sync_source_id !== undefined && <SyncedSource sourceId={shown.sync_source_id} />}
      <div className="row form-foot">
        {latest.status !== "ENABLED" && latest.status !== "NEEDS_REVIEW" && (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy}
            onClick={() => act("routine_enable", { routine_id: latest.routine_id, version: latest.version }, `Enabled: ${name} now runs on its own.`)}
            aria-label={`Enable “${name}”…`}
          >
            Enable…
          </button>
        )}
        {latest.status === "NEEDS_REVIEW" && !syncs && (
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={() => act("routine_update", { routine_id: latest.routine_id, routine: definitionOf(latest) }, `Written again with the agent as it is now: enable ${name} to let it run.`)}
          >
            Take the agent as it is now
          </button>
        )}
        {(shown.status === "ENABLED" || shown.status === "NEEDS_REVIEW") && (
          <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => act("routine_disable", { routine_id: shown.routine_id }, `Paused: ${name} runs nothing until you enable it again.`)} aria-label={`Pause “${name}”`}>
            Pause
          </button>
        )}
      </div>
      {latest.status !== "ENABLED" && <p className="small muted">Enabling opens a Windows confirmation outside this window; only that confirmation lets it run.</p>}
      {problem && <p role="alert">{problem}</p>}
      <Firings routineId={shown.routine_id} zone={shown.time_zone} syncs={shown.sync_source_id !== undefined} onOpenRun={onOpenRun} />
    </section>
  );
}

/** What a new routine does, with the name proposed for it. */
const PROPOSED_NAME = { task: "Monday inbox", sync: "Weekly sync" };

/**
 * The source a routine syncs (M9 T9.13): none is chosen for the person, and one whose account
 * was removed, which never syncs again, is named but not offered (Core refuses it).
 */
function SourcePick({ sources, problem, chosen, onChoose, busy }: { sources: SourceView[] | null; problem: string | null; chosen: SourceView | undefined; onChoose: (sourceId: string) => void; busy: boolean }) {
  const offered = (sources ?? []).filter((source) => !source.account_removed);
  const never = (sources ?? []).filter((source) => source.account_removed);
  const waits = chosen && sourceWaits(chosen);
  return (
    <>
      {problem && <p role="alert">{`The sources could not be read: ${problem}`}</p>}
      {sources && offered.length === 0 && <p className="small">No source to sync yet: add one in Connections, Sources first.</p>}
      {offered.length > 0 && (
        <label className="field">
          <span>Source to sync</span>
          <select value={chosen?.sync_source_id ?? ""} onChange={(event) => onChoose(event.target.value)} disabled={busy}>
            <option value="">Choose a source</option>
            {offered.map((source) => (
              <option key={source.sync_source_id} value={source.sync_source_id}>
                {source.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {never.length > 0 && <p className="small muted">{`Not offered, since its account was removed: ${never.map((source) => source.name).join(", ")}.`}</p>}
      {chosen && <p className="small muted">{`It reads ${placeWords(chosen)}, and keeps what changed as documents. No agent and no model takes part.`}</p>}
      {waits && <p className="small">{waits}</p>}
    </>
  );
}

const DEFAULT_GOAL = "Write an evidence report on what came into the inbox: what each new file says, with citations, and what needs attention.";

function RoutineForm({ agents, onAdded }: { agents: CoreAgent[]; onAdded: (outcome: string) => void }) {
  const models = useModels();
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const sources = usePolled<{ sources: SourceView[] }>("source_list");
  const [does, setDoes] = useState<keyof typeof PROPOSED_NAME>("task");
  const [sourceId, setSourceId] = useState("");
  const [name, setName] = useState(PROPOSED_NAME.task);
  const [agentId, setAgentId] = useState(agents.some((agent) => agent.agent_id === "delego/investigator") ? "delego/investigator" : (agents[0]?.agent_id ?? ""));
  const [goal, setGoal] = useState(DEFAULT_GOAL);
  const [weekly, setWeekly] = useState(true);
  const [weekday, setWeekday] = useState("monday");
  const [at, setAt] = useState("09:00");
  const [timeZone, setTimeZone] = useState(zone);
  const [modelKey, setModelKey] = useState("");
  const [dataClass, setDataClass] = useState("INTERNAL");
  const [inbox, setInbox] = useState(true);
  const [catchUp, setCatchUp] = useState(false);
  const [retries, setRetries] = useState(0);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const agent = agents.find((candidate) => candidate.agent_id === agentId);
  const choice = models.models.find((model) => `${model.provider}/${model.model}` === modelKey) ?? models.models[0];
  const syncs = does === "sync";
  // Only one the last answer still lists: a source removed meanwhile is no longer chosen.
  const source = sources.value?.sources.find((candidate) => candidate.sync_source_id === sourceId && !candidate.account_removed);
  const choose = (next: keyof typeof PROPOSED_NAME) => {
    if (name === PROPOSED_NAME[does]) {
      setName(PROPOSED_NAME[next]);
    }
    setDoes(next);
  };
  /** What an agent's routine names; null when no agent is chosen. */
  const taskFields = (): Record<string, unknown> | null => {
    if (!agent) {
      return null;
    }
    const config: Record<string, unknown> = { data_class: dataClass, budgets: agent.limits, ask_user: false };
    if (choice) {
      config.model = { provider: choice.provider, model: choice.model };
    }
    return { agent_id: agentId, goal: goal.trim(), config, acceptance: {}, retries, ...(inbox ? { inbox: "NEW" } : {}) };
  };
  const save = () => {
    // Core refuses a routine that syncs a source and names anything of a task (ADR-036, 10).
    const what = syncs ? source && { sync_source_id: source.sync_source_id } : taskFields();
    if (!what) {
      return;
    }
    setBusy(true);
    setProblem(null);
    const routine: Record<string, unknown> = {
      name: name.trim(),
      ...what,
      trigger: weekly ? { every: "week", on: weekday, at: at.trim() } : { every: "day", at: at.trim() },
      time_zone: timeZone.trim(),
      missed: catchUp ? "LATEST_ONCE" : "SKIP",
    };
    call("routine_add", { routine })
      .then(() => onAdded(`Saved as a draft: enable ${name.trim()} to let it run.`))
      .catch((error: unknown) => setProblem(`Not saved: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card stack" aria-label="New routine">
      <h3 className="block-title">New routine</h3>
      <div className="small grant-pick" role="radiogroup" aria-label="What it does">
        <span>What it does:</span>
        <label>
          <input type="radio" name="routine-does" checked={!syncs} disabled={busy} onChange={() => choose("task")} /> Give an agent a task
        </label>
        <label>
          <input type="radio" name="routine-does" checked={syncs} disabled={busy} onChange={() => choose("sync")} /> Sync a source
        </label>
      </div>
      <label className="field">
        <span>Routine name</span>
        <input value={name} onChange={(event) => setName(event.target.value)} maxLength={80} disabled={busy} />
      </label>
      {syncs ? (
        <SourcePick sources={sources.value?.sources ?? null} problem={sources.problem} chosen={source} onChoose={setSourceId} busy={busy} />
      ) : (
        <>
          <label className="field">
            <span>Agent</span>
            <select value={agentId} onChange={(event) => setAgentId(event.target.value)} disabled={busy}>
              {agents.map((candidate) => (
                <option key={candidate.agent_id} value={candidate.agent_id}>
                  {`${candidate.name}: ${candidate.role} (${effectText(candidate.max_class)})`}
                </option>
              ))}
            </select>
          </label>
          {agent && <p className="small muted">{`It may use: ${agent.tools.map((tool) => `${tool.tool_id} (${effectText(tool.class)})`).join(", ")}. In M5 a routine runs only an agent that reads, and writes nothing outside Delego.`}</p>}
          <label className="field">
            <span>Task for the agent</span>
            <textarea value={goal} onChange={(event) => setGoal(event.target.value)} rows={3} maxLength={4000} disabled={busy} />
          </label>
        </>
      )}
      <div className="small grant-pick" role="radiogroup" aria-label="How often">
        <span>How often:</span>
        <label>
          <input type="radio" name="routine-every" checked={weekly} disabled={busy} onChange={() => setWeekly(true)} /> Every week
        </label>
        <label>
          <input type="radio" name="routine-every" checked={!weekly} disabled={busy} onChange={() => setWeekly(false)} /> Every day
        </label>
      </div>
      {weekly && (
        <label className="field">
          <span>Weekday</span>
          <select value={weekday} onChange={(event) => setWeekday(event.target.value)} disabled={busy}>
            {WEEKDAYS.map((day) => (
              <option key={day} value={day}>
                {capitalised(day)}
              </option>
            ))}
          </select>
        </label>
      )}
      <label className="field">
        <span>At (HH:MM, local time)</span>
        <input value={at} onChange={(event) => setAt(event.target.value)} maxLength={5} disabled={busy} />
      </label>
      <label className="field">
        <span>Time zone (IANA, as Europe/Brussels)</span>
        <input value={timeZone} onChange={(event) => setTimeZone(event.target.value)} maxLength={64} disabled={busy} />
      </label>
      {!syncs && (
        <>
          <label className="field">
            <span>Model</span>
            <select value={choice ? `${choice.provider}/${choice.model}` : ""} onChange={(event) => setModelKey(event.target.value)} disabled={busy}>
              {models.models.length === 0 && <option value="">No model enabled: add one in Connections</option>}
              {models.models.map((model) => (
                <option key={`${model.provider}/${model.model}`} value={`${model.provider}/${model.model}`}>
                  {`${model.model} of ${model.provider}${model.locality ? `, ${localitiesText([model.locality])}` : ""}`}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Data it may read</span>
            <select value={dataClass} onChange={(event) => setDataClass(event.target.value)} disabled={busy}>
              {["PUBLIC", "INTERNAL", "CONFIDENTIAL"].map((cls) => (
                <option key={cls} value={cls}>
                  {dataClassText(cls)}
                </option>
              ))}
            </select>
          </label>
          <label className="small">
            <input type="checkbox" checked={inbox} disabled={busy} onChange={(event) => setInbox(event.target.checked)} /> Read the files new in the inbox since it last looked
          </label>
        </>
      )}
      <div className="small grant-pick" role="radiogroup" aria-label="When the PC is off or asleep at that time">
        <span>When the PC is off or asleep at that time:</span>
        <label>
          <input type="radio" name="routine-missed" checked={!catchUp} disabled={busy} onChange={() => setCatchUp(false)} /> {syncs ? "Nothing syncs (shown as missed)" : "Nothing runs (shown as missed)"}
        </label>
        <label>
          <input type="radio" name="routine-missed" checked={catchUp} disabled={busy} onChange={() => setCatchUp(true)} /> {syncs ? "Sync once, for the latest missed firing" : "Run the latest missed firing once"}
        </label>
      </div>
      {!syncs && (
        <label className="field">
          <span>If a task fails, try again</span>
          <select value={retries} onChange={(event) => setRetries(Number(event.target.value))} disabled={busy}>
            {[0, 1, 2, 3].map((n) => (
              <option key={n} value={n}>
                {n === 0 ? "No" : n === 1 ? "Once, 15 minutes later" : `Up to ${n} times, 15 minutes apart`}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="row form-foot">
        <button type="button" className="btn btn-primary" disabled={busy || !name.trim() || (syncs ? !source : !agent || !goal.trim())} onClick={save}>
          Save as a draft
        </button>
      </div>
      <p className="small muted">Nothing runs until you enable it. Routines run only while Delego runs.</p>
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

/** Workflows: the plans (M6 T6.5), then the routines, each at the version that runs (or its
 * latest), with its firings. */
export function WorkflowsPlace({ onOpenRun, onAssign }: { onOpenRun: (runId: string) => void; onAssign?: (agentId: string) => void }) {
  const listing = usePolled<{ routines: RoutineView[] }>("routine_list");
  const agentList = usePolled<{ agents: CoreAgent[] }>("agent_list");
  const [adding, setAdding] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const agents = agentList.value?.agents ?? [];
  const byId = new Map(agents.map((agent) => [agent.agent_id, agent]));
  const byRoutine = new Map<string, RoutineView[]>();
  for (const version of listing.value?.routines ?? []) {
    byRoutine.set(version.routine_id, [...(byRoutine.get(version.routine_id) ?? []), version]);
  }
  const changed = (text: string) => {
    setOutcome(text);
    setAdding(false);
    listing.reload();
  };
  return (
    <section className="page" aria-labelledby="workflows-title">
      <PageHead id="workflows-title" title="Workflows" lead="Plans: agents' tasks run in order, checked by a coordinator. Routines: an agent's task, or a source's sync, on a schedule. Each step, and each firing of an agent's routine, creates an ordinary task you can open.">
        <button type="button" className="btn" onClick={() => setAdding((on) => !on)} aria-expanded={adding}>
          New routine…
        </button>
      </PageHead>
      <div className="stack">
        <PlansPart agents={agents} onOpenRun={onOpenRun} onPropose={onAssign ? () => onAssign("delego/planner") : undefined} />
        <h3 className="block-title">Routines</h3>
        {listing.problem && <p role="alert">{`The routines could not be read: ${listing.problem}`}</p>}
        {outcome && (
          <p className="small" role="status">
            {outcome}
          </p>
        )}
        {adding && agents.length > 0 && <RoutineForm agents={agents} onAdded={changed} />}
        {listing.value && byRoutine.size === 0 && !adding && <p className="muted">No routine yet. A routine gives an agent a task, or syncs a source, every day or every week, at a local time.</p>}
        {[...byRoutine.values()].map((versions) => (
          <RoutineCard key={versions[0].routine_id} versions={versions} agents={byId} onChanged={changed} onOpenRun={onOpenRun} />
        ))}
      </div>
    </section>
  );
}
