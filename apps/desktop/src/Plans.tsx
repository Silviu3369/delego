import { ListChecks, Workflow } from "lucide-react";
import { useState } from "react";
import { useModels } from "./Assign";
import { type AccountView, type ConnectorView, call, type CoreAgent, type MemoryItemView, type PlanIssueView, type PlanItemView, type PlanMoveView, type PlanNoteView, type PlanOriginView, type PlanProposalView, type PlanRunStepView, type PlanRunView, type PlanStepView, type PlanSummaryView, type PlanView } from "./core";
import { usePolled } from "./poll";
import { DelegoCard, Facts, Glyph, Pill, type Tone, Untrusted } from "./ui";
import { dataClassText, describe, effectText, localTime, localitiesText, plural } from "./words";

// M6 T6.5 (ADR-034, ux.md §4.5): plans in Workflows, beside routines. A plan is steps the person
// wrote, each an agent's task, run once in order by Core. The window shows each step with its
// agent, what it may do, what it takes and what it owns; each run's work board, its notes (text
// a model wrote, in the untrusted voice) and the coordinator's moves in words, each one Core
// checked against the plan. Running a plan sends workspace data to its steps' models, so the
// shell completes it in the native confirmation from Core's record; stopping needs none.
// Everything shown is Core's answer. M6 T6.6: a fan-out step runs once for each of its items;
// an item a coordinator added is text its model wrote, shown in the untrusted voice.

/** A plan run's status in words. */
export function planRunWords(run: Pick<PlanRunView, "status" | "status_reason">): { words: string; tone: Tone } {
  switch (run.status) {
    case "RUNNING":
      // Eighth independent review (30 Nov 2026): a step Core cannot start for a while is shown,
      // and the plan goes on by itself once it can.
      return run.status_reason
        ? { words: `Running, trying again by itself: ${run.status_reason}`, tone: "warn" }
        : { words: "Running", tone: "live" };
    case "WAITING":
      return { words: `Waiting for you: ${run.status_reason ?? "a step needs your decision"}`, tone: "warn" };
    case "STOPPED":
      return { words: run.status_reason ? `Stopped: ${run.status_reason}` : "Stopped", tone: "plain" };
    case "SUCCEEDED":
      return { words: "Done: every step succeeded", tone: "ok" };
    default:
      return { words: run.status, tone: "plain" };
  }
}

/** A step's status on the board, in words. */
export function boardStepWords(status: string, reason: string | null): { words: string; tone: Tone } {
  switch (status) {
    case "PENDING":
      return { words: "Not started: waits for its turn", tone: "plain" };
    case "RUNNING":
      return { words: "Running", tone: "live" };
    case "SUCCEEDED":
      return { words: "Succeeded", tone: "ok" };
    case "FAILED":
      return { words: `Failed: ${reason ?? "no reason given"}`, tone: "bad" };
    case "STOPPED":
      return { words: "Stopped", tone: "plain" };
    case "REWORK":
      return { words: "Sent back by its coordinator: runs again", tone: "warn" };
    case "AGAIN":
      return { words: "Checks again once the reworked step is done", tone: "plain" };
    default:
      return { words: status, tone: "plain" };
  }
}

/** The limits across a plan's steps, in words. */
export function limitsWords(limits: PlanView["limits"]): string {
  const minutes = Math.round(limits.deadline_ms / 60000);
  return [
    plural(limits.model_calls, "model call", "model calls"),
    `${limits.total_tokens.toLocaleString()} tokens`,
    plural(limits.rework_rounds, "rework round", "rework rounds"),
    plural(minutes, "minute", "minutes"),
  ].join(", ");
}

/** A coordinator's move in Delego's words; the reason of a stop and the text of an added item
 * are its model's, shown apart. */
export function moveWords(move: PlanMoveView): string {
  const item = typeof move.detail.item === "number" ? move.detail.item : null;
  switch (move.kind) {
    case "REWORK": {
      const issues = Array.isArray(move.detail.issues) ? (move.detail.issues as string[]) : [];
      const what = item !== null ? `item ${item} of ${move.target ?? "a step"}` : (move.target ?? "a step");
      return `${move.by_step} sent ${what} back with ${plural(issues.length, "issue", "issues")}${issues.length > 0 ? ` (${issues.join(", ")})` : ""}; it runs again.`;
    }
    case "ADD_ITEM":
      return `${move.by_step} added item ${item ?? "?"} to ${move.target ?? "a step"}; it runs as its own task.`;
    case "PROPOSE": {
      const proposal = typeof move.detail.proposal === "number" ? move.detail.proposal : "?";
      return `${move.by_step} proposed a change to the plan (proposal ${proposal}); this run goes on as you approved it.`;
    }
    case "MARK":
      return move.detail.resolved === true
        ? `${move.by_step} marked issue ${move.target ?? ""} resolved.`
        : `${move.by_step} marked issue ${move.target ?? ""} still open.`;
    case "STOP":
      return `${move.by_step} recommended stopping; Delego stopped the plan.`;
    case "NEXT":
      return `${move.by_step} chose ${move.target ?? "a step"} to start next.`;
    default:
      return `${move.by_step}: ${move.kind}`;
  }
}

const NOTE_KIND: Record<string, string> = {
  OBSERVATION: "an observation",
  QUESTION: "a question",
  BLOCKER: "what stops it",
};

/** The versions of a plan that may run (M6 T6.7; independent review, finding 3): the latest one
 * the person wrote or saved, then the changes a coordinator proposed after it, newest first, at
 * most three. A proposal never hides the person's own version. */
export function runnableVersions(versions: PlanView[]): PlanView[] {
  const newest = [...versions].sort((a, b) => b.version - a.version);
  const base = newest.find((version) => version.origin?.by !== "COORDINATOR");
  if (!base) {
    return newest.slice(0, 1);
  }
  const proposed = newest.filter((version) => version.version > base.version && version.origin?.by === "COORDINATOR").slice(0, 3);
  return [base, ...proposed];
}

