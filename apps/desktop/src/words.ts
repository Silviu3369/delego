// Plain words for what Core records (M3 T3.6). Every screen says what happened and what to do,
// never only a code; the code stays visible too, so the user and Core say the same thing.
import { isRejection, type PassageText, type ReadFromView, type SyncedFromView } from "./core";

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
      return "An outcome is unknown: Delego checks what really happened, looking again every few seconds, and goes on only once it knows. Nothing is sent again meanwhile.";
    case "MISSING_CAPABILITY":
      return "The model it was given lacks a capability the run needs; qualify or choose another model.";
    case "PROVIDER_UNAVAILABLE":
      return "The model provider is unavailable, or its key is missing or refused: it goes on once the provider works again or its key is entered again (Settings, Keys and tokens).";
    case "CONNECTION_REQUIRED":
      return "It waits for an account: enter a new token for it in Connections, Accounts. Nothing was sent; Delego then asks you again before it acts.";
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
      if (waitingReason === "CONNECTION_REQUIRED") {
        return { words: "Needs an account", tone: "auth" };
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
  "run.input_provided": "You answered the agent's question",
  "model.egress_allowed": "Context allowed to go to the model",
  "model.egress_refused": "Context refused to the model by the data policy",
  "context.manifest": "Context built for a model call",
  "model.segment_started": "Went on without the provider's own state of earlier model calls",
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
  "artifact.write": "Wrote an output version",
  "repository.publish": "Published an output version",
  "skill.read": "Read a file of its skill",
  "knowledge.schema": "Read the knowledge schema's kinds",
  "relation.propose": "Proposed entities and relations",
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

const TOOL_ABILITY: Record<string, string> = {
  "workspace.search": "Search your documents",
  "source.read": "Read a document",
  "inbox.read": "Read a file from the inbox",
  "artifact.write": "Write an output version (a report, a table)",
  "memory.propose": "Propose a fact for you to keep in memory (nothing is kept without your yes)",
  "knowledge.schema": "Read the kinds of the knowledge schema you enabled",
  "relation.propose":
    "Propose entities and relations from what it read, or say that a document states none (nothing is known without your yes)",
  "repository.publish": "Publish one output version to the account's repository",
  "skill.read": "Read a file of the skill it follows, when the skill needs it",
};

/** What a tool lets an agent do, for a brief; the tool's own name beside it. */
export function toolAbility(tool: string): string {
  const words = TOOL_ABILITY[tool];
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

/** What an action class means, in plain words (ux.md §2.11); the class stays beside it. */
export const EFFECT: Record<string, string> = {
  R0: "no effect",
  R1: "reads only",
  R2: "writes inside Delego",
  R3: "acts outside Delego",
  R4: "destructive or bulk",
};

export function effectText(cls: string | null | undefined): string {
  if (!cls) {
    return "unknown";
  }
  return `${EFFECT[cls] ?? cls} (${cls})`;
}

const LOCALITY_WORDS: Record<string, string> = {
  LOCAL: "on this computer",
  LAN: "on your network",
  REMOTE: "online",
};

/** Where data may go, in words with Core's names beside them; none: nowhere. */
export function localitiesText(localities: string[]): string {
  if (localities.length === 0) {
    return "nowhere";
  }
  return localities.map((l) => `${LOCALITY_WORDS[l] ?? l} (${l})`).join(", ");
}

const DENY_WORDS: Record<string, string> = {
  DESTRUCTIVE_ACTION: "destructive actions are never allowed",
  OUTSIDE_WORKSPACE: "outside this workspace",
  OUTSIDE_ENVELOPE: "above what this task may do",
  BUDGET_EXHAUSTED: "no tool calls left",
  SECRET_DATA: "secret data never leaves this computer",
  REVOKED: "a permission was revoked",
  USER_DENIED: "you said no",
  TOOL_DISABLED: "you disabled this tool in the catalogue",
  TOOL_CHANGED: "the tool changed after this task began",
};

/** Why the policy refuses, in words; Core's reason stays beside it. */
export function denyText(reason: string | undefined): string {
  if (!reason) {
    return "refused by the policy";
  }
  return `${DENY_WORDS[reason] ?? reason} (${reason})`;
}

/** Why an inference call would be refused (delego_policy::InferenceDenial). */
export function inferenceRefusalText(reason: string): string {
  if (reason === "SecretData") {
    return "secret data is never sent to any model";
  }
  if (reason === "NoLocalityAllowed") {
    return "your data rules allow this class nowhere this provider is";
  }
  return reason;
}

/** How long ago a time was, roughly; the exact time stays in the title. */
export function ago(ms: number | null, now: number = Date.now()): string {
  if (ms === null) {
    return "not yet";
  }
  const seconds = Math.max(0, Math.round((now - ms) / 1000));
  if (seconds < 60) {
    return "just now";
  }
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) {
    return `${minutes} min ago`;
  }
  const hours = Math.round(minutes / 60);
  if (hours < 24) {
    return `${hours} h ago`;
  }
  return localTime(ms);
}

const PHASE_WORDS: Record<string, string> = {
  PREPARING: "Not started",
  RETRIEVING: "Reading",
  PLANNING: "Planning",
  ACTING: "Working",
  VERIFYING: "Checking",
  FINALISING: "Finishing",
};

/** The phase Core records, in words with its name beside it. */
export function phaseText(phase: string): string {
  return phase ? `${PHASE_WORDS[phase] ?? phase} (${phase})` : "unknown";
}

/** "1 step", "2 steps". */
export function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

const LEVEL_WORDS: Record<string, string> = {
  NATIVE: "Passed the full test",
  PARTIAL: "Passed only part of the test",
  SMOKE: "Smoke test only: proves nothing",
  UNSUPPORTED: "Not supported",
  UNTESTED: "Not tested",
};

/** A qualification level in words, with Core's level beside it. */
export function levelText(level: string): string {
  return `${LEVEL_WORDS[level] ?? level} (${level})`;
}

/** The tone of a qualification level: only the full test counts. */
export function levelTone(level: string): "ok" | "warn" | "bad" | "plain" {
  if (level === "NATIVE") {
    return "ok";
  }
  if (level === "PARTIAL" || level === "SMOKE") {
    return "warn";
  }
  if (level === "UNSUPPORTED") {
    return "bad";
  }
  return "plain";
}

const CAPABILITY_WORDS: Record<string, string> = {
  text: "Answers in text",
  streaming: "Streams its answer",
  tool_calling: "Calls tools correctly",
  structured_output: "Returns JSON in a given shape",
};

/** A model capability in words, with its name beside it. */
export function capabilityText(capability: string): string {
  const words = CAPABILITY_WORDS[capability];
  return words ? `${words} (${capability})` : capability;
}

/** A size in bytes, as a person reads it. */
export function sizeText(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} bytes`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** The longest path shown whole. */
const PATH_SHOWN = 200;

/** A path or a name from a repository (M9 T9.9), shown with what it hides: a character that shows
 * nothing, reorders the text or reads as a space is named by its code, and a run of spaces is
 * counted, so no name can read as another. A long one is cut in its middle: its file name stays. */
export function pathText(path: string): string {
  const shown = path
    .replace(/ {2,}/g, (run) => `‹${run.length} spaces›`)
    .replace(/[\p{Cc}\p{Cf}\p{Cs}\p{Co}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800]|(?! )\p{Zs}/gu, (hidden) => `‹U+${(hidden.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, "0")}›`);
  const characters = [...shown];
  if (characters.length <= PATH_SHOWN) {
    return shown;
  }
  return `${characters.slice(0, 60).join("")}…${characters.slice(characters.length - (PATH_SHOWN - 61)).join("")}`;
}

/** A document version in words, as the native confirmations name it: "policy.md, version 2", and
 * for a synced one its source, and its path there when it is not its name (M9 T9.9). */
export function versionText(document: { name: string; version: number | string; synced_from?: SyncedFromView }): string {
  return `${pathText(document.name)}, version ${document.version}${sourcePlace(document)}`;
}

function sourcePlace(document: { name: string; synced_from?: SyncedFromView }): string {
  const from = document.synced_from;
  return from ? `, of the source ${from.source}${from.path === document.name ? "" : ` (${pathText(from.path)})`}` : "";
}

/** Where a passage shown is from: "From policy.md (version 2), passage 3". */
export function passageFrom(passage: PassageText): string {
  return `From ${pathText(passage.name)} (version ${passage.version})${sourcePlace(passage)}, passage ${passage.passage}`;
}

/** Why a sync removed a document from its source (M9 T9.8; ADR-036), as the native confirmation
 * says it. */
/** The kind of file a document was read from. */
export function fileWords(from: ReadFromView): string {
  return { PDF: "a PDF file", WORD: "a Word file", EXCEL: "an Excel file" }[from.format];
}

export function removalWords(reason: string, refusal?: string): string {
  switch (reason) {
    case "GONE":
      return "no longer in its source";
    case "SOURCE_REMOVED":
      return "its source was removed from Delego";
    case "TOO_LARGE":
      return "too large to keep";
    case "NOT_UTF8":
      return "not text Delego reads";
    case "LINK":
      return "a link in its source, not a file";
    case "SUBMODULE":
      return "another repository inside its source";
    case "REFUSED_NAME":
      return "a name Delego refuses";
    case "SAME_BUT_CASE":
      return "one of two files whose names differ only in case";
    case "NOT_READ":
      return refusal ? `Delego cannot read it: ${refusal}` : "Delego cannot read the file it is now";
    default:
      return "removed from its source";
  }
}
