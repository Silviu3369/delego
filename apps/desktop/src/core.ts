// The shell's commands (M3 T3.2): the only way this WebView reaches Core. Each takes one object
// of arguments, checked by the shell (delego_client::shell) and again by Core, and answers
// `{kind, body}` of the expected kind or rejects with `{code, message}`. The list is
// src-tauri/src/command_names.rs; the capability grants exactly these.
import { invoke } from "@tauri-apps/api/core";

export type Command =
  | "health"
  | "task_submit"
  | "run_get"
  | "run_cancel"
  | "run_check"
  | "approval_list"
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
