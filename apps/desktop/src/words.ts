// Plain words for what Core records (M3 T3.6). Every screen says what happened and what to do,
// never only a code; the code stays visible too, so the user and Core say the same thing.
import { isRejection } from "./core";

export function describe(error: unknown): string {
  if (isRejection(error)) {
    return error.message;
  }
  return typeof error === "string" ? error : "unknown error";
}

/** Why a run waits, and what the user can do about it. */
export function waitingText(reason: string | null): string | null {
  switch (reason) {
    case null:
      return null;
    case "APPROVAL":
      return "It waits for your approval.";
    case "USER_INPUT":
      return "It waits for your answer.";
    case "RETRY_DELAY":
      return "It will try again shortly.";
    case "RECONCILIATION":
      return "An outcome is unknown: Delego is checking what really happened before it goes on.";
    case "MISSING_CAPABILITY":
      return "The model it was given lacks a capability the run needs; qualify or choose another model.";
    case "PROVIDER_UNAVAILABLE":
      return "The model provider is unavailable or refused the key; it continues when the provider works again.";
    case "CONNECTION_REQUIRED":
      return "A connection must be set up before it can go on.";
    default:
      return `It waits (${reason}).`;
  }
}

/** The status line the run screens and the Q12 test read: Core's status and waiting reason. */
export function statusText(status: string, waitingReason: string | null): string {
  return waitingReason ? `${status} (${waitingReason})` : status;
}

export const TERMINAL = ["SUCCEEDED", "FAILED", "CANCELLED", "EXPIRED"];

/** A run's state in plain words and the tone it is shown in (ux.md §2.11); the exact status stays beside it. */
export function stateWords(status: string, waitingReason: string | null): { words: string; tone: "plain" | "live" | "auth" | "warn" | "bad" | "ok" } {
  switch (status) {
    case "SUCCEEDED":
      return { words: "Done", tone: "ok" };
    case "FAILED":
      return { words: "Stopped", tone: "bad" };
    case "EXPIRED":
      return { words: "Expired", tone: "bad" };
    case "CANCELLED":
      return { words: "Cancelled", tone: "plain" };
    case "WAITING":
      if (waitingReason === "APPROVAL" || waitingReason === "USER_INPUT") {
        return { words: "Waiting for you", tone: "auth" };
      }
      if (waitingReason === "RECONCILIATION") {
        return { words: "Outcome unknown", tone: "warn" };
      }
      return { words: "Waiting", tone: "plain" };
    default:
      return { words: "Working", tone: "live" };
  }
}

/** Why the policy asks for an approval (T3.5, ideas.md I-2 part a); as the native window says. */
export function reasonText(reason: string | null): string {
  switch (reason) {
    case "SIDE_EFFECT":
      return "it changes something outside Delego";
    case "TAINTED_EGRESS":
      return "the run read content Delego cannot vouch for, and this sends data off this computer";
    default:
      return "the policy asks for it";
  }
}

const EVENT_WORDS: Record<string, string> = {
  "run.created": "Run created",
  "run.lease_claimed": "A worker took the run",
  "run.lease_released": "The worker released the run",
  "run.active": "Working",
  "run.waiting": "Waiting",
  "run.tainted": "The run read content Delego cannot vouch for",
  "run.succeeded": "Succeeded",
  "run.failed": "Failed",
  "run.cancelled": "Cancelled",
  "run.expired": "Expired",
  "run.cancel_requested": "Cancel requested",
  "model.egress_allowed": "Context allowed to go to the model",
  "model.egress_refused": "Context refused to the model by the data policy",
  "context.manifest": "Context built for a model call",
  "operation.proposed": "Step proposed",
  "operation.dispatching": "Step started",
  "operation.succeeded": "Step succeeded",
  "operation.failed": "Step failed",
  "operation.unknown": "Step outcome unknown",
  "operation.denied": "Step denied",
  "operation.awaiting_approval": "Step waits for approval",
  "approval.decided": "Approval decided",
  "policy.allowed": "Policy allowed the step",
};

export function eventText(kind: string): string {
  return EVENT_WORDS[kind] ?? kind;
}

/** An event in words, with Core's own name beside it (clear, but still technical). */
export function eventWithKind(kind: string): string {
  const words = EVENT_WORDS[kind];
  return words ? `${words} (${kind})` : kind;
}

const STEP_WORDS: Record<string, string> = {
  PROPOSED: "Proposed",
  DISPATCHING: "Running",
  SUCCEEDED: "Succeeded",
  FAILED: "Failed",
  UNKNOWN: "Outcome unknown",
  DENIED: "Denied by policy",
  AWAITING_APPROVAL: "Waiting for approval",
};

/** A step's status in words; Core's status stays beside it when they differ. */
export function stepStatusText(status: string): string {
  return STEP_WORDS[status] ?? status;
}

const CLASS_WORDS: Record<string, string> = {
  PUBLIC: "Public",
  INTERNAL: "Internal",
  CONFIDENTIAL: "Confidential",
  SECRET: "Secret",
};

/** A data class with what it means for where its text may go. */
export function dataClassText(dataClass: string | null | undefined): string {
  if (!dataClass) {
    return "unknown";
  }
  const words = CLASS_WORDS[dataClass] ?? dataClass;
  if (dataClass === "SECRET") {
    return `${words} (${dataClass}): never sent to any model`;
  }
  return `${words} (${dataClass}): its text goes only where your data rules allow`;
}

const TOOL_WORDS: Record<string, string> = {
  "workspace.search": "Searched your documents",
  "source.read": "Read a document",
  "inbox.read": "Read a file from the inbox",
  "artifact.write": "Wrote a report version",
};

/** A step's name: what it did in words, with the tool's own name beside it. */
export function stepName(kind: "MODEL" | "TOOL", tool: string | null): string {
  if (kind === "MODEL") {
    return "Model call";
  }
  if (!tool) {
    return "Tool call";
  }
  const words = TOOL_WORDS[tool];
  return words ? `${words} (${tool})` : tool;
}

/** A count with thousands separators. */
export function count(n: number): string {
  return n.toLocaleString();
}

/** Local time of a Unix millisecond time; dates are derived, never typed (M3 lesson 5). */
export function localTime(ms: number): string {
  return new Date(ms).toLocaleString();
}