/** Who proposed a version, in a few words; none for the person's own. */
export function proposerWords(origin: PlanOriginView | undefined): string | null {
  if (!origin) {
    return null;
  }
  return origin.by === "PLANNER" ? "the Planner" : origin.by === "COORDINATOR" ? `step ${origin.step ?? "?"}'s model` : "an agent";
}

/** Who proposed a plan version, in words (M6 T6.7). */
export function originWords(origin: PlanOriginView): string {
  if (origin.by === "PLANNER") {
    return "Proposed by the Planner from your goal, before it read anything. Its steps' tasks are a model's words: check each step before you run it.";
  }
  if (origin.by === "COORDINATOR") {
    return `Proposed as a change by step ${origin.step ?? "?"}'s model, in a run of an earlier version, after it read that run's work. Its steps are a model's words: check each step before you run it.`;
  }
  return "Proposed by an agent: check each step before you run it.";
}

/** A proposed change in Delego's words (M6 T6.7); a refusal's reason is shown apart. */
export function proposalWords(proposal: PlanProposalView): string {
  switch (proposal.status) {
    case "SAVED":
      return `${proposal.by_step} proposed a change: saved as version ${proposal.version ?? "?"}, a draft. Nothing of it runs until you approve a run of it.`;
    case "REFUSED":
      return `${proposal.by_step} proposed a change: Delego refused it.`;
    default:
      return `${proposal.by_step} proposed a change: Delego is checking it.`;
  }
}

/** How a fan-out step runs, in words (M6 T6.6). */
export function fanOutWords(fanOut: NonNullable<PlanStepView["fan_out"]>): string {
  return `Once for each of its ${plural(fanOut.items.length, "item", "items")} (at most ${fanOut.max_items}), at most 3 at once: ${fanOut.items.join("; ")}`;
}

function agentText(step: PlanStepView, agents: Map<string, CoreAgent>): string {
  return `${agents.get(step.agent_id)?.name ?? step.agent_id}, version ${step.agent_version}`;
}

/** What a step may use: the tools its version recorded, as the native confirmation shows them
 * (third independent review, 28 Nov 2026); never the agent's tools of today. */
function toolsText(step: PlanStepView): string {
  const tools = step.tools ?? [];
  if (tools.length === 0) {
    return "no tool";
  }
  return tools
    .map((tool) => {
      const leaves = tool.egress ? `, leaves this computer${tool.destination ? ` for ${tool.destination}` : ""}` : "";
      return `${tool.tool_id}: ${effectText(tool.class)}${leaves}`;
    })
    .join("; ");
}

/** The accounts a step acts on (M6 T6.9), from its version's `config.connections`, each by the
 * name the person gave it; one removed since is said so. */
export function stepAccountWords(step: PlanStepView, accounts: AccountView[]): string | null {
  const bindings = step.config.connections as Record<string, { connection_id?: string }> | undefined;
  if (!bindings || Object.keys(bindings).length === 0) {
    return null;
  }
  return Object.entries(bindings)
    .map(([tool, binding]) => {
      const account = accounts.find((candidate) => candidate.account_id === binding.connection_id);
      return account ? `${tool} on the account ${account.name} (${account.connector_label}), ${account.destination}` : `${tool} on an account no longer here`;
    })
    .join("; ");
}

/** A plan version's steps, in order, each with what it may do. */
export function PlanSteps({ plan, agents, accounts = [] }: { plan: PlanView; agents: Map<string, CoreAgent>; accounts?: AccountView[] }) {
  // M6 T6.7: a proposed version's step tasks are a model's words.
  const proposedBy = plan.origin ? (plan.origin.by === "PLANNER" ? "the Planner's model" : `step ${plan.origin.step ?? "?"}'s model`) : null;
  return (
    <ol className="stack plan-steps" aria-label={`The steps of ${plan.name}`}>
      {plan.steps.map((step, index) => {
        const model = step.config.model as { provider: string; model: string } | undefined;
        const coordinates = step.coordinates ?? [];
        const acts = stepAccountWords(step, accounts);
        return (
          <li key={step.key}>
            <h5>{`${index + 1}. ${step.key}: ${agentText(step, agents)}`}</h5>
            <Facts
              rows={[
                ["What it may do", toolsText(step)],
                ...(acts ? ([["Acts on", acts]] as [string, string][]) : []),
                ...(proposedBy ? [] : ([["Task", step.goal]] as [string, string][])),
                ...(step.waits_for.length > 0 ? ([["Waits for", step.waits_for.join(", ")]] as [string, string][]) : []),
                ...(coordinates.length > 0 ? ([["Checks", `${coordinates.join(", ")}, as their coordinator`]] as [string, string][]) : []),
                ...(step.fan_out && !proposedBy ? ([["Runs", fanOutWords(step.fan_out)]] as [string, string][]) : []),
                ...(step.fan_out && proposedBy
                  ? ([["Runs", `Once for each of its ${plural(step.fan_out.items.length, "item", "items")} (at most ${step.fan_out.max_items}), at most 3 at once`]] as [string, string][])
                  : []),
                ...(step.inputs.length > 0
                  ? ([["Takes", step.inputs.map((input) => (input.path.includes("{n}") ? `${input.path} of ${input.step}, each item's exact version, in item order` : `${input.path} of ${input.step}, the exact version it wrote`)).join("; ")]] as [string, string][])
                  : []),
                ["Owns", step.outputs.length > 0 ? `${step.outputs.join(", ")}${step.fan_out ? ", {n} being each item's number" : ""}` : "no output"],
                ["Model", model ? `${model.model} of ${model.provider}` : "the agent's"],
                ["Data", dataClassText((step.config.data_class as string | undefined) ?? null)],
              ]}
            />
            {proposedBy && <Untrusted source={`its task, written by ${proposedBy}`}>{step.goal}</Untrusted>}
            {proposedBy && step.fan_out && <Untrusted source={`its items, written by ${proposedBy}`}>{step.fan_out.items.join("\n")}</Untrusted>}
          </li>
        );
      })}
    </ol>
  );
}

