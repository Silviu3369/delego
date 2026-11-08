// The shell's commands (M3 T3.2): the only way this WebView reaches Core. Each takes one object
// of arguments, checked by the shell (delego_client::shell) and again by Core, and answers
// `{kind, body}` of the expected kind or rejects with `{code, message}`. The list is
// src-tauri/src/command_names.rs; the capability grants exactly these.
import { Channel, invoke } from "@tauri-apps/api/core";

export type Command =
  | "health"
  | "task_submit"
  | "run_get"
  | "run_cancel"
  | "run_check"
  | "run_list"
  | "approval_list"
  | "approval_decide"
  | "events_verify"
  | "provider_list"
  | "provider_add"
  | "provider_set_enabled"
  | "provider_models"
  | "provider_test"
  | "model_enable"
  | "model_qualify"
  | "skill_list"
  | "skill_enable"
  | "artifact_list"
  | "artifact_get"
  | "passage_get"
  | "data_policy_get"
  | "data_policy_set";

export type Answer<Body> = { kind: string; body: Body };

/** Why a command got no answer: a code (the shell's or Core's) and a message for the user. */
export type Rejection = { code: string; message: string };

export function isRejection(error: unknown): error is Rejection {
  return (
    typeof error === "object" &&
    error !== null &&
    typeof (error as Rejection).code === "string" &&
    typeof (error as Rejection).message === "string"
  );
}

/** Calls one command; a rejection is thrown as a `Rejection` (or Tauri's own error string). */
export function call<Body>(
  command: Command,
  args: Record<string, unknown> = {},
): Promise<Answer<Body>> {
  return invoke<Answer<Body>>(command, { args });
}

export type HealthStatus = { version: string };

export type RunSummary = {
  run_id: string;
  goal: string;
  status: string;
  waiting_reason: string | null;
  cancel_requested: boolean;
  created_at_ms: number;
};

/** What a run pinned when it was created (Core's `pinned` view, no procedure text). */
export type Pinned = {
  skill: { id: string; version: string; digest: string } | null;
  model: { provider: string; model: string; protocol: string } | null;
  data_class: string | null;
  max_class: string | null;
  tools: string[] | null;
  budgets: Record<string, number> | null;
};

export type RunState = {
  run_id: string;
  goal: string;
  status: string;
  waiting_reason: string | null;
  cancel_requested: boolean;
  detail: unknown;
  pinned: Pinned;
};

export type EventView = { gseq: number; seq: number; kind: string; payload: unknown };

export type ApprovalView = {
  approval_id: string;
  run_id: string;
  operation_id: string;
  expires_at_ms: number;
  digest: string;
  reason: string | null;
  subject: unknown;
};

export type ArtifactSummary = {
  artifact_id: string;
  run_id: string | null;
  path: string;
  version: number;
  media_type: string;
  created_at_ms: number;
};

export type ArtifactContent = ArtifactSummary & { sha256: string; bytes: number; text: string | null };

export type PassageText = {
  source_id: string;
  version: number;
  passage: number;
  name: string;
  text: string;
};

/** What a watch passes on, in order (delego_client::shell::watch). */
export type WatchItem =
  | { kind: "run.events"; body: { run_id: string; events: EventView[]; finished: boolean } }
  | { kind: "link.lost"; body: { reason: string } }
  | { kind: "link.resumed"; body: { after_gseq: number } };

export type WatchEnd = { finished: boolean; after_gseq: number };

/**
 * Watches a run (T3.3): every event after `afterGseq`, then each new one, through a channel.
 * Resolves when the run has finished; rejects when Core cannot be reached for a while, and the
 * caller watches again from the last `gseq` it saw.
 */
export function watchRun(
  runId: string,
  afterGseq: number,
  onItem: (item: WatchItem) => void,
): Promise<WatchEnd> {
  const events = new Channel<WatchItem>();
  events.onmessage = onItem;
  return invoke<WatchEnd>("run_watch", {
    args: { run_id: runId, after_gseq: afterGseq },
    events,
  });
}
