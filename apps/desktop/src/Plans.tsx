import { ListChecks, Workflow } from "lucide-react";
import { useState } from "react";
import { useModels } from "./Assign";
import { type AccountView, type ConnectorView, call, type ContentDeleted, type CoreAgent, type MemoryItemView, type PlanIssueView, type PlanItemView, type PlanLimitsView, type PlanMoveView, type PlanNoteView, type PlanOriginView, type PlanProposalView, type PlanRunStepView, type PlanRunView, type PlanStepView, type PlanSummaryView, type PlanView, type SourceShown, type SourceView, type SyncView } from "./core";
import { usePolled } from "./poll";
import { syncWords } from "./Sources";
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
/** What a plan run's page says once its notes were deleted under retention (M7 T7.9). */
export function notesDeletedText(deleted: ContentDeleted): string {
  return `Its notes were deleted on ${localTime(deleted.deleted_at_ms)}, ${deleted.rule_days} days after it ended (Settings → Engine → Retention).`;
}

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
    plural(limits.total_tokens, "token", "tokens"),
    plural(limits.rework_rounds, "rework round", "rework rounds"),
    plural(minutes, "minute", "minutes"),
  ].join(", ");
}

/** A plan run still open at or past its deadline, in words (M7 T7.2, found in W4 live): when it
 * passed. No step of it starts after it (ADR-034's limits) and Core refuses a retry, so the person
 * can only stop it. Nothing for a run before its deadline or one that ended. */
export function deadlineWords(run: Pick<PlanRunView, "status" | "deadline_at_ms">, now: number): string | null {
  if ((run.status === "RUNNING" || run.status === "WAITING") && now >= run.deadline_at_ms) {
    return `Its deadline passed at ${localTime(run.deadline_at_ms)}: no step of it starts again. Stop it to end it.`;
  }
  return null;
}

/** The plan runs that need the person (M7 T7.2): each that waits for them, and each still open
 * past its deadline, in Core's order. */
export function plansNeedingYou(runs: PlanRunView[], now: number): PlanRunView[] {
  return runs.filter((run) => run.status === "WAITING" || deadlineWords(run, now) !== null);
}

/** What a plan run that needs the person says in the Control room (M7 T7.2): why it waits, in
 * Core's words, and when its deadline passed. */
export function planNeedsText(run: PlanRunView, name: string, now: number): string {
  const waits = run.status === "WAITING" ? `"${name}" waits for you: ${run.status_reason ?? "a step needs your decision"}.` : `"${name}" runs past its deadline.`;
  const deadline = deadlineWords(run, now);
  return deadline ? `${waits} ${deadline}` : waits;
}

/** The step (or item) of a plan run a task's run is the latest run of (M7 T7.2). */
export type StepOfRun = { planRun: PlanRunView; step: string; item: number | null; status: string; reason: string | null };

/** The plan step a run is the latest run of, from the plan runs Core listed (M7 T7.2): its
 * step's, or its item's for a fan-out step. An earlier try is not: its step's status is its
 * latest run's. Null for a run of no listed plan run. */
export function planStepOfRun(runId: string, runs: PlanRunView[]): StepOfRun | null {
  for (const planRun of runs) {
    for (const step of planRun.steps) {
      for (const item of step.items ?? []) {
        if (item.runs.length > 0 && item.runs[item.runs.length - 1] === runId) {
          return { planRun, step: step.key, item: item.item, status: item.status, reason: item.reason };
        }
      }
      if ((step.items ?? []).length === 0 && step.runs.length > 0 && step.runs[step.runs.length - 1] === runId) {
        return { planRun, step: step.key, item: null, status: step.status, reason: step.reason };
      }
    }
  }
  return null;
}

/** What a task's row says of its plan step (M7 T7.2, found in W4 live): that it failed, from the
 * plan run's record, even when the run itself ended normally (a check by code that did not pass,
 * an output it did not write); nothing for a step that did not fail. */
