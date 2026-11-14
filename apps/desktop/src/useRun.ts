import { useCallback, useEffect, useState } from "react";
import { call, watchRun, type ApprovalView, type EventView, type RunState } from "./core";
import { describe } from "./words";

// M3 T3.3: a run rebuilt only from Core. Its state, its pending approvals and every event from
// the first; the unfinished ones are followed live. Nothing is kept between openings, and a run
// is shown as finished only when Core says so.

const RETRY_MS = 2000;

export type Connection = "live" | "reconnecting" | "finished" | { unreachable: string };

export function connectionText(connection: Connection): string {
  if (connection === "live") {
    return "live";
  }
  if (connection === "reconnecting") {
    return "reconnecting to the engine…";
  }
  if (connection === "finished") {
    return "the run has finished";
  }
  return `the engine is not reachable (${connection.unreachable}); trying again`;
}

export type RunData = {
  state: RunState | null;
  approvals: ApprovalView[];
  events: EventView[];
  connection: Connection;
  /** Reads the state and the approvals again, after a decision or a cancel. */
  refresh: () => void;
};

export function useRun(runId: string): RunData {
  const [state, setState] = useState<RunState | null>(null);
  const [approvals, setApprovals] = useState<ApprovalView[]>([]);
  const [events, setEvents] = useState<EventView[]>([]);
  const [connection, setConnection] = useState<Connection>("live");
  const [refreshes, setRefreshes] = useState(0);
  const refresh = useCallback(() => setRefreshes((n) => n + 1), []);

  // State and approvals: at the start, after each batch of events, and on request.
  useEffect(() => {
    let active = true;
    Promise.all([
      call<RunState>("run_get", { run_id: runId }),
      call<{ approvals: ApprovalView[] }>("approval_list"),
    ])
      .then(([run, pending]) => {
        if (active) {
          setState(run.body);
          setApprovals(pending.body.approvals.filter((a) => a.run_id === runId));
        }
      })
      .catch(() => {
        // The watch reports the connection; the next batch reads again.
      });
    return () => {
      active = false;
    };
  }, [runId, refreshes]);

  // Every event from the first, then live, resumed after the last one seen. A large batch can
  // arrive through the channel after the command has already returned (Tauri sends big channel
  // messages separately), so once the watch has ended, late batches add their events but no
  // longer change what the connection says.
  useEffect(() => {
    let active = true;
    let ended = false;
    let after = 0;
    let timer: number | undefined;
    const watch = () => {
      watchRun(runId, after, (item) => {
        if (!active) {
          return;
        }
        if (item.kind === "run.events") {
          const fresh = item.body.events.filter((event) => event.gseq > after);
          if (fresh.length > 0) {
            after = fresh[fresh.length - 1].gseq;
            setEvents((known) => [...known, ...fresh]);
          }
          if (!ended) {
            setConnection("live");
          }
          refresh();
        } else if (!ended) {
          setConnection(item.kind === "link.lost" ? "reconnecting" : "live");
        }
      })
        .then((end) => {
          if (active) {
            ended = end.finished;
            setConnection(end.finished ? "finished" : "live");
            refresh();
          }
        })
        .catch((error: unknown) => {
          if (active) {
            setConnection({ unreachable: describe(error) });
            timer = window.setTimeout(watch, RETRY_MS);
          }
        });
    };
    watch();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [runId, refresh]);

  return { state, approvals, events, connection, refresh };
}

type Receipt = Record<string, unknown>;

function payloadOf(event: EventView): Record<string, unknown> {
  return (event.payload ?? {}) as Record<string, unknown>;
}

/** One step of the run (a model call or a tool call), from its events. */
export type Step = {
  operationId: string;
  kind: "MODEL" | "TOOL";
  tool: string | null;
  toolClass: string | null;
  status: string;
  receipt: Receipt | null;
  /** Why it failed or was denied, as recorded (never a secret). */
  reason: string | null;
};

/** What the run did, derived from its events only. */
export function stepsOf(events: EventView[]): Step[] {
  const steps = new Map<string, Step>();
  for (const event of events) {
    const payload = payloadOf(event);
    const id = typeof payload.operation_id === "string" ? payload.operation_id : null;
    if (!id || !event.kind.startsWith("operation.")) {
      continue;
    }
    if (event.kind === "operation.proposed") {
      const tool = (payload.tool ?? null) as { id?: string; class?: string } | null;
      steps.set(id, {
        operationId: id,
        kind: payload.kind === "MODEL" ? "MODEL" : "TOOL",
        tool: tool?.id ?? null,
        toolClass: tool?.class ?? null,
        status: "PROPOSED",
        receipt: null,
        reason: null,
      });
      continue;
    }
    const step = steps.get(id);
    if (step) {
      step.status = event.kind.slice("operation.".length).toUpperCase();
      if (event.kind === "operation.succeeded") {
        step.receipt = (payload.receipt ?? null) as Receipt | null;
      }
      if (event.kind === "operation.failed" || event.kind === "operation.denied" || event.kind === "operation.awaiting_account") {
        const why = payload.reason ?? payload.error_class;
        step.reason = typeof why === "string" ? why : null;
      }
    }
  }
  return [...steps.values()];
}

/** Model calls, tool calls and tokens used, against what the run pinned. */
export function usageOf(steps: Step[]): { modelCalls: number; toolCalls: number; tokens: number } {
  let tokens = 0;
  for (const step of steps) {
    const usage = (step.receipt?.usage ?? null) as {
      input_tokens?: number | null;
      output_tokens?: number | null;
    } | null;
    tokens += (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0);
  }
  return {
    modelCalls: steps.filter((s) => s.kind === "MODEL").length,
    toolCalls: steps.filter((s) => s.kind === "TOOL").length,
    tokens,
  };
}

/** The report the run wrote: the last JSON artifact in its receipts. */
export function reportOf(steps: Step[]): string | null {
  let found: string | null = null;
  for (const step of steps) {
    const receipt = step.receipt;
    if (
      step.tool === "artifact.write" &&
      receipt &&
      receipt.media_type === "application/json" &&
      typeof receipt.artifact_id === "string"
    ) {
      found = receipt.artifact_id;
    }
  }
  return found;
}