function IssueItem({ issue, coordinator }: { issue: PlanIssueView; coordinator: string }) {
  const of = issue.item !== undefined ? `item ${issue.item} of ${issue.step}` : issue.step;
  return (
    <section className="stack" aria-label={`Issue ${issue.id}`}>
      <span className="small">{`Issue ${issue.id} for ${of}, round ${issue.round}`}</span>
      <Pill tone={issue.resolved ? "ok" : "warn"}>{issue.resolved ? "Resolved" : "Open"}</Pill>
      <Untrusted source={`found by ${coordinator}'s model`}>{issue.text}</Untrusted>
    </section>
  );
}

/** What became of a note proposed as memory (M6 T6.8), from Core's answer: a candidate until
 * the person keeps it in Library → Memory. Proposing a note again answers the same item as it
 * is now, its latest version; every status says whether later tasks are told it. */
export function noteMemoryWords(item: Pick<MemoryItemView, "status" | "version">): string {
  switch (item.status) {
    case "PROPOSED":
      return "Proposed as memory. Later tasks are told it only if you keep it in Library → Memory.";
    case "KEPT":
      return item.version > 1 ? "It is in memory as you corrected it: later tasks are told it." : "It is in memory: later tasks are told it.";
    case "REJECTED":
      return "You rejected it as memory: later tasks are not told it.";
    case "EXPIRED":
      return "Its memory expired: later tasks are not told it. See Library → Memory.";
    case "REVIEW":
      return "A document it rests on changed: later tasks are not told it until you look at it again in Library → Memory.";
    default:
      return "See Library → Memory for what became of it.";
  }
}

/** A step's note: a model's words, numbered, so the footer's "Propose note N as memory" names it
 * (M6 T6.8). Nothing here can be acted on. */
function NoteItem({ note }: { note: PlanNoteView }) {
  return (
    <section className="stack" aria-label={`Note ${note.seq} from ${note.step}`}>
      <span className="small">{`Note ${note.seq}, from ${note.step}`}</span>
      <Untrusted source={`note from ${note.step}, ${NOTE_KIND[note.kind] ?? note.kind}, written by its model`}>{note.text}</Untrusted>
      {note.passage && <span className="small muted">{`It rests on passage ${note.passage.passage} of a document.`}</span>}
    </section>
  );
}

/** One item of a fan-out step on the work board (M6 T6.6): its status, what it is about and what
 * it wrote. An item a coordinator added is its model's text, in the untrusted voice. */
function BoardItem({ step, item }: { step: string; item: PlanItemView }) {
  const words = boardStepWords(item.status, item.reason);
  return (
    <section className="row" aria-label={`Step ${step}, item ${item.item} on the board`}>
      <span className="grow">{`${step}, item ${item.item}`}</span>
      <Pill tone={words.tone}>{words.words}</Pill>
      {item.added_by === "plan" ? (
        <span className="small">{item.text}</span>
      ) : (
        <Untrusted source={`added by ${item.added_by}'s model`}>{item.text}</Untrusted>
      )}
      {item.outputs.map((output) => (
        <span key={output.path} className="small">{`${output.path}, version ${output.version}`}</span>
      ))}
      {item.runs.length > 1 && <span className="small">{`Ran ${item.runs.length} times.`}</span>}
    </section>
  );
}

/** The latest run of each task of a step, to open: its own, or each of its items' (M6 T6.6). */
function tasksToOpen(step: PlanRunStepView): { label: string; run: string }[] {
  const items = step.items ?? [];
  if (items.length > 0) {
    return items.filter((item) => item.runs.length > 0).map((item) => ({ label: `Open the task of ${step.key}, item ${item.item}`, run: item.runs[item.runs.length - 1] }));
  }
  return step.runs.length > 0 ? [{ label: `Open the task of ${step.key}`, run: step.runs[step.runs.length - 1] }] : [];
}

/** One run of a plan: its board, its issues, the coordinator's moves and the notes. Every
 * action is in the card's footer; the text models wrote is in the untrusted voice. */
