import { CircleHelp, CornerDownRight, Eraser, Flag, MessageSquare } from "lucide-react";
import { useEffect, useState } from "react";
import { agentName, cap, followUpAgent, followUpConfig, useCoreAgents } from "./presets";
import { useBriefFlow } from "./Assign";
import { BriefCard } from "./Brief";
import { call, type ContentDeleted, type EventView, type RunState } from "./core";
import { DelegoCard, Glyph, ModelText, Planned } from "./ui";
import type { RunData } from "./useRun";
import { TERMINAL, describe, eventWithKind, localTime, stateWords } from "./words";

// M3 T3.6b (ux.md §4.3a): the conversation beside a task. Every line comes from Core's record
// of the run: the person's assignment (the goal), the agent's words (the text of its model
// steps, labelled as written by the model), its questions (run.waiting, USER_INPUT) and the
// person's answers (run.input_provided), and how the run ended. The person answers a question
// through run.answer; after the run, a message becomes a follow-up task with the same inputs,
// through a brief Core checks. Notes to an agent while it works are not in Core yet.

type Line =
  | { kind: "you"; key: string; text: string; label: string }
  | { kind: "agent"; key: string; text: string }
  | { kind: "question"; key: string; step: string; text: string }
  | { kind: "end"; key: string; text: string }
  // M7 T7.9: the task's content was deleted under retention.
  | { kind: "deleted"; key: string; text: string };

function payload(event: EventView): Record<string, unknown> {
  return (event.payload ?? {}) as Record<string, unknown>;
}

/** What a task's page says once its content was deleted under retention (M7 T7.9). */
export function contentDeletedText(deleted: ContentDeleted): string {
  return `What the model answered, what its tools returned, its questions and your answers were deleted on ${localTime(deleted.deleted_at_ms)}, ${deleted.rule_days} days after the task ended (Settings → Engine → Retention). The task, its history, its summary and its outputs stay.`;
}

/** The conversation's lines, from the run's events in their order. */
export function linesOf(state: RunState | null, events: EventView[]): Line[] {
  const lines: Line[] = [];
  if (state) {
    lines.push({ kind: "you", key: "goal", text: state.goal, label: "You asked" });
  }
  // M7 T7.9: those events keep no payload; the line says why, where their words were.
  if (state?.content_deleted) {
    lines.push({ kind: "deleted", key: "deleted", text: contentDeletedText(state.content_deleted) });
  }
  const models = new Set<string>();
  for (const event of events) {
    const body = payload(event);
    const operation = typeof body.operation_id === "string" ? body.operation_id : "";
    if (event.kind === "operation.proposed" && body.kind === "MODEL") {
      models.add(operation);
    } else if (event.kind === "operation.succeeded" && models.has(operation)) {
      const receipt = (body.receipt ?? {}) as { text?: unknown };
      if (typeof receipt.text === "string" && receipt.text.trim() !== "") {
        lines.push({ kind: "agent", key: `m-${event.gseq}`, text: receipt.text });
      }
    } else if (event.kind === "run.waiting" && body.reason === "USER_INPUT") {
      const detail = (body.detail ?? {}) as { step_key?: unknown; question?: unknown };
      if (typeof detail.question === "string" && typeof detail.step_key === "string") {
        lines.push({ kind: "question", key: `q-${event.gseq}`, step: detail.step_key, text: detail.question });
      }
    } else if (event.kind === "run.input_provided" && typeof body.answer === "string") {
      lines.push({ kind: "you", key: `a-${event.gseq}`, text: body.answer, label: "You answered" });
    } else if (["run.succeeded", "run.failed", "run.cancelled", "run.expired"].includes(event.kind)) {
      lines.push({ kind: "end", key: `e-${event.gseq}`, text: eventWithKind(event.kind) });
    }
  }
  return lines;
}

/** The question the run waits on now, if it waits for the person's answer. */
function openQuestion(state: RunState | null): { step: string; question: string } | null {
  if (!state || state.waiting_reason !== "USER_INPUT") {
    return null;
  }
  const detail = ((state.detail ?? {}) as { detail?: { step_key?: unknown; question?: unknown } }).detail ?? {};
  return typeof detail.step_key === "string" && typeof detail.question === "string" ? { step: detail.step_key, question: detail.question } : null;
}