export function failedStepLine(found: StepOfRun | null, planName: string): string | null {
  if (!found || found.status !== "FAILED") {
    return null;
  }
  const which = found.item !== null ? `${found.step}, item ${found.item},` : found.step;
  return `Step ${which} of the plan "${planName}" failed: ${found.reason ?? "no reason given"}`;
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

/** A version's name wherever the window names it (T7.2's independent reviews): the person's own
 * name, or Delego's words when a model wrote it: a proposed version's, or one the person kept word
 * for word from a proposal (`name_by`, from Core). A model's name is shown only in the untrusted
 * voice, never as a card's, a button's or a list's name. */
export function versionName(plan: PlanView): string {
  if (plan.origin) {
    return `A plan ${proposerWords(plan.origin)} proposed`;
  }
  return plan.name_by ? `A plan ${proposerWords(plan.name_by)} proposed, changed by you` : plan.name;
}

/** What the window says when the person saves a planning agent's proposal as a draft (M6 T6.7):
 * the version in Delego's words, never the name its model wrote (T7.2's third independent review,
 * finding 2). */
export function proposalSavedWords(plan: PlanView): string {
  return `Saved as a draft: ${versionName(plan)}, version ${plan.version}. Check its steps in Workflows, then approve a run of it.`;
}

/** A plan's name wherever the window names the plan (T7.2's independent reviews, first, finding 1;
 * second, finding 3): its newest version that is not a coordinator's (`runnableVersions`, which
 * Core's `plan.get` always gives), by `versionName`. Never the latest version's name as such,
 * which a coordinator's model may have written. Null until the versions are read. */
export function planCardName(versions: PlanView[]): string | null {
  const base = runnableVersions(versions)[0];
  return base ? versionName(base) : null;
}

/** The words of the person's own version that are still, word for word, a proposal's (T7.2's
 * independent review, finding 2), as Core says (`name_by`, each step's `goal_by` and
 * `items_by`): "its name (the Planner's); step read's task (the Planner's)". Null when there are
 * none, or when the version itself was proposed (its origin says so). */
export function keptWords(plan: PlanView): string | null {
  if (plan.origin) {
    return null;
  }
  const whose = (origin: PlanOriginView) => `${proposerWords(origin) ?? "an agent"}'s`;
  const kept: string[] = [];
  if (plan.name_by) {
    kept.push(`its name (${whose(plan.name_by)})`);
  }
  for (const step of plan.steps) {
    if (step.goal_by) {
      kept.push(`step ${step.key}'s task (${whose(step.goal_by)})`);
    }
    if (step.items_by) {
      kept.push(`step ${step.key}'s items (${whose(step.items_by)})`);
    }
  }
  return kept.length > 0 ? kept.join("; ") : null;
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
  // M9 T9.9: the documents are named only when the plan starts, from the sync chosen then.
  if (fanOut.from_sync) {
    return `Once for each document a sync added, changed or brought back (at most ${fanOut.max_items}), at most 3 at once. You choose the sync when you start the plan`;
  }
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
  // M6 T6.7: a proposed version's step tasks are a model's words. T7.2's independent review
  // (finding 2): so are a task or items the person kept word for word from a proposal (Core's
  // `goal_by` and `items_by`).
  const modelOf = (origin: PlanOriginView | undefined) => (origin ? (origin.by === "PLANNER" ? "the Planner's model" : `step ${origin.step ?? "?"}'s model`) : null);
  return (
    <ol className="stack plan-steps" aria-label={`The steps of ${versionName(plan)}`}>
      {plan.steps.map((step, index) => {
        const model = step.config.model as { provider: string; model: string } | undefined;
        const coordinates = step.coordinates ?? [];
        const acts = stepAccountWords(step, accounts);
        const proposedBy = modelOf(step.goal_by ?? plan.origin);
        const itemsBy = step.fan_out?.from_sync ? null : modelOf(step.items_by ?? plan.origin);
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
                ...(step.fan_out && !itemsBy ? ([["Runs", fanOutWords(step.fan_out)]] as [string, string][]) : []),
                ...(step.fan_out && itemsBy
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
            {itemsBy && step.fan_out && <Untrusted source={`its items, written by ${itemsBy}`}>{step.fan_out.items.join("\n")}</Untrusted>}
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
      {/* "plan": the ledger's ITEMS_OF_THE_PLAN, a key no step may take; "sync:<id>" (M9 T9.8):
          a sync's, a repository's text; any other is a coordinator's. */}
      {item.added_by === "plan" ? (
        <span className="small">{item.text}</span>
      ) : item.added_by.startsWith("sync:") ? (
        <Untrusted source="a document a sync added or changed">{item.text}</Untrusted>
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
  now = Date.now(),
}: {
  plan: PlanView | undefined;
  run: PlanRunView;
  busy: boolean;
  /** The time its deadline is compared with (M7 T7.2); now, unless a test says otherwise. */
  now?: number;
  onStop: () => void;
  onRetry: (step: string) => void;
  onOpenRun: (runId: string) => void;
  /** M6 T6.8: the person proposes an observation as memory; it only proposes. */
  onProposeNote?: (seq: number) => void;
}) {
  const status = planRunWords(run);
  // T7.2's second independent review (finding 2): the run is named as its version is, never by a
  // name a model wrote.
  const planName = plan ? versionName(plan) : "a plan";
  const coordinatorOf = (step: string): string => plan?.steps.find((candidate) => (candidate.coordinates ?? []).includes(step))?.key ?? "the coordinator";
  const issues = run.issues ?? [];
  const moves = run.moves ?? [];
  const notes = run.notes ?? [];
  const open = run.status === "RUNNING" || run.status === "WAITING";
  // M7 T7.2: past its deadline no step starts again and Core refuses a retry.
  const deadline = deadlineWords(run, now);
  const actions = (
    <>
      {open && (
        <button type="button" className="btn btn-quiet" disabled={busy} onClick={onStop} aria-label={`Stop this run of ${planName}`}>
          Stop
        </button>
      )}
      {run.status === "WAITING" &&
        deadline === null &&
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
    <DelegoCard label={`Run of ${planName}, version ${run.version}, started ${localTime(run.started_at_ms)}`} icon={ListChecks} tone={status.tone === "warn" ? "warn" : "plain"} aside={<Pill tone={status.tone}>{status.words}</Pill>} actions={actions}>
      <Facts
        rows={[
          ["Approved", run.approved_by],
          ["Ends at the latest", localTime(run.deadline_at_ms)],
          ...(run.ended_at_ms !== null ? ([["Ended", localTime(run.ended_at_ms)]] as [string, string][]) : []),
        ]}
      />
      {deadline && <p className="warning">{deadline}</p>}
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
      {run.notes_deleted && <p className="small muted">{notesDeletedText(run.notes_deleted)}</p>}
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

/** The ended syncs of a source that gave documents to work on, newest first: Core refuses one
 * that runs, or that added, changed or brought back none. */
export function syncsToTake(syncs: SyncView[]): SyncView[] {
  return syncs.filter((sync) => sync.status !== "RUNNING" && ["NEW", "VERSION", "BACK"].some((change) => (sync.changes[change] ?? 0) > 0));
}

/** The syncs of one source to choose from. */
function SyncOptions({ sourceId, chosen, onChoose, busy }: { sourceId: string; chosen: string; onChoose: (syncId: string) => void; busy: boolean }) {
  const read = usePolled<SourceShown>("source_get", { sync_source_id: sourceId });
  const syncs = syncsToTake(read.value?.syncs ?? []);
  if (read.problem) {
    return <p role="alert">{`Its syncs could not be read: ${read.problem}`}</p>;
  }
  if (read.value && syncs.length === 0) {
    return <p className="small muted">None of its latest syncs added or changed a document.</p>;
  }
  return (
    <label className="field">
      <span>Sync to take documents from</span>
      <select value={chosen} onChange={(event) => onChoose(event.target.value)} disabled={busy}>
        <option value="">Choose a sync</option>
        {syncs.map((sync) => (
          <option key={sync.sync_id} value={sync.sync_id}>
            {`${syncWords(sync)} (${localTime(sync.ended_at_ms ?? sync.started_at_ms)})`}
          </option>
        ))}
      </select>
    </label>
  );
}

/** M9 T9.9 (Silviu, 21 Dec 2026): the sync whose documents a plan's fan-out runs for, chosen by
 * the person each time the plan starts, never by Delego: the native confirmation lists them. */
function SyncChoice({ version, chosen, onChoose, busy }: { version: number; chosen: string; onChoose: (syncId: string) => void; busy: boolean }) {
  const listing = usePolled<{ sources: SourceView[] }>("source_list");
  const [sourceId, setSourceId] = useState("");
  const sources = listing.value?.sources ?? [];
  return (
    <div className="assign-cols" role="group" aria-label={`What version ${version} works on`}>
      {listing.problem && <p role="alert">{`The sources could not be read: ${listing.problem}`}</p>}
      {listing.value && sources.length === 0 && <p className="small">This plan works on what a sync changed: add a source in Connections, Sources first.</p>}
      {sources.length > 0 && (
        <label className="field">
          <span>Source to take documents from</span>
          <select
            value={sourceId}
            onChange={(event) => {
              setSourceId(event.target.value);
              onChoose("");
            }}
            disabled={busy}
          >
            <option value="">Choose a source</option>
            {sources.map((source) => (
              <option key={source.sync_source_id} value={source.sync_source_id}>
                {source.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {sourceId && <SyncOptions key={sourceId} sourceId={sourceId} chosen={chosen} onChoose={onChoose} busy={busy} />}
    </div>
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
  onRun: (syncId?: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  // M9 T9.9: a plan that takes items from a sync starts only with one the person chose.
  const fromSync = plan.steps.some((step) => step.fan_out?.from_sync);
  const [syncId, setSyncId] = useState("");
  const by = proposerWords(plan.origin);
  // T7.2's independent review (finding 2): the person's version that keeps a proposal's words.
  const kept = keptWords(plan);
  const nameBy = plan.origin ? null : proposerWords(plan.name_by);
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
      {kept && (
        <div className="stack" role="note" aria-label="Words a model proposed">
          <p className="small">{`Version ${plan.version} is yours, changed from a proposed version. Kept word for word, so a model's words: ${kept}.`}</p>
          {plan.name_by && <Untrusted source={`its name, written by ${nameBy ?? "an agent"}`}>{plan.name}</Untrusted>}
        </div>
      )}
      <PlanSteps plan={plan} agents={agents} accounts={accounts} />
      <Facts rows={[["Limits across its steps", limitsWords(plan.limits)]]} />
      {fromSync && <SyncChoice version={plan.version} chosen={syncId} onChoose={setSyncId} busy={busy} />}
      <div className="row form-foot">
        <button type="button" className="btn btn-primary" disabled={busy || (fromSync && syncId === "")} onClick={() => onRun(fromSync ? syncId : undefined)} aria-label={by ? `Approve and run version ${plan.version}, proposed by ${by}…` : nameBy ? `Approve and run version ${plan.version}, its name written by ${nameBy}…` : `Approve and run “${plan.name}”…`}>
          {by || nameBy ? `Approve and run version ${plan.version}…` : "Approve and run…"}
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
  agentList,
  accounts,
  connectors,
  onChanged,
  onOpenRun,
}: {
  summary: PlanSummaryView;
  agents: Map<string, CoreAgent>;
  agentList: CoreAgent[];
  accounts: AccountView[];
  connectors: ConnectorView[];
  onChanged: (outcome: string) => void;
  onOpenRun: (runId: string) => void;
}) {
  const shown = usePolled<{ versions: PlanView[]; runs: PlanRunView[] }>("plan_get", { plan_id: summary.plan_id });
  const [busy, setBusy] = useState(false);
  // M7 T7.2 (found in W4 live): the window changes a plan into its next version.
  const [changing, setChanging] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const versions = shown.value?.versions ?? [];
  const runnable = runnableVersions(versions);
  const base = runnable[0];
  // A plan the Planner proposed is named by Delego, never by its model's name; the summary's
  // name is the latest version's, which a coordinator's model may have written (T7.2's second
  // independent review, finding 3), so not even while the versions are read.
  const name = planCardName(versions) ?? "A plan";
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
        {base && (
          <button type="button" className="btn btn-quiet" onClick={() => setChanging((on) => !on)} aria-expanded={changing} aria-label={`Change the plan ${name}…`}>
            Change this plan…
          </button>
        )}
      </div>
      {changing && base && notInTheForm(base) !== null && <p className="small">{`This version cannot be changed in the window: ${notInTheForm(base)}.`}</p>}
      {changing && base && notInTheForm(base) === null && (
        <PlanForm
          agents={agentList}
          accounts={accounts}
          connectors={connectors}
          from={{ planId: summary.plan_id, plan: base }}
          onAdded={(text) => {
            setChanging(false);
            onChanged(text);
            shown.reload();
          }}
        />
      )}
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
          onRun={(syncId) => act("plan_start", { plan_id: summary.plan_id, version: version.version, ...(syncId ? { sync_id: syncId } : {}) }, `Started: version ${version.version} runs its steps in order.`)}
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
  /** M9 T9.9: its items are the documents of the sync chosen when the plan starts; none here. */
  fromSync?: boolean;
  /** M6 T6.9: the account chosen for each tool of its agent that acts on one, by tool id. */
  accounts?: Record<string, string>;
  /** M7 T7.2: for a step of a version being changed, its agent, config and acceptance as that
   * version recorded them: what the form does not show (its limits, what `ctl` wrote) is kept
   * unless the step is given another agent. */
  kept?: { agentId: string; config: Record<string, unknown>; acceptance: unknown };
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

/** The most items one fan-out step runs for, as Core allows. */
const FAN_OUT_MAX = 12;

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
      // M7 T7.2: a changed version keeps its step's config beyond the form's fields, unless the
      // step was given another agent; the accounts are the form's choice either way.
      const kept = step.kept && step.kept.agentId === step.agentId ? step.kept : undefined;
      const config: Record<string, unknown> = kept
        ? { ...kept.config, data_class: step.dataClass }
        : { data_class: step.dataClass, ask_user: false, ...(agent ? { budgets: agent.limits } : {}) };
      delete config.connections;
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
        acceptance: kept ? kept.acceptance : {},
        waits_for: step.waitsFor.filter((key) => earlier.some((other) => other.key === key)),
        inputs: step.inputs.flatMap((key) => {
          const from = earlier.find((other) => other.key === key && other.output.trim());
          return from ? [{ step: from.key, path: from.output.trim() }] : [];
        }),
        outputs: step.output.trim() ? [step.output.trim()] : [],
        ...(step.coordinates.length > 0 ? { coordinates: step.coordinates.filter((key) => step.waitsFor.includes(key)) } : {}),
        ...(step.items !== undefined
          ? { fan_out: step.fromSync ? { items: [], max_items: step.maxItems ?? FAN_OUT_MAX, from_sync: true } : { items, max_items: Math.max(step.maxItems ?? items.length, items.length) } }
          : {}),
      };
    }),
    limits,
  };
}

function modelOf(config: Record<string, unknown>): { provider: string; model: string } | undefined {
  const model = config.model as { provider?: unknown; model?: unknown } | undefined;
  return model && typeof model.provider === "string" && typeof model.model === "string" ? { provider: model.provider, model: model.model } : undefined;
}

/** Why the plan form cannot show a version as it is, or null when it can (M7 T7.2): the form
 * gives each step one output, takes an earlier step's output whole, and one model for every step.
 * A version it cannot show is not changed in the window, so the form never changes what it does
 * not show. */
export function notInTheForm(plan: PlanView): string | null {
  for (const [index, step] of plan.steps.entries()) {
    if (step.outputs.length > 1) {
      return `step ${step.key} owns more than one output`;
    }
    const earlier = plan.steps.slice(0, index);
    if (step.waits_for.some((key) => !earlier.some((other) => other.key === key))) {
      return `step ${step.key} waits for a step after it`;
    }
    for (const input of step.inputs) {
      const from = earlier.find((other) => other.key === input.step);
      if (!from || from.outputs[0] !== input.path) {
        return `step ${step.key} takes ${input.path}, not the output of ${input.step}`;
      }
    }
  }
  const models = new Set(plan.steps.map((step) => JSON.stringify(modelOf(step.config) ?? null)));
  if (models.size > 1) {
    return "its steps use different models";
  }
  return null;
}

/** A version in the plan form (M7 T7.2): its name, steps, model and limits, each step as the form
 * shows it, with what the form does not show kept. Saved unchanged, it is the same plan. */
export function draftOf(plan: PlanView): { name: string; steps: StepDraft[]; model: { provider: string; model: string } | undefined; limits: PlanLimitsView } {
  const steps = plan.steps.map((step): StepDraft => {
    const bindings = (step.config.connections ?? {}) as Record<string, { connection_id?: string }>;
    return {
      key: step.key,
      agentId: step.agent_id,
      goal: step.goal,
      waitsFor: [...step.waits_for],
      coordinates: [...(step.coordinates ?? [])],
      inputs: step.inputs.map((input) => input.step),
      output: step.outputs[0] ?? "",
      dataClass: typeof step.config.data_class === "string" ? step.config.data_class : "INTERNAL",
      ...(step.fan_out ? { items: step.fan_out.items.join("\n"), maxItems: step.fan_out.max_items, ...(step.fan_out.from_sync ? { fromSync: true } : {}) } : {}),
      accounts: Object.fromEntries(Object.entries(bindings).flatMap(([tool, binding]) => (binding.connection_id ? [[tool, binding.connection_id]] : []))),
      kept: { agentId: step.agent_id, config: step.config, acceptance: step.acceptance },
    };
  });
  return { name: plan.name, steps, model: plan.steps.length > 0 ? modelOf(plan.steps[0].config) : undefined, limits: { ...plan.limits } };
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

/** A plan written in a form, saved as a draft (version 1); nothing runs until a run is approved.
 * M7 T7.2: given `from`, a version of a plan, the form opens it as it is and saves the plan's next
 * version, a draft, checked by Core as `plan update` is; running it still needs its native
 * confirmation. */
function PlanForm({
  agents,
  accounts,
  connectors,
  onAdded,
  from,
}: {
  agents: CoreAgent[];
  accounts: AccountView[];
  connectors: ConnectorView[];
  onAdded: (outcome: string) => void;
  from?: { planId: string; plan: PlanView };
}) {
  const models = useModels();
  const [draft] = useState(() => (from ? draftOf(from.plan) : null));
  const keptModel = draft?.model;
  const keptKey = keptModel ? `${keptModel.provider}/${keptModel.model}` : "";
  const [name, setName] = useState(draft?.name ?? "Read, then check");
  const [steps, setSteps] = useState<StepDraft[]>(() => draft?.steps ?? firstDraft(agents));
  const [modelKey, setModelKey] = useState(keptKey);
  const [modelCalls, setModelCalls] = useState(draft?.limits.model_calls ?? 80);
  const [totalTokens, setTotalTokens] = useState(draft?.limits.total_tokens ?? 2000000);
  const [reworkRounds, setReworkRounds] = useState(draft?.limits.rework_rounds ?? 1);
  const [minutes, setMinutes] = useState(draft ? Math.round(draft.limits.deadline_ms / 60000) : 60);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // A changed version keeps its model unless the person chooses another; never the first one
  // listed in its place, even when its own is not enabled now.
  const found = models.models.find((model) => `${model.provider}/${model.model}` === modelKey);
  const choice = draft ? found : (found ?? models.models[0]);
  const keptMissing = keptModel !== undefined && !models.models.some((model) => `${model.provider}/${model.model}` === keptKey);
  const change = (index: number, patch: Partial<StepDraft>) => setSteps((all) => all.map((step, i) => (i === index ? { ...step, ...patch } : step)));
  const unchosen = stepsWithoutAccount(steps, agents, connectors);
  const save = () => {
    setBusy(true);
    setProblem(null);
    const definition = planDefinition(name, steps, agents, choice, { model_calls: modelCalls, total_tokens: totalTokens, rework_rounds: reworkRounds, deadline_ms: minutes * 60000 });
    const saved = from
      ? call<{ plan: PlanView }>("plan_update", { plan_id: from.planId, plan: definition }).then((answer) => `Saved as version ${answer.body.plan.version}, a draft: approve a run of it to start it.`)
      : call("plan_add", { plan: definition }).then(() => `Saved as a draft: approve a run of ${name.trim()} to start it.`);
    saved
      .then(onAdded)
      .catch((error: unknown) => setProblem(`Not saved: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const by = from ? proposerWords(from.plan.origin) : null;
  // T7.2's independent review (finding 2): what the person leaves word for word stays the
  // proposer's, as Core says when it saves the version; what they rewrite is theirs.
  const kept = from ? keptWords(from.plan) : null;
  return (
    <section className="card stack" aria-label={from ? "Change this plan" : "New plan"}>
      <h3 className="block-title">{from ? `Change this plan: a new version from version ${from.plan.version}` : "New plan"}</h3>
      {from && <p className="small muted">Saving makes the plan's next version, a draft. Runs already started go on as they were approved; nothing of the new version runs until you approve a run of it.</p>}
      {by && <p className="small warning">{`Version ${from?.plan.version} was proposed by ${by}: its name, its steps' tasks and their items are a model's words. Read each before you save. Any you leave word for word stay ${by}'s, and Delego shows them as a model's; what you rewrite is yours.`}</p>}
      {kept && <p className="small warning">{`Version ${from?.plan.version} keeps words a model proposed: ${kept}. Any you leave word for word stay a model's, and Delego shows them as such; what you rewrite is yours.`}</p>}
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
                        : { items: undefined, maxItems: undefined, fromSync: undefined, output: step.output.replace("-{n}", "").replace("{n}", "") },
                    )
                  }
                />{" "}
                {`Step ${index + 1} runs once for each item`}
              </label>
            )}
            {step.items !== undefined && (
              <>
                <label className="small">
                  <input type="checkbox" checked={step.fromSync ?? false} disabled={busy} onChange={(event) => change(index, event.target.checked ? { fromSync: true, maxItems: FAN_OUT_MAX } : { fromSync: undefined, maxItems: 3 })} />{" "}
                  {`Step ${index + 1} takes its items from a sync of a source`}
                </label>
                {step.fromSync ? (
                  <p className="small muted">Its items are the documents one sync added, changed or brought back, each its own task, at most 3 at once. You choose the sync when you start the plan, and the Windows confirmation lists them.</p>
                ) : (
                  <label className="field">
                    <span>{`Step ${index + 1} items, one per line (each its own task, at most 3 at once)`}</span>
                    <textarea value={step.items} onChange={(event) => change(index, { items: event.target.value })} rows={3} disabled={busy} />
                  </label>
                )}
                <label className="field">
                  <span>{step.fromSync ? `Step ${index + 1} at most this many documents (a sync with more is refused)` : `Step ${index + 1} at most this many items, with those its coordinator adds`}</span>
                  <input type="number" min={1} max={FAN_OUT_MAX} value={step.maxItems ?? 3} onChange={(event) => change(index, { maxItems: Number(event.target.value) })} disabled={busy} />
                </label>
                <p className="small muted">Its output path names each item with {"{n}"}: item 2 owns the path with 2 in its place. Leave it empty when its runs write no file.</p>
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
        <select value={choice ? `${choice.provider}/${choice.model}` : keptKey} onChange={(event) => setModelKey(event.target.value)} disabled={busy}>
          {models.models.length === 0 && !keptMissing && <option value="">No model enabled: add one in Connections</option>}
          {keptMissing && keptModel && <option value={keptKey}>{`${keptModel.model} of ${keptModel.provider}, as this version has it (not enabled now)`}</option>}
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
          disabled={busy || !name.trim() || unchosen.length > 0 || steps.some((step) => !step.key.trim() || !step.goal.trim() || (step.items !== undefined && !step.fromSync && itemsOf(step).length === 0))}
          onClick={save}
        >
          {from ? "Save as a new version (a draft)" : "Save the plan as a draft"}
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
        <PlanCard
          key={summary.plan_id}
          summary={summary}
          agents={byId}
          agentList={agents}
          accounts={accounts}
          connectors={known.value?.connectors ?? []}
          onChanged={(text) => {
            setOutcome(text);
            listing.reload();
          }}
          onOpenRun={onOpenRun}
        />
      ))}
    </section>
  );
}