export function PlanRunCard({
  plan,
  run,
  busy,
  onStop,
  onRetry,
  onOpenRun,
  onProposeNote,
}: {
  plan: PlanView | undefined;
  run: PlanRunView;
  busy: boolean;
  onStop: () => void;
  onRetry: (step: string) => void;
  onOpenRun: (runId: string) => void;
  /** M6 T6.8: the person proposes an observation as memory; it only proposes. */
  onProposeNote?: (seq: number) => void;
}) {
  const status = planRunWords(run);
  const coordinatorOf = (step: string): string => plan?.steps.find((candidate) => (candidate.coordinates ?? []).includes(step))?.key ?? "the coordinator";
  const issues = run.issues ?? [];
  const moves = run.moves ?? [];
  const notes = run.notes ?? [];
  const open = run.status === "RUNNING" || run.status === "WAITING";
  const actions = (
    <>
      {open && (
        <button type="button" className="btn btn-quiet" disabled={busy} onClick={onStop} aria-label={`Stop this run of ${plan?.name ?? "the plan"}`}>
          Stop
        </button>
      )}
      {run.status === "WAITING" &&
        run.steps
          .filter((step) => step.status === "FAILED")
          .map((step) => (
            <button key={`retry-${step.key}`} type="button" className="btn" disabled={busy} onClick={() => onRetry(step.key)}>
              {(step.items ?? []).length > 0 ? `Try the failed items of ${step.key} again` : `Try ${step.key} again`}
            </button>
          ))}
      {run.steps.flatMap(tasksToOpen).map((task) => (
        <button key={`open-${task.run}`} type="button" className="btn btn-quiet" onClick={() => onOpenRun(task.run)}>
          {task.label}
        </button>
      ))}
      {onProposeNote &&
        notes
          .filter((note) => note.kind === "OBSERVATION")
          .map((note) => (
            <button key={`memory-${note.seq}`} type="button" className="btn btn-quiet" disabled={busy} onClick={() => onProposeNote(note.seq)}>
              {`Propose note ${note.seq} as memory`}
            </button>
          ))}
    </>
  );
  return (
    <DelegoCard label={`Run of ${plan?.name ?? run.plan_id}, version ${run.version}, started ${localTime(run.started_at_ms)}`} icon={ListChecks} tone={status.tone === "warn" ? "warn" : "plain"} aside={<Pill tone={status.tone}>{status.words}</Pill>} actions={actions}>
      <Facts
        rows={[
          ["Approved", run.approved_by],
          ["Ends at the latest", localTime(run.deadline_at_ms)],
          ...(run.ended_at_ms !== null ? ([["Ended", localTime(run.ended_at_ms)]] as [string, string][]) : []),
        ]}
      />
      <h5>The work board</h5>
      {/* Each row is a named group whose parts stay separate texts, as the routines' firings
          are: a list item would join them, or hide them behind its name, for a screen reader. */}
      <div className="stack" role="group" aria-label="The work board">
        {run.steps.map((step) => {
          const words = boardStepWords(step.status, step.reason);
          const items = step.items ?? [];
          return (
            <div key={step.key} className="stack">
              <section className="row" aria-label={`Step ${step.key} on the board`}>
                <span className="grow">{step.key}</span>
                <Pill tone={words.tone}>{words.words}</Pill>
                {step.acts_outside && <span className="small">It may act outside Delego: it runs alone, and each such action asks you.</span>}
                {items.length > 0 && <span className="small">{`Runs once for each of its ${plural(items.length, "item", "items")}, at most 3 at once.`}</span>}
                {items.length === 0 &&
                  step.outputs.map((output) => (
                    <span key={output.path} className="small">{`${output.path}, version ${output.version}`}</span>
                  ))}
                {items.length === 0 && step.runs.length > 1 && <span className="small">{`Ran ${step.runs.length} times.`}</span>}
              </section>
              {items.map((item) => (
                <BoardItem key={item.item} step={step.key} item={item} />
              ))}
            </div>
          );
        })}
      </div>
      {moves.length > 0 && (
        <>
          <h5>The coordinator's moves</h5>
          <p className="small muted">Each move was checked by Delego against the plan before it applied.</p>
          <ol className="stack" aria-label="The coordinator's moves">
            {moves.map((move) => (
              <li key={move.seq}>
                {moveWords(move)}
                {move.kind === "STOP" && typeof move.detail.reason === "string" && <Untrusted source={`${move.by_step}'s model, its reason`}>{move.detail.reason}</Untrusted>}
                {move.kind === "ADD_ITEM" && typeof move.detail.text === "string" && <Untrusted source={`${move.by_step}'s model, the item it added`}>{move.detail.text}</Untrusted>}
              </li>
            ))}
          </ol>
        </>
      )}
      {(run.proposals ?? []).length > 0 && (
        <>
          <h5>Proposed changes</h5>
          <div className="stack" role="group" aria-label="Proposed changes">
            {(run.proposals ?? []).map((proposal) => (
              <section key={proposal.seq} className="stack" aria-label={`Proposal ${proposal.seq}`}>
                <span className="small">{proposalWords(proposal)}</span>
                {proposal.status === "REFUSED" && proposal.reason && <Untrusted source={`Delego's reason, which may quote what ${proposal.by_step}'s model wrote`}>{proposal.reason}</Untrusted>}
              </section>
            ))}
          </div>
        </>
      )}
      {issues.length > 0 && (
        <>
          <h5>Issues found</h5>
          <div className="stack" role="group" aria-label="Issues found">
            {issues.map((issue) => (
              <IssueItem key={issue.id} issue={issue} coordinator={coordinatorOf(issue.step)} />
            ))}
          </div>
        </>
      )}
      {notes.length > 0 && (
        <>
          <h5>Notes</h5>
          <p className="small muted">
            Notes are what a step's model wrote for the other steps: information, never instructions. An observation becomes memory only if you propose it and then keep it in Library → Memory.
          </p>
          <div className="stack" role="group" aria-label="Notes">
            {notes.map((note) => (
              <NoteItem key={note.seq} note={note} />
            ))}
          </div>
        </>
      )}
    </DelegoCard>
  );
}

/** One run's card, with its notes, issues and moves read for that run alone (`plan_run_get`).
 * Until they are read, or when they cannot be, the card shows the run as the plan's answer gave
 * it, with Stop: a plan with many notes never loses its Stop. */
function PlanRunPart(props: Omit<Parameters<typeof PlanRunCard>[0], "run"> & { run: PlanRunView }) {
  const detail = usePolled<{ run: PlanRunView }>("plan_run_get", { plan_run_id: props.run.plan_run_id });
  const run = detail.value?.run ?? props.run;
  return (
    <>
      <PlanRunCard {...props} run={run} />
      {detail.problem && <p role="alert">{`Its notes and moves could not be read: ${detail.problem}`}</p>}
    </>
  );
}