/** The goals of linked runs, read from Core. */
function useGoals(ids: string[]): Record<string, string> {
  const [goals, setGoals] = useState<Record<string, string>>({});
  const key = ids.join(",");
  useEffect(() => {
    let active = true;
    for (const id of key ? key.split(",") : []) {
      call<RunState>("run_get", { run_id: id })
        .then((answer) => active && setGoals((known) => ({ ...known, [id]: answer.body.goal })))
        .catch(() => {
          // Shown by id when its goal cannot be read.
        });
    }
    return () => {
      active = false;
    };
  }, [key]);
  return goals;
}

function AnswerBox({ runId, step, agent, onAnswered }: { runId: string; step: string; agent: string; onAnswered: () => void }) {
  const [answer, setAnswer] = useState("");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const send = () => {
    setBusy(true);
    setOutcome(null);
    call("run_answer", { run_id: runId, step_key: step, answer })
      .then(() => {
        setAnswer("");
        setOutcome("Answer recorded; the run goes on.");
      })
      .catch((error: unknown) => setOutcome(`Not answered: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        onAnswered();
      });
  };
  return (
    <form
      className="talk-form"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <textarea value={answer} onChange={(e) => setAnswer(e.target.value)} rows={2} maxLength={8000} aria-label={`Your answer to ${agent}`} />
      <button type="submit" className="btn btn-auth" disabled={busy || answer.trim() === ""}>
        {`Answer ${agent}`}
      </button>
      <p className="small muted full">Your answer goes to the model under the same data rules as the task's documents. It approves nothing.</p>
      {outcome && (
        <p className="small full" role="status">
          {outcome}
        </p>
      )}
    </form>
  );
}

/**
 * An agent's open question, for "Needs you" in the Control room: read from Core's record of the
 * run, the question shown as model text, answered here or in the task's conversation.
 */
export function QuestionCard({ runId, goal, agent, onOpenRun, onAnswered }: { runId: string; goal: string; agent: string; onOpenRun: (runId: string) => void; onAnswered: () => void }) {
  const [state, setState] = useState<RunState | null>(null);
  useEffect(() => {
    let active = true;
    call<RunState>("run_get", { run_id: runId })
      .then((answer) => active && setState(answer.body))
      .catch(() => {
        // The card still says which task asks; its page shows the question.
      });
    return () => {
      active = false;
    };
  }, [runId]);
  const question = openQuestion(state);
  return (
    <DelegoCard
      label={`${cap(agent)} asks you`}
      icon={CircleHelp}
      tone="auth"
      aside={`in "${goal}"`}
      actions={
        <button type="button" className="btn btn-quiet" onClick={() => onOpenRun(runId)}>
          Open its task
        </button>
      }
    >
      {question ? (
        <>
          <ModelText>
            <p className="plain ask-q">{question.question}</p>
          </ModelText>
          <AnswerBox runId={runId} step={question.step} agent={agent} onAnswered={onAnswered} />
        </>
      ) : (
        <p className="muted">Reading the question…</p>
      )}
    </DelegoCard>
  );
}

function FollowUp({ state, agent, onOpenRun }: { state: RunState; agent: string; onOpenRun: (runId: string) => void }) {
  const [message, setMessage] = useState("");
  const flow = useBriefFlow(onOpenRun);
  const core = useCoreAgents();
  const agentId = followUpAgent(state.pinned, core.byId);
  if (flow.brief) {
    return (
      <>
        <BriefCard
          brief={flow.brief.briefed}
          follows={state.goal}
          actions={
            <>
              <button type="button" className="btn btn-quiet" onClick={flow.change} disabled={flow.busy}>
                Change
              </button>
              <button
                type="button"
                className="btn btn-quiet"
                onClick={() => {
                  flow.change();
                  setMessage("");
                }}
                disabled={flow.busy}
              >
                Discard
              </button>
              <button type="button" className="btn btn-primary" onClick={flow.start} disabled={flow.busy}>
                Start
              </button>
            </>
          }
        />
        {flow.problem && <p role="alert">{flow.problem}</p>}
      </>
    );
  }
  return (
    <form
      className="talk-form"
      onSubmit={(event) => {
        event.preventDefault();
        if (agentId) {
          flow.prepare({ goal: message.trim(), acceptance: {}, config: followUpConfig(state.pinned, agentId), follows: state.run_id });
        }
      }}
    >
      <textarea
        value={message}
        onChange={(e) => setMessage(e.target.value)}
        rows={2}
        maxLength={8000}
        placeholder="Ask why, what about something else, or what to do next"
        aria-label={`Message to ${agent}`}
      />
      <button type="submit" className="btn btn-primary" disabled={flow.busy || message.trim() === "" || !agentId}>
        Prepare the brief
      </button>
      {core.loaded && !agentId && (
        <p role="alert" className="full">
          This task followed no agent defined in Core, so a follow-up cannot be given from here.
        </p>
      )}
      <p className="small muted full">{`Your message becomes a new task for ${agent} with the same inputs and limits, linked to this conversation. Nothing runs before you start it.`}</p>
      {flow.problem && (
        <p role="alert" className="full">
          {flow.problem}
        </p>
      )}
    </form>
  );
}

export function Conversation({ run, onOpenRun }: { run: RunData; onOpenRun: (runId: string) => void }) {
  const state = run.state;
  const agent = state?.pinned.agent?.name ?? agentName(state?.pinned.skill?.id);
  const lines = linesOf(state, run.events);
  const question = openQuestion(state);
  const finished = state ? TERMINAL.includes(state.status) : false;
  const linked = state ? [...(state.follows ? [state.follows] : []), ...state.follow_ups] : [];
  const goals = useGoals(linked);

  return (
    <section className="conversation" aria-labelledby="conversation-title">
      <h3 id="conversation-title" className="block-title">
        <Glyph icon={MessageSquare} size={14} />
        {`Conversation with ${agent}`}
      </h3>
      {state?.follows && (
        <button type="button" className="link small" onClick={() => onOpenRun(state.follows as string)}>
          <Glyph icon={CornerDownRight} size={13} />
          {`Follows up: ${goals[state.follows] ?? state.follows}`}
        </button>
      )}
      <ol className="thread">
        {lines.map((line) => {
          if (line.kind === "you") {
            return (
              <li key={line.key} className="msg msg-you">
                <span className="msg-by">{line.label}</span>
                <p className="plain">{line.text}</p>
              </li>
            );
          }
          if (line.kind === "agent") {
            return (
              <li key={line.key} className="msg msg-agent">
                <span className="msg-by">{cap(agent)}</span>
                <ModelText>
                  <p className="plain">{line.text}</p>
                </ModelText>
              </li>
            );
          }
          if (line.kind === "deleted") {
            return (
              <li key={line.key} className="msg msg-end">
                <Glyph icon={Eraser} size={13} />
                <span>{line.text}</span>
              </li>
            );
          }
          if (line.kind === "question") {
            const open = question?.step === line.step;
            return (
              <li key={line.key} className="msg">
                <DelegoCard label={`${cap(agent)} asks you`} icon={CircleHelp} tone={open ? "auth" : "plain"} aside={open ? "waiting for your answer" : "answered"}>
                  <ModelText>
                    <p className="plain ask-q">{line.text}</p>
                  </ModelText>
                  {open && state && <AnswerBox runId={state.run_id} step={line.step} agent={agent} onAnswered={run.refresh} />}
                </DelegoCard>
              </li>
            );
          }
          return (
            <li key={line.key} className="msg msg-end">
              <Glyph icon={Flag} size={13} />
              <span>{line.text}</span>
            </li>
          );
        })}
      </ol>
      {state && state.follow_ups.length > 0 && (
        <div className="stack">
          {state.follow_ups.map((id) => (
            <button key={id} type="button" className="link small" onClick={() => onOpenRun(id)}>
              <Glyph icon={CornerDownRight} size={13} />
              {`Follow-up: ${goals[id] ?? id}`}
            </button>
          ))}
        </div>
      )}
      {state && finished && (
        <div className="composer">
          <p className="sub">{`Talk to ${agent}`}</p>
          <FollowUp key={state.run_id} state={state} agent={agent} onOpenRun={onOpenRun} />
        </div>
      )}
      {state && !finished && !question && (
        <p className="small muted">
          {`While ${agent} works (${stateWords(state.status, state.waiting_reason).words.toLowerCase()}), a message cannot reach it yet. Wait for it to finish, or cancel it and ask a follow-up. `}
          <Planned when="later" />
        </p>
      )}
    </section>
  );
}
