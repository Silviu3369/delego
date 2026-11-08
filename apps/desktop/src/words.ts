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

/** Local time of a Unix millisecond time; dates are derived, never typed (M3 lesson 5). */
export function localTime(ms: number): string {
  return new Date(ms).toLocaleString();
}