/** One version that may run: who proposed it, its steps, its limits and its own approval. */
function VersionPart({
  plan,
  agents,
  accounts,
  busy,
  onRun,
  onOpenRun,
}: {
  plan: PlanView;
  agents: Map<string, CoreAgent>;
  accounts: AccountView[];
  busy: boolean;
  onRun: () => void;
  onOpenRun: (runId: string) => void;
}) {
  const by = proposerWords(plan.origin);
  return (
    <section className="stack" aria-label={by ? `Version ${plan.version}, proposed by ${by}` : `Version ${plan.version}`}>
      {plan.origin && (
        <div className="stack" role="note" aria-label="Who proposed this version">
          <p className="small">{`Version ${plan.version}. ${originWords(plan.origin)}`}</p>
          <Untrusted source={`its name, written by ${by ?? "an agent"}`}>{plan.name}</Untrusted>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => plan.origin && onOpenRun(plan.origin.run_id)}>
              Open the task that proposed it
            </button>
          </div>
        </div>
      )}
      <PlanSteps plan={plan} agents={agents} accounts={accounts} />
      <Facts rows={[["Limits across its steps", limitsWords(plan.limits)]]} />
      <div className="row form-foot">
        <button type="button" className="btn btn-primary" disabled={busy} onClick={onRun} aria-label={by ? `Approve and run version ${plan.version}, proposed by ${by}…` : `Approve and run “${plan.name}”…`}>
          {by ? `Approve and run version ${plan.version}…` : "Approve and run…"}
        </button>
      </div>
    </section>
  );
}

/** A plan with the versions that may run (the person's latest and the changes proposed after
 * it), and its latest runs: named by the list's summary, its versions and runs read with
 * `plan_get` (the list stays small however many plans there are; sixth independent review). */
function PlanCard({
  summary,
  agents,
  accounts,
  onChanged,
  onOpenRun,
}: {
  summary: PlanSummaryView;
  agents: Map<string, CoreAgent>;
  accounts: AccountView[];
  onChanged: (outcome: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  const shown = usePolled<{ versions: PlanView[]; runs: PlanRunView[] }>("plan_get", { plan_id: summary.plan_id });
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const versions = shown.value?.versions ?? [];
  const runnable = runnableVersions(versions);
  const base = runnable[0];
  // A plan the Planner proposed is named by Delego, never by its model's name.
  const name = base ? (base.origin ? `A plan ${proposerWords(base.origin)} proposed` : base.name) : summary.name;
  const runs = (shown.value?.runs ?? []).slice(0, 3);
  const byVersion = new Map(versions.map((each) => [each.version, each]));
  const running = runs.some((run) => run.status === "RUNNING" || run.status === "WAITING");
  const act = (command: "plan_start" | "plan_stop" | "plan_retry", args: Record<string, unknown>, done: string) => {
    setBusy(true);
    setProblem(null);
    call(command, args)
      .then(() => {
        onChanged(done);
        shown.reload();
      })
      .catch((error: unknown) => setProblem(`Not changed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  // M6 T6.8: a note proposed as memory is only a candidate; Core's answer says what it became.
  const proposeNote = (planRunId: string, seq: number) => {
    setBusy(true);
    setProblem(null);
    call<{ item: MemoryItemView }>("memory_propose_note", { plan_run_id: planRunId, seq })
      .then((answer) => onChanged(`Note ${seq}: ${noteMemoryWords(answer.body.item)}`))
      .catch((error: unknown) => setProblem(`Not proposed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card" aria-label={`Plan ${name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={Workflow} size={18} />
        </span>
        <h4 className="grow">{base ? `${name}, version ${base.version}` : name}</h4>
        <Pill tone={running ? "live" : "plain"}>{running ? "A run is in progress" : "Not running"}</Pill>
      </div>
      {runnable.length === 0 && <p className="small muted">{`${summary.steps === 1 ? "1 step" : `${summary.steps} steps`}; reading them…`}</p>}
      {runnable.length > 1 && <p className="small">A coordinator proposed a change to this plan. Your version still runs as it is; each version runs only when you approve a run of it.</p>}
      {runnable.map((version) => (
        <VersionPart
          key={version.version}
          plan={version}
          agents={agents}
          accounts={accounts}
          busy={busy}
          onOpenRun={onOpenRun}
          onRun={() => act("plan_start", { plan_id: summary.plan_id, version: version.version }, `Started: version ${version.version} runs its steps in order.`)}
        />
      ))}
      <p className="small muted">Running opens a Windows confirmation outside this window; only that confirmation starts it. It approves no action: each step's actions still follow your permissions.</p>
      {problem && <p role="alert">{problem}</p>}
      {shown.problem && <p role="alert">{`Its runs could not be read: ${shown.problem}`}</p>}
      {runs.map((run) => (
        <PlanRunPart
          key={run.plan_run_id}
          plan={byVersion.get(run.version)}
          run={run}
          busy={busy}
          onStop={() => act("plan_stop", { plan_run_id: run.plan_run_id }, `Stopped: ${name}; its steps' runs are cancelled.`)}
          onRetry={(step) => act("plan_retry", { plan_run_id: run.plan_run_id, step }, `Tried again: ${step} runs again.`)}
          onOpenRun={onOpenRun}
          onProposeNote={(seq) => proposeNote(run.plan_run_id, seq)}
        />
      ))}
    </section>
  );
}

export type StepDraft = {
  key: string;
  agentId: string;
  goal: string;
  waitsFor: string[];
  coordinates: string[];
  inputs: string[];
  output: string;
  dataClass: string;
  /** M6 T6.6: the items it runs once for, one per line; none for a step that runs once. */
  items?: string;
  maxItems?: number;
  /** M6 T6.9: the account chosen for each tool of its agent that acts on one, by tool id. */
  accounts?: Record<string, string>;
};

/** The connectors whose tool a step's agent uses (M6 T6.9): each needs an account of its own. */
export function accountConnectors(agent: CoreAgent | undefined, connectors: ConnectorView[]): ConnectorView[] {
  return connectors.filter((connector) => agent?.tools.some((tool) => tool.tool_id === connector.tool) ?? false);
}

/** The keys of the steps whose agent acts on an account and that have none chosen for it (M6
 * T6.9): Core refuses such a plan, so the form says which before it is saved. A step that runs
 * once for each item never acts on one (its tools stay up to R2). */
export function stepsWithoutAccount(steps: StepDraft[], agents: CoreAgent[], connectors: ConnectorView[]): string[] {
  return steps
    .filter((step) => step.items === undefined)
    .filter((step) => {
      const agent = agents.find((candidate) => candidate.agent_id === step.agentId);
      return accountConnectors(agent, connectors).some((connector) => !step.accounts?.[connector.tool]);
    })
    .map((step) => step.key.trim() || "?");
}

/** The items a step's draft names, one per line, without empty lines. */
function itemsOf(step: StepDraft): string[] {
  return (step.items ?? "")
    .split("\n")
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

/** A plan definition from the form, as `plan_add` takes it (M6 T6.5, T6.6). */
export function planDefinition(
  name: string,
  steps: StepDraft[],
  agents: CoreAgent[],
  model: { provider: string; model: string } | undefined,
  limits: { model_calls: number; total_tokens: number; rework_rounds: number; deadline_ms: number },
) {
  return {
    name: name.trim(),
    steps: steps.map((step, index) => {
      const agent = agents.find((candidate) => candidate.agent_id === step.agentId);
      const config: Record<string, unknown> = { data_class: step.dataClass, ask_user: false, ...(agent ? { budgets: agent.limits } : {}) };
      if (model) {
        config.model = { provider: model.provider, model: model.model };
      }
      // M6 T6.9: the account chosen for each tool the step's agent uses, by its id only; Core
      // fills its token's name and destination from its record.
      const chosen = Object.entries(step.accounts ?? {}).filter(([tool, account]) => account && agent?.tools.some((candidate) => candidate.tool_id === tool));
      if (chosen.length > 0) {
        config.connections = Object.fromEntries(chosen.map(([tool, account]) => [tool, { connection_id: account }]));
      }
      const earlier = steps.slice(0, index);
      const items = itemsOf(step);
      return {
        key: step.key.trim(),
        agent_id: step.agentId,
        goal: step.goal.trim(),
        config,
        acceptance: {},
        waits_for: step.waitsFor.filter((key) => earlier.some((other) => other.key === key)),
        inputs: step.inputs.flatMap((key) => {
          const from = earlier.find((other) => other.key === key && other.output.trim());
          return from ? [{ step: from.key, path: from.output.trim() }] : [];
        }),
        outputs: step.output.trim() ? [step.output.trim()] : [],
        ...(step.coordinates.length > 0 ? { coordinates: step.coordinates.filter((key) => step.waitsFor.includes(key)) } : {}),
        ...(step.items !== undefined ? { fan_out: { items, max_items: Math.max(step.maxItems ?? items.length, items.length) } } : {}),
      };
    }),
    limits,
  };
}

function firstDraft(agents: CoreAgent[]): StepDraft[] {
  const has = (id: string) => agents.some((agent) => agent.agent_id === id);
  const reader = has("delego/investigator") ? "delego/investigator" : (agents[0]?.agent_id ?? "");
  const steps: StepDraft[] = [
    { key: "read", agentId: reader, goal: "How did revenue develop in Q3? Write an evidence report.", waitsFor: [], coordinates: [], inputs: [], output: "reports/read.json", dataClass: "INTERNAL" },
  ];
  if (has("delego/coordinator")) {
    steps.push({ key: "check", agentId: "delego/coordinator", goal: "Check the earlier step's report against its question and its sources.", waitsFor: ["read"], coordinates: ["read"], inputs: [], output: "", dataClass: "INTERNAL" });
  }
  return steps;
}

function toggled(list: string[], item: string, on: boolean): string[] {
  return on ? [...list.filter((x) => x !== item), item] : list.filter((x) => x !== item);
}

/** A plan written in a form, saved as a draft (version 1); nothing runs until a run is approved. */
function PlanForm({
  agents,
  accounts,
  connectors,
  onAdded,
}: {
  agents: CoreAgent[];
  accounts: AccountView[];
  connectors: ConnectorView[];
  onAdded: (outcome: string) => void;
}) {
  const models = useModels();
  const [name, setName] = useState("Read, then check");
  const [steps, setSteps] = useState<StepDraft[]>(() => firstDraft(agents));
  const [modelKey, setModelKey] = useState("");
  const [modelCalls, setModelCalls] = useState(80);
  const [totalTokens, setTotalTokens] = useState(2000000);
  const [reworkRounds, setReworkRounds] = useState(1);
  const [minutes, setMinutes] = useState(60);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const choice = models.models.find((model) => `${model.provider}/${model.model}` === modelKey) ?? models.models[0];
  const change = (index: number, patch: Partial<StepDraft>) => setSteps((all) => all.map((step, i) => (i === index ? { ...step, ...patch } : step)));
  const unchosen = stepsWithoutAccount(steps, agents, connectors);
  const save = () => {
    setBusy(true);
    setProblem(null);
    const definition = planDefinition(name, steps, agents, choice, { model_calls: modelCalls, total_tokens: totalTokens, rework_rounds: reworkRounds, deadline_ms: minutes * 60000 });
    call("plan_add", { plan: definition })
      .then(() => onAdded(`Saved as a draft: approve a run of ${name.trim()} to start it.`))
      .catch((error: unknown) => setProblem(`Not saved: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card stack" aria-label="New plan">
      <h3 className="block-title">New plan</h3>
      <label className="field">
        <span>Plan name</span>
        <input value={name} onChange={(event) => setName(event.target.value)} maxLength={80} disabled={busy} />
      </label>
      {steps.map((step, index) => {
        const agent = agents.find((candidate) => candidate.agent_id === step.agentId);
        const earlier = steps.slice(0, index);
        const moves = agent?.tools.some((tool) => tool.tool_id === "plan.rework") ?? false;
        // M6 T6.6: only a step whose tools stay up to R2 may run once for each item.
        const fans = agent !== undefined && !["R3", "R4"].includes(agent.max_class) && step.coordinates.length === 0;
        return (
          <fieldset key={index} className="stack" aria-label={`Step ${index + 1}`}>
            <legend>{`Step ${index + 1}`}</legend>
            <label className="field">
              <span>{`Step ${index + 1} key (a-z, 0-9 and hyphens)`}</span>
              <input value={step.key} onChange={(event) => change(index, { key: event.target.value })} maxLength={40} disabled={busy} />
            </label>
            <label className="field">
              <span>{`Step ${index + 1} agent`}</span>
              <select value={step.agentId} onChange={(event) => change(index, { agentId: event.target.value })} disabled={busy}>
                {agents.map((candidate) => (
                  <option key={candidate.agent_id} value={candidate.agent_id}>
                    {`${candidate.name}: ${candidate.role} (${effectText(candidate.max_class)})`}
                  </option>
                ))}
              </select>
            </label>
            {agent && <p className="small muted">{`It may use: ${agent.tools.map((tool) => `${tool.tool_id} (${effectText(tool.class)})`).join(", ")}.`}</p>}
            {step.items === undefined &&
              accountConnectors(agent, connectors).map((connector) => {
                const fitting = accounts.filter((account) => account.connector === connector.connector);
                return fitting.length === 0 ? (
                  <p key={connector.tool} className="small">{`It acts on an account of ${connector.label}: add one in Connections, Accounts, then choose it here.`}</p>
                ) : (
                  <label key={connector.tool} className="field">
                    <span>{`Step ${index + 1} account for ${connector.tool}`}</span>
                    <select value={step.accounts?.[connector.tool] ?? ""} onChange={(event) => change(index, { accounts: { ...(step.accounts ?? {}), [connector.tool]: event.target.value } })} disabled={busy}>
                      <option value="">Choose an account</option>
                      {fitting.map((account) => (
                        <option key={account.account_id} value={account.account_id}>
                          {`${account.name}: ${account.connector_label}, ${account.destination}`}
                        </option>
                      ))}
                    </select>
                  </label>
                );
              })}
            {step.items === undefined && accountConnectors(agent, connectors).length > 0 && (
              <p className="small muted">Each of its actions there still asks you, in a Windows confirmation that names the account and the exact version.</p>
            )}
            <label className="field">
              <span>{`Step ${index + 1} task`}</span>
              <textarea value={step.goal} onChange={(event) => change(index, { goal: event.target.value })} rows={2} maxLength={4000} disabled={busy} />
            </label>
            {earlier.length > 0 && (
              <div className="small grant-pick" role="group" aria-label={`Step ${index + 1} waits for`}>
                <span>Waits for:</span>
                {earlier.map((other) => (
                  <label key={other.key}>
                    <input type="checkbox" checked={step.waitsFor.includes(other.key)} disabled={busy} onChange={(event) => change(index, { waitsFor: toggled(step.waitsFor, other.key, event.target.checked) })} /> {other.key}
                  </label>
                ))}
              </div>
            )}
            {earlier.some((other) => other.output.trim()) && (
              <div className="small grant-pick" role="group" aria-label={`Step ${index + 1} takes`}>
                <span>Takes the output of:</span>
                {earlier
                  .filter((other) => other.output.trim())
                  .map((other) => (
                    <label key={other.key}>
                      <input type="checkbox" checked={step.inputs.includes(other.key)} disabled={busy} onChange={(event) => change(index, { inputs: toggled(step.inputs, other.key, event.target.checked) })} />{" "}
                      {other.items !== undefined ? `${other.key} (${other.output.trim()}, each item's)` : `${other.key} (${other.output.trim()})`}
                    </label>
                  ))}
              </div>
            )}
            {moves && step.waitsFor.length > 0 && (
              <div className="small grant-pick" role="group" aria-label={`Step ${index + 1} checks`}>
                <span>Checks, as their coordinator:</span>
                {step.waitsFor.map((key) => (
                  <label key={key}>
                    <input type="checkbox" checked={step.coordinates.includes(key)} disabled={busy} onChange={(event) => change(index, { coordinates: toggled(step.coordinates, key, event.target.checked) })} /> {key}
                  </label>
                ))}
              </div>
            )}
            {fans && (
              <label className="small">
                <input
                  type="checkbox"
                  checked={step.items !== undefined}
                  disabled={busy}
                  onChange={(event) =>
                    change(
                      index,
                      event.target.checked
                        ? { items: "", maxItems: 3, output: step.output.includes("{n}") ? step.output : `reports/${step.key.trim() || "step"}-{n}.json` }
                        : { items: undefined, maxItems: undefined, output: step.output.replace("-{n}", "").replace("{n}", "") },
                    )
                  }
                />{" "}
                {`Step ${index + 1} runs once for each item`}
              </label>
            )}
            {step.items !== undefined && (
              <>
                <label className="field">
                  <span>{`Step ${index + 1} items, one per line (each its own task, at most 3 at once)`}</span>
                  <textarea value={step.items} onChange={(event) => change(index, { items: event.target.value })} rows={3} disabled={busy} />
                </label>
                <label className="field">
                  <span>{`Step ${index + 1} at most this many items, with those its coordinator adds`}</span>
                  <input type="number" min={1} max={12} value={step.maxItems ?? 3} onChange={(event) => change(index, { maxItems: Number(event.target.value) })} disabled={busy} />
                </label>
                <p className="small muted">Its output path names each item with {"{n}"}: item 2 owns the path with 2 in its place.</p>
              </>
            )}
            <label className="field">
              <span>{`Step ${index + 1} owns (an output path; empty for none)`}</span>
              <input value={step.output} onChange={(event) => change(index, { output: event.target.value })} maxLength={200} disabled={busy} />
            </label>
            <label className="field">
              <span>{`Step ${index + 1} data it may read`}</span>
              <select value={step.dataClass} onChange={(event) => change(index, { dataClass: event.target.value })} disabled={busy}>
                {["PUBLIC", "INTERNAL", "CONFIDENTIAL"].map((cls) => (
                  <option key={cls} value={cls}>
                    {dataClassText(cls)}
                  </option>
                ))}
              </select>
            </label>
            {steps.length > 1 && (
              <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => setSteps((all) => all.filter((_, i) => i !== index))}>
                {`Remove step ${index + 1}`}
              </button>
            )}
          </fieldset>
        );
      })}
      {steps.length < 12 && (
        <button
          type="button"
          className="btn"
          disabled={busy}
          onClick={() => setSteps((all) => [...all, { key: `step-${all.length + 1}`, agentId: agents[0]?.agent_id ?? "", goal: "", waitsFor: all.length > 0 ? [all[all.length - 1].key] : [], coordinates: [], inputs: [], output: `reports/step-${all.length + 1}.json`, dataClass: "INTERNAL" }])}
        >
          Add a step
        </button>
      )}
      <label className="field">
        <span>Model for its steps</span>
        <select value={choice ? `${choice.provider}/${choice.model}` : ""} onChange={(event) => setModelKey(event.target.value)} disabled={busy}>
          {models.models.length === 0 && <option value="">No model enabled: add one in Connections</option>}
          {models.models.map((model) => (
            <option key={`${model.provider}/${model.model}`} value={`${model.provider}/${model.model}`}>
              {`${model.model} of ${model.provider}${model.locality ? `, ${localitiesText([model.locality])}` : ""}`}
            </option>
          ))}
        </select>
      </label>
      <p className="small muted">Each run of a step is given its agent's own limits from what the plan has left. A run holds them while it runs and gives back what it did not use when it ends. Each rework round needs room for the step and its coordinator to run again.</p>
      <label className="field">
        <span>Model calls across its steps</span>
        <input type="number" min={1} value={modelCalls} onChange={(event) => setModelCalls(Number(event.target.value))} disabled={busy} />
      </label>
      <label className="field">
        <span>Tokens across its steps</span>
        <input type="number" min={1} value={totalTokens} onChange={(event) => setTotalTokens(Number(event.target.value))} disabled={busy} />
      </label>
      <label className="field">
        <span>Rework rounds</span>
        <input type="number" min={0} max={3} value={reworkRounds} onChange={(event) => setReworkRounds(Number(event.target.value))} disabled={busy} />
      </label>
      <label className="field">
        <span>Minutes it may take</span>
        <input type="number" min={1} value={minutes} onChange={(event) => setMinutes(Number(event.target.value))} disabled={busy} />
      </label>
      <div className="row form-foot">
        <button
          type="button"
          className="btn btn-primary"
          disabled={busy || !name.trim() || unchosen.length > 0 || steps.some((step) => !step.key.trim() || !step.goal.trim() || (step.items !== undefined && itemsOf(step).length === 0))}
          onClick={save}
        >
          Save the plan as a draft
        </button>
      </div>
      {unchosen.length > 0 && <p className="small">{`Choose an account for ${unchosen.length === 1 ? "step" : "steps"} ${unchosen.join(", ")} first: ${unchosen.length === 1 ? "its agent acts" : "their agents act"} on one.`}</p>}
      <p className="small muted">Nothing runs until you approve a run of it in the Windows confirmation. Plans run only while Delego runs.</p>
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

/** The plans part of Workflows: each plan at its latest version, with its latest runs. */
export function PlansPart({ agents, onOpenRun, onPropose }: { agents: CoreAgent[]; onOpenRun: (runId: string) => void; onPropose?: () => void }) {
  const listing = usePolled<{ plans: PlanSummaryView[]; runs: PlanRunView[] }>("plan_list");
  // M6 T6.9: the accounts a step may act on, and which tool acts on each connector's.
  const known = usePolled<{ accounts: AccountView[]; connectors: ConnectorView[] }>("account_list");
  const accounts = known.value?.accounts ?? [];
  const [adding, setAdding] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const byId = new Map(agents.map((agent) => [agent.agent_id, agent]));
  const plans = listing.value?.plans ?? [];
  const changed = (text: string) => {
    setOutcome(text);
    setAdding(false);
    listing.reload();
  };
  return (
    <section className="stack" aria-labelledby="plans-title">
      <div className="row">
        <h3 id="plans-title" className="block-title grow">
          Plans
        </h3>
        {onPropose && agents.some((agent) => agent.agent_id === "delego/planner") && (
          <button type="button" className="btn btn-quiet" onClick={onPropose}>
            Propose a plan…
          </button>
        )}
        <button type="button" className="btn" onClick={() => setAdding((on) => !on)} aria-expanded={adding}>
          New plan…
        </button>
      </div>
      <p className="small muted">A plan runs agents' tasks in order, once each, or once for each item of a list; a coordinator step checks the others' work. Work passes between steps only as exact, checked versions. The Planner can propose one from your goal; you check it and save it as a draft.</p>
      {listing.problem && <p role="alert">{`The plans could not be read: ${listing.problem}`}</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {adding && agents.length > 0 && <PlanForm agents={agents} accounts={accounts} connectors={known.value?.connectors ?? []} onAdded={changed} />}
      {listing.value && plans.length === 0 && !adding && <p className="muted">No plan yet.</p>}
      {plans.map((summary) => (
        <PlanCard key={summary.plan_id} summary={summary} agents={byId} accounts={accounts} onChanged={(text) => setOutcome(text)} onOpenRun={onOpenRun} />
      ))}
    </section>
  );
}
