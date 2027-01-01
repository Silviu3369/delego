// The shell's commands (M3 T3.2): the only way this WebView reaches Core. Each takes one object
// of arguments, checked by the shell (delego_client::shell) and again by Core, and answers
// `{kind, body}` of the expected kind or rejects with `{code, message}`. The list is
// src-tauri/src/command_names.rs; the capability grants exactly these.
import { Channel, invoke } from "@tauri-apps/api/core";

export type Command =
  | "health"
  | "task_submit"
  | "task_brief"
  | "run_get"
  | "run_cancel"
  | "run_answer"
  | "run_check"
  | "run_list"
  | "approval_list"
  | "approval_decide"
  | "events_verify"
  | "provider_list"
  | "provider_add"
  | "provider_remove"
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
  | "data_policy_set"
  | "watchlist_get"
  | "watchlist_set"
  | "document_list"
  | "document_choose"
  | "skill_choose"
  | "tool_list"
  | "account_list"
  | "agent_list"
  | "agent_get"
  | "table_save_csv"
  | "grant_list"
  | "grant_revoke"
  | "tool_server_list"
  | "tool_server_add"
  | "tool_server_refresh"
  | "tool_server_remove"
  | "tool_review"
  | "tool_disable"
  | "tool_enable"
  | "skill_write"
  | "skill_trial"
  | "agent_add"
  | "memory_list"
  | "memory_keep"
  | "memory_reject"
  | "memory_propose_note"
  | "memory_correct"
  | "routine_list"
  | "routine_get"
  | "routine_add"
  | "routine_update"
  | "routine_enable"
  | "routine_disable"
  | "plan_list"
  | "plan_get"
  | "plan_run_get"
  | "plan_add"
  | "plan_update"
  | "plan_start"
  | "plan_stop"
  | "plan_retry"
  // M6 T6.7: a planning agent's proposal saved as a draft.
  | "plan_propose"
  | "account_add"
  | "account_remove"
  // M9 T9.9: sources; adding one is completed in the native confirmation.
  | "source_add"
  | "source_list"
  | "source_get"
  | "source_sync"
  | "source_remove"
  | "key_enter"
  | "token_enter"
  | "inbox_choose"
  // M7 T7.3: backups; "Back up to..." chooses its folder in the shell's dialog.
  | "backup_list"
  | "backup_now"
  | "backup_choose"
  | "backup_verify"
  // M7 T7.4: the first start on a data folder with no workspace (a new one, or a backup
  // restored into it, chosen in the shell's dialog), and which keys and tokens are missing.
  | "workspace_get"
  | "workspace_new"
  | "restore_choose"
  | "credential_list"
  | "update_get"
  | "update_choose"
  // M7 T7.9: retention, a plain setting.
  | "retention_get"
  | "retention_set"
  // M7 T7.10: "Export proof...": the folder is chosen in the shell's dialog.
  | "run_export_choose"
  // M7 T7.11: diagnostics, "Check the database", and "Save diagnostics..." through the shell's
  // save dialog.
  | "diagnostics_get"
  | "database_check"
  | "diagnostics_save"
  // M7 T7.12: Settings → Notifications, answered by the shell itself, and where a clicked Windows
  // notification opens the window.
  | "notifications_get"
  | "notifications_set"
  | "notice_opened"
  // M7 T7.13: "Related" on a task's, an output's and a document's page.
  | "relations_get"
  // M8 T8.5: Library → Knowledge: schemas (the file from the shell's dialog) and the import by
  // code, completed only in the native confirmation.
  | "knowledge_schema_list"
  | "knowledge_schema_choose"
  | "knowledge_schema_enable"
  | "knowledge_import_preview"
  | "knowledge_import"
  // M8 T8.7: Library → Knowledge's review. Lists, previews and "Related" read only; confirming,
  // "Still holds", correcting and merging are completed only in the native confirmation.
  | "knowledge_entity_list"
  | "knowledge_entity_show"
  | "knowledge_review"
  | "knowledge_related"
  | "knowledge_decision_preview"
  | "knowledge_confirm"
  | "knowledge_look"
  | "knowledge_correct"
  | "knowledge_reject"
  | "knowledge_merge"
  | "knowledge_merge_undo"
  | "knowledge_merge_reject";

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

/** One backup (M7 T7.3). Its folder is named by its own name only, never by its path. */
export type BackupView = {
  backup_id: string;
  kind: string;
  in_data_folder: boolean;
  folder: string;
  made_at_ms: number;
  files: number;
  bytes: number;
  checked_at_ms?: number;
  /** What differed from its manifest when last checked; empty: it verified. */
  problems?: string[];
};

export type BackupListing = { backups: BackupView[]; last_failure?: { at_ms: number; reason: string } };

/** Whether this data folder has no workspace yet (M7 T7.4): no engine runs until the person chose. */
export type WorkspaceState = { new: boolean };

/** What a restore reports (M7 T7.4); never a path. */
export type WorkspaceRestored = {
  backup_id: string;
  kind: string;
  made_at_ms: number;
  files: number;
  bytes: number;
  streams: number;
};

/** A key or token Delego needs, by name (M7 T7.4); never its value. */
export type CredentialView = {
  kind: "PROVIDER" | "ACCOUNT";
  id: string;
  name: string;
  credential_ref: string;
  status: "STORED" | "MISSING" | "UNREADABLE";
};

export type CredentialListing = { credentials: CredentialView[] };

/** M7 T7.8: a package Core checked, from its signed manifest. */
export type UpdateChecked = {
  update_id: string;
  version: string;
  running_version: string;
  installer_bytes: number;
  installer_sha256: string;
  signed_with: string;
};

/** M7 T7.8: how the last update ended, as the start after it found it. */
export type UpdateOutcome = {
  update_id: string;
  from_version: string;
  to_version: string;
  outcome: "INSTALLED" | "NOT_INSTALLED" | "NOT_STARTED" | "RESTORED" | string;
  at_ms: number;
  backup_id?: string;
  reason?: string;
};

export type UpdateState = { running_version: string; trusted_key: string; checked?: UpdateChecked; last?: UpdateOutcome };

/** M7 T7.9: one retention sweep: when, under which rule, and what it deleted. */
export type RetentionSweep = {
  at_ms: number;
  run_content: string;
  runs: number;
  payloads: number;
  plan_runs: number;
  notes: number;
  logs: number;
  /** Runs and plan runs it could not delete now; the next sweep tries them again. */
  failed?: number;
};

/** M7 T7.9: how long a task's content is kept after it ends (DAYS_30, DAYS_90, DAYS_365 or
 * NEVER), the choices, how long logs are kept, and the last sweep. */
export type RetentionState = { run_content: string; choices: string[]; logs_days: number; last_sweep?: RetentionSweep };

/** M7 T7.11: "Check the database": SQLite's integrity check; at most 20 problems. */
export type DatabaseChecked = { at_ms: number; ok: boolean; problems: string[] };

/** M7 T7.11: a kind of warning or error in the logs of the last 7 days: who logged it, its level,
 * where it came from ("delego" or a library's name) and, for Delego's own, its fixed message. */
export type ErrorKind = { role: string; level: string; source: string; message: string | null; count: number; last_at_ms: number };

/** M7 T7.11: Settings → Engine's diagnostics: facts and error kinds only, never a path. A part
 * that could not be read is absent (the database's schema_version, backups, retention). */
export type DiagnosticsState = {
  at_ms: number;
  core: { version: string; started_at_ms: number };
  worker: { connected: boolean; since_ms?: number; version?: string; starts: number };
  database: { schema_version?: number; bytes: number; wal_bytes: number; last_check?: DatabaseChecked };
  content_store: { checked_at_ms: number; damaged: { kind: string; sha256_start: string }[] };
  backups?: { count: number; newest_at_ms?: number; newest_kind?: string; newest_verified?: boolean; last_failure_at_ms?: number };
  retention?: { run_content: string; last_sweep?: RetentionSweep };
  logs: { files: number; bytes: number; since_ms: number; errors: ErrorKind[]; whole: boolean };
};

/** M7 T7.11: the diagnostics file the shell wrote, by its own name. */
export type DiagnosticsSaved = { name: string; bytes: number };

/** M7 T7.12: Settings → Notifications: what notifications do (POPUP, QUIETLY or OFF), whether
 * closing the window leaves Delego in the tray, whether Windows starts it (null when that cannot be
 * read now), the tray icon's text, and why Windows refused the last notification. */
export type NotificationsState = {
  notifications: string;
  close_to_tray: boolean;
  start_with_windows: boolean | null;
  tray: string;
  refused: string | null;
  /** Only in `notifications_set`'s answer: turning on replaced another data folder's start. */
  replaced_another?: boolean;
};

/** M7 T7.12: where a clicked notification opens the window. */
export type NoticeOpen = { place: "permissions" } | { place: "run"; run_id: string } | { place: "workflows" };

/** M7 T7.12: the latest click the shell knows of, and where it opens (none before any). */
export type NoticeOpened = { count: number; open: NoticeOpen | null };

/** M7 T7.9: that a task's content, or a plan run's notes, were deleted under retention. */
export type ContentDeleted = { deleted_at_ms: number; rule_days: number };

/** M7 T7.10: one stream of a task's proof: the task's own, or its plan run's. */
export type BundleStreamView = {
  stream: "RUN" | "PLAN";
  stream_id: string;
  events: number;
  head_seq: number;
  head_hash: string;
  payloads: number;
  payloads_deleted: number;
  payloads_left_out: number;
};

/** M7 T7.10: a task's proof, written and checked whole; its folder by its own name only. */
export type RunExported = {
  bundle_id: string;
  run_id: string;
  folder: string;
  data_class: string;
  exported_at_ms: number;
  streams: BundleStreamView[];
  artifacts: number;
};

/** M7 T7.8: the shell's answer once the installer started; the window closes right after. */
export type UpdateStarted = { version: string; from_version: string };

export type BackupVerified = { ok: boolean; problems: string[]; files: number; bytes: number; backup?: BackupView };

export type RunSummary = {
  run_id: string;
  goal: string;
  status: string;
  waiting_reason: string | null;
  cancel_requested: boolean;
  created_at_ms: number;
  /** T3.6b: the run this run's task follows up; what it did last and when; steps so far. */
  follows: string | null;
  phase: string;
  last_event_kind: string | null;
  last_activity_at_ms: number | null;
  model_calls: number;
  tool_calls: number;
  model_call_limit: number | null;
  tool_call_limit: number | null;
  skill_id: string | null;
};

/** What a run pinned when it was created (Core's `pinned` view, no procedure text). */
export type Pinned = {
  skill: { id: string; version: string; digest: string } | null;
  model: { provider: string; model: string; protocol: string } | null;
  data_class: string | null;
  max_class: string | null;
  tools: string[] | null;
  budgets: Record<string, number> | null;
  ask_user: boolean;
  /** M4 T4.4: each tool's account (its id, its token's name, never the token) and destination. */
  connections?: Record<string, { account: string; credential: string; destination: string | null }> | null;
  /** M4 T4.4: the artifact version handed over to the run. */
  handover?: { artifact_id: string; path: string; version: number; sha256: string } | null;
  /** M5 T5.3: the agent the run follows, the version it pinned. */
  agent?: { id: string; version: number; name: string } | null;
  /** M6 T6.7: who wrote a plan step's task, when an agent proposed its version. */
  plan_goal_by?: string | null;
};

export type RunState = {
  run_id: string;
  goal: string;
  status: string;
  waiting_reason: string | null;
  cancel_requested: boolean;
  detail: unknown;
  pinned: Pinned;
  follows: string | null;
  follow_ups: string[];
  /** M7 T7.9: its content was deleted under retention; its record and summary stay. */
  content_deleted?: ContentDeleted;
};

/** A task as `task_submit` and `task_brief` take it. */
export type Task = {
  goal: string;
  acceptance?: Record<string, unknown>;
  config: Record<string, unknown>;
  deadline_at_ms?: number;
  follows?: string;
};

/** One policy decision, as runs record it. */
export type PolicyDecision = { decision: "ALLOW" | "REQUIRE_APPROVAL" | "DENY"; reason?: string; basis?: { kind: string } };

export type BriefTool = {
  tool_id: string;
  version: string | null;
  operation: string | null;
  class: string | null;
  egress: boolean;
  decision: PolicyDecision | null;
  decision_untrusted: PolicyDecision | null;
};

/** What Core would make of a task, without creating it (T3.6b). */
export type TaskBriefed = {
  goal: string;
  data_class: string;
  data_localities: string[];
  model: {
    scripted: boolean;
    provider_id: string | null;
    model_id: string | null;
    declared_locality: string | null;
    localities: string[];
    refused: string | null;
  } | null;
  skill: { id: string; version: string; digest: string } | null;
  max_class: string;
  tools: BriefTool[];
  asks_user: boolean;
  acceptance: { required_receipts?: string[]; required_artifacts?: string[] };
  budgets: Record<string, number>;
  deadline_at_ms: number | null;
  follows: string | null;
};

/** A capability's result in the latest qualification. */
export type CapabilityResult = { level: string; passed: number; runs: number };

export type QualificationPause = { calls_done: number; calls_planned: number; started_at_ms: number; continue_until_ms: number };

export type ModelView = {
  model_id: string;
  enabled: boolean;
  profile_version: number;
  adapter_version: string;
  /** T3.7: the latest qualification (null before any) and a paused one. */
  qualification: { capabilities?: Record<string, CapabilityResult>; model_identity?: string | null; protocol?: string } | null;
  paused: QualificationPause | null;
};

export type ProviderView = {
  provider_id: string;
  protocol: string;
  base_url: string;
  auth: string;
  credential_ref: string | null;
  locality: string | null;
  enabled: boolean;
  models: ModelView[];
};

/** An account a connector acts on (M4 T4.2): it names its token, never holds it. */
export type AccountView = {
  account_id: string;
  name: string;
  connector: string;
  connector_label: string;
  destination: string;
  credential_ref: string;
  added_at_ms: number;
};

/** A folder of an account's repository that Delego keeps in step (M9; ADR-036). */
export type SourceView = {
  sync_source_id: string;
  name: string;
  account_id: string;
  account_name: string;
  repository: string;
  branch: string;
  /** Empty for the whole repository. */
  folder: string;
  data_class: string;
  added_by: string;
  added_at_ms: number;
  repository_id?: string;
  account_removed: boolean;
  /** The service refused its account: a new token lets it sync again. */
  waits_for_account: boolean;
  /** Nothing is sent before: the service asked to wait. */
  not_before_ms?: number;
  removed_at_ms?: number;
  last_sync?: SyncView;
};

/** One sync of a source (M9; ADR-036). */
export type SyncView = {
  sync_id: string;
  number: number;
  /** ADDED, ON_DEMAND or ROUTINE. */
  started_by: string;
  /** RUNNING, COMPLETE or INCOMPLETE. */
  status: string;
  /** For a complete one: NOT_MODIFIED, SAME_FOLDER or CHANGED. */
  found?: string;
  /** For an incomplete one: why, and Core's words about it. */
  because?: string;
  detail?: string;
  commit_id?: string;
  /** How many documents, by NEW, VERSION, BACK and REMOVED. */
  changes: Record<string, number>;
  /** How many files it left out, by reason; OTHER_TYPE is only counted. */
  skipped: Record<string, number>;
  skipped_files: { path: string; reason: string; refusal?: string }[];
  started_at_ms: number;
  ended_at_ms?: number;
};

/** One document a sync changed; its path is the repository's. */
export type SyncChangeView = { path: string; change: string; source_id: string; version: number; removal_id?: string; reason?: string; refusal?: string };

/** One source with its latest syncs (at most 20) and what the last one changed. */
export type SourceShown = {
  source: SourceView;
  syncs: SyncView[];
  changes: SyncChangeView[];
  /** A document removed and one made with the same content: probably a file renamed. */
  same_content: { removed: string; new: string }[];
  documents: number;
  removed_documents: number;
};

/** A connector of this build: what an account for it needs. */
export type ConnectorView = {
  connector: string;
  label: string;
  destination_label: string;
  /** The tool that acts on an account of this connector (M6 T6.9). */
  tool: string;
};

export type WatchedItem = { kind: "run" | "artifact" | "skill" | "document" | "model" | "provider" | "agent"; id: string };

export type EventView = { gseq: number; seq: number; kind: string; payload: unknown };

export type ApprovalView = {
  approval_id: string;
  run_id: string;
  operation_id: string;
  expires_at_ms: number;
  digest: string;
  reason: string | null;
  subject: unknown;
  /** M5 T5.12: approving may also allow any question this tool sends to its server, for a
   * public read; Core decides it from its own record. */
  any_question?: boolean;
  /** M7 T7.2: the account or tool server the subject's `connection` names, as Core's records
   * name that exact id: the name the person gave it, and whether it is removed. */
  connection_name?: { kind: string; name: string; removed: boolean };
  /** M7 T7.8: why approving this would not run it (its tool changed since, after an update
   * say), so it needs a new approval; Core refuses to approve it, denying closes it. */
  needs_new_approval?: string;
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

/** A document a record rests on that a sync removed from its source (M9 T9.8; ADR-036, 8):
 * `GONE`, `SOURCE_REMOVED`, `TOO_LARGE`, `NOT_UTF8`, `LINK`, `SUBMODULE`, `REFUSED_NAME` or
 * `SAME_BUT_CASE`. `source_id` is the version it rests on. */
export type DocumentRemovalView = { removal_id: string; source_id: string; reason: string; removed_at_ms: number };

/** One version of a memory item (M5 T5.7, T5.8), as Core lists it. */
export type MemoryItemView = {
  memory_item_id: string;
  memory_id: string;
  version: number;
  statement: string;
  sources: unknown;
  data_class: string;
  proposed_by_run: string | null;
  tainted: boolean;
  /** PROPOSED, KEPT, REJECTED, SUPERSEDED, EXPIRED or REVIEW. */
  status: string;
  decided_by: string | null;
  decided_at_ms: number | null;
  expires_at_ms: number | null;
  supersedes: string | null;
  created_at_ms: number;
  /** M6 T6.8: the plan step's note it comes from, when you proposed one; its words are that
   * step's model's, and `proposed_by_run` is the run that wrote it. */
  note?: { plan_run_id: string; seq: number; step: string; source_deleted?: boolean } | null;
  /** M9 T9.8: the newer versions of the documents it rests on, and their removals, that no
   * decision on it was shown; a kept one is then in REVIEW. Keeping or correcting it names them. */
  newer_versions?: string[];
  removals?: DocumentRemovalView[];
};

/** One version of a routine (M5 T5.9, T5.10), as Core lists it. */
export type RoutineView = {
  routine_id: string;
  version: number;
  name: string;
  agent_id: string;
  agent_version: number;
  goal: string;
  config: Record<string, unknown>;
  acceptance: unknown;
  /** `{every: "day", at}` or `{every: "week", on, at}`. */
  trigger: { every: string; on?: string; at: string };
  time_zone: string;
  overlap: string;
  /** SKIP or LATEST_ONCE. */
  missed: string;
  retries: number;
  /** NEW: it reads the inbox's new files. */
  inbox: string | null;
  /** DRAFT, ENABLED, PAUSED, NEEDS_REVIEW or SUPERSEDED. */
  status: string;
  status_reason: string | null;
  enabled_by: string | null;
  enabled_at_ms: number | null;
  next_firing_ms: number | null;
  next_firing_local: string | null;
  created_at_ms: number;
  /** M9 T9.7: the source each firing syncs instead of creating a task; it then has no agent. */
  sync_source_id?: string;
  /** The tools its task resolved to when this version was written: what enabling it shows,
   * and all a firing may use (Core holds a routine whose tools changed since). */
  tools?: { tool_id: string; version: string; class: string; egress: boolean; destination?: string | null }[];
};

/** What became of one scheduled instant of a routine. */
export type FiringView = {
  routine_id: string;
  version: number;
  scheduled_at_ms: number;
  local_time: string;
  /** ON_TIME, LATE, MISSED, OVERLAP, REFUSED or NOTHING_NEW. */
  outcome: string;
  reason: string | null;
  inputs: string[];
  task_id: string | null;
  runs: string[];
  latest_run_status: string | null;
  attempts: number;
  retry_at_ms: number | null;
  decided_at_ms: number;
  /** The sync it began, for a routine that syncs a source (M9 T9.7). */
  sync_id?: string;
};

export type PassageText = {
  source_id: string;
  version: number;
  passage: number;
  name: string;
  synced_from?: SyncedFromView;
  read_from?: ReadFromView;
  /** Where it stands in the file it was read from, in Core's words: "page 3". */
  place?: string;
  /** How it was hard to see in the file, in Core's words. */
  marks?: string[];
  text: string;
};

/** What a document was read from (M10 T10.7; ADR-037). Such a file may hold text the person
 * never saw, so its text is content Delego cannot vouch for, whoever added it. */
export type ReadFromView = {
  format: "PDF" | "WORD" | "EXCEL";
  /** What the file holds that was not read, in Core's words. */
  unread?: string;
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

/** An end of a relation as the window shows it (M7 T7.13): Core names it, and gives no name
 * for words an agent wrote (`by_agent`). */
export type RelatedItemView = {
  kind: "RUN" | "ARTIFACT" | "DOCUMENT" | "SKILL" | "TOOL" | "MODEL" | "ROUTINE" | "PLAN_RUN";
  id: string;
  name?: string;
  version?: string;
  data_class?: string;
  status?: string;
  by_agent: boolean;
  from_inbox: boolean;
  synced_from?: SyncedFromView;
  read_from?: ReadFromView;
};

/** One relation of a neighbourhood (M7 T7.13): step 1 is the start's own, step 2 one of the
 * item `through`. */
export type RelatedView = {
  relation: string;
  from: RelatedItemView;
  to: RelatedItemView;
  via?: string;
  step: number;
  through?: RelatedItemView;
  at_ms: number;
};

/** Body of `relations.listing` (M7 T7.13): at most 50, `more` when there were more. */
export type RelationsListing = {
  start: RelatedItemView;
  related: RelatedView[];
  more: boolean;
};

/** One document of the workspace, at its latest version, by file name (T3.7). */
/** A relation kind a knowledge schema declares, and the pairs of entity kinds it joins (M8 T8.5). */
export type KnowledgeRelationKindView = {
  kind: string;
  ends: { from: string; to: string }[];
  says: string;
};

/** A knowledge schema of the workspace (M8 T8.4, T8.5). */
export type KnowledgeSchemaView = {
  digest: string;
  name: string;
  version: number;
  enabled: boolean;
  added_at_ms: number;
  enabled_by?: string;
  enabled_at_ms?: number;
  relation_kinds: KnowledgeRelationKindView[];
};

/** What one map of an import makes from each row: a relation between two columns' entities. */
export type KnowledgeImportMap = {
  from: { column: string; kind: string };
  to: { column: string; kind: string };
  relation: string;
};

/** Where a knowledge record rests (M8 T8.4): a row of a table (row 1 is its header) or a
 * passage of a document version, never both. */
export type KnowledgeSourceView = { source_id: string; row?: number; passage?: number };

/** One statement of an entity's name (M8 T8.4): the source it rests on and how it came. */
export type KnowledgeNameStatementView = {
  name_statement_id: string;
  entity_id: string;
  tier: "SOURCE" | "INFERRED" | "CONFIRMED";
  data_class: string;
  source: KnowledgeSourceView;
  proposed_by_run?: string | null;
  tainted: boolean;
  created_at_ms: number;
};

export type KnowledgeNameView = { name: string; data_class: string; statements: KnowledgeNameStatementView[] };

/** An entity (M8 T8.4): its kind, its names, and the entities the person merged into it. */
export type KnowledgeEntityView = {
  entity_id: string;
  kind: string;
  names: KnowledgeNameView[];
  merged: string[];
  schema_digest: string;
  created_at_ms: number;
};

/** A relation's version (M8 T8.4, T8.7). `from` and `to` are entity ids; Core names them in the
 * answer's `entities`. */
export type KnowledgeRelationView = {
  relation_version_id: string;
  relation_id: string;
  version: number;
  kind: string;
  from: string;
  to: string;
  tier: "SOURCE" | "INFERRED" | "CONFIRMED";
  status: string;
  data_class: string;
  sources: KnowledgeSourceView[];
  proposed_by_run?: string | null;
  tainted: boolean;
  by_person: boolean;
  decided_by?: string | null;
  decided_at_ms?: number | null;
  supersedes?: string | null;
  schema_digest: string;
  created_at_ms: number;
  needs_look: boolean;
  /** The newer versions of the documents it rests on, since the person last looked; Core leaves
   * it out when there are none. */
  newer_versions?: string[];
  /** M9 T9.8: the documents it rests on removed from their source since, unseen by the person
   * for it. A confirmation, a correction or a look names them, as it names `newer_versions`. */
  removals?: DocumentRemovalView[];
};

/** An entity as a list names it (M8 T8.7): the first of its names a window may see. */
export type KnowledgeEntityBriefView = { entity_id: string; kind: string; name: string; proposed_only: boolean };

/** A document version a knowledge record rests on, by its file name (M8 T8.7). */
export type KnowledgeDocumentView = { source_id: string; name: string; version: number; data_class: string };

/** A merge a run proposed (M8 T8.7): its two entities as they are read now. */
export type KnowledgeMergeProposalView = {
  merge_proposal_id: string;
  one: string;
  other: string;
  data_class: string;
  sources: KnowledgeSourceView[];
  proposed_by_run: string;
  tainted: boolean;
  status: string;
  /** The person already merged the two: nothing is left to merge. */
  already_one: boolean;
  created_at_ms: number;
};

/** Body of `knowledge.review_listing` (M8 T8.7): each list at most 500, oldest first. */
export type KnowledgeReviewListing = {
  proposals: KnowledgeRelationView[];
  proposals_more: boolean;
  to_look_at: KnowledgeRelationView[];
  to_look_at_more: boolean;
  merges: KnowledgeMergeProposalView[];
  merges_more: boolean;
  entities: KnowledgeEntityBriefView[];
  documents: KnowledgeDocumentView[];
  /** M9 T9.8: CSV documents with a version newer than the one last imported, waiting with the
   * maps of that import. */
  imports?: KnowledgeImportWaitingView[];
  imports_more?: boolean;
  /** M9 T9.12: the documents that stayed without proposals because a task's model said they state
   * no relation. */
  no_relations?: KnowledgeNoRelationsView[];
  no_relations_more?: boolean;
};

/** A document version a task read whole and its model said states no relation (M9 T9.12). Delego
 * checked only the reading. */
export type KnowledgeNoRelationsView = { source_id: string; run_id: string; data_class: string; created_at_ms: number };

/** Where a synced document comes from (M9 T9.8): its source's name and its path there. */
export type SyncedFromView = { source: string; path: string };

/** A CSV document waiting to be imported again with the maps it was last imported with (M9 T9.8). */
export type KnowledgeImportWaitingView = {
  source_id: string;
  name: string;
  version: number;
  data_class: string;
  from_inbox: boolean;
  synced_from?: SyncedFromView;
  imported_source_id: string;
  imported_version: number;
  maps: KnowledgeImportMap[];
};

export type KnowledgeEntityListing = { entities: KnowledgeEntityView[]; more: boolean };

export type KnowledgeEntityShown = {
  entity: KnowledgeEntityView;
  relations: KnowledgeRelationView[];
  more: boolean;
  entities: KnowledgeEntityBriefView[];
  documents: KnowledgeDocumentView[];
};

/** Body of `knowledge.related_listing` (M8 T8.7): the organization's relations beside "Related". */
export type KnowledgeRelatedListing = {
  relations: KnowledgeRelationView[];
  more: boolean;
  entities: KnowledgeEntityBriefView[];
  documents: KnowledgeDocumentView[];
  /** For a run (M9 T9.12): the documents it said state no relation, at most 50. */
  no_relations?: KnowledgeNoRelationsView[];
  no_relations_more?: boolean;
};

/** What an import of a CSV document version makes, refuses and no longer states (M8 T8.5). */
export type KnowledgeImportPlanView = {
  source_id: string;
  name: string;
  version: number;
  data_class: string;
  /** Added through the inbox: what the import makes is marked as content Delego cannot vouch for. */
  from_inbox: boolean;
  /** M9 T9.8: synced from a source, as untrusted as the inbox. */
  synced_from?: SyncedFromView;
  header: string[];
  rows: number;
  first_rows: { row: number; cells: string[] }[];
  entities_new: number;
  relations_new: number;
  relations_restated: number;
  relations_unchanged: number;
  relations_decided: number;
  refused_count: number;
  refused: { row: number; reason: string }[];
  added_count: number;
  added: { kind: string; from: string; to: string }[];
  changed_count: number;
  changed: { kind: string; from: string; was: string; now: string }[];
  gone_count: number;
  gone: { kind: string; from: string; to: string }[];
};

export type DocumentView = {
  source_id: string;
  name: string;
  data_class: string;
  version: number;
  passages: number;
  media_type: string;
  bytes: number;
  added_at_ms: number;
  from_inbox: boolean;
  /** M9 T9.9: synced from a source, as untrusted as the inbox. */
  synced_from?: SyncedFromView;
  read_from?: ReadFromView;
  /** No longer in its source: no task reads it; its versions stay. */
  removed?: { reason: string; at_ms: number; refusal?: string };
};

/** One stored skill package; a validated one says what a review needs (T3.7). */
export type SkillView = {
  digest: string;
  name: string;
  trust: string;
  status: string;
  skill_id: string | null;
  version: string | null;
  problems: string[];
  description: string | null;
  tools: string[];
  requires: string[];
  limits: Record<string, number | null> | null;
  /** M5 T5.13: written in Agent Studio (`local/<name>`); enabled only after a trial passed. */
  written: boolean;
  /** The latest trial task of this version. */
  trial_run: string | null;
};

/** One tool of this build, as the catalogue shows it (T3.7). */
export type ToolView = {
  tool_id: string;
  version: string;
  operation: string;
  /** What the model is told the tool does (M5 T5.18), exactly as sent. */
  description: string;
  class: string;
  egress: boolean;
  idempotent: boolean;
  origin: string;
  schema: { properties?: Record<string, { type?: string; description?: string }>; required?: string[] } | null;
  requested_by: string[];
  calls: number;
  allowed: number;
  asked: number;
  refused: number;
  /** M5 T5.13: the person disabled it; no call of it runs. */
  disabled: boolean;
};

/** One tool of a tool server, as listed and as reviewed (M5 T5.12). Its description, schema and
 * annotations are the server's own: text Delego cannot vouch for. */
export type ServerToolView = {
  tool_id: string;
  name: string;
  description: string;
  input_schema: unknown;
  annotations: unknown;
  /** What a review fixes: the tool's name, description and input schema. */
  digest: string;
  /** UNREVIEWED, APPROVED, REFUSED, CHANGED (approved for another digest) or GONE. */
  status: string;
  class: string | null;
  egress: boolean | null;
  reviewed_description: string | null;
  reviewed_schema: unknown;
  reviewed_at_ms: number | null;
};

/** A remote tool server the person added (M5 T5.12); its label is its own words. */
export type ToolServerView = {
  server_id: string;
  name: string;
  url: string;
  locality: string;
  label: string;
  protocol_version: string;
  added_at_ms: number;
  checked_at_ms: number | null;
  tools: ServerToolView[];
};

/** An agent as Core defines it (M5 T5.3): its version, its skill, the tools it may use with what
 * each may do (derived by Core: the skill's, narrowed), its default model and its limits. */
export type CoreAgent = {
  agent_id: string;
  version: number;
  name: string;
  role: string;
  purpose: string;
  skill_id: string;
  tools: { tool_id: string; class: string; egress: boolean }[];
  narrowed: boolean;
  max_class: string;
  model: { provider_id: string; model_id: string } | null;
  limits: { model_calls: number; tool_calls: number; total_tokens: number; max_output_tokens: number; model_attempts: number };
  first_party: boolean;
  created_at_ms: number;
};

/** One step of a plan version (M6 T6.1, T6.5), as Core lists it. Its authority comes from its
 * agent at `agent_version`; `config` holds the person's choices only (model, data class, limits). */
export type PlanStepView = {
  key: string;
  agent_id: string;
  agent_version: number;
  goal: string;
  config: Record<string, unknown>;
  acceptance: unknown;
  waits_for: string[];
  inputs: { step: string; path: string }[];
  outputs: string[];
  /** The steps it checks, as their coordinator (M6 T6.4). */
  coordinates?: string[];
  /** The tools its task resolved to when this version was written, with their classes: all a
   * run of this version lets it use (Core holds a step whose tools changed since). */
  tools?: { tool_id: string; version: string; class: string; egress: boolean; destination?: string | null }[];
  /** Its task runs once for each item, each item its own task, at most three at once; each item
   * owns the outputs with `{n}` as its number (M6 T6.6). The items are the person's text. */
  /** M9 T9.8: `from_sync`: its items are the documents a sync added or changed, named when it starts. */
  fan_out?: { items: string[]; max_items: number; from_sync?: boolean };
  /** Who wrote its task, when an agent did (T7.2's independent review, finding 2): the
   * version's proposer, or, in the person's own version, the agent whose proposal had it word for
   * word. Absent: the person's words. */
  goal_by?: PlanOriginView;
  /** Who wrote one of its items, when an agent did, as `goal_by`. */
  items_by?: PlanOriginView;
};

export type PlanLimitsView = { model_calls: number; total_tokens: number; rework_rounds: number; deadline_ms: number };

/** One version of a plan. */
export type PlanView = {
  plan_id: string;
  version: number;
  name: string;
  steps: PlanStepView[];
  limits: PlanLimitsView;
  created_at_ms: number;
  /** Who proposed it, when it was not the person (M6 T6.7): its steps' tasks are a model's words. */
  origin?: PlanOriginView;
  /** Who wrote its name, when an agent did (T7.2's independent review, finding 2), as a step's
   * `goal_by`. */
  name_by?: PlanOriginView;
};

/** Who proposed a plan version (M6 T6.7): the Planner from the person's goal, or a coordinator
 * step as a change, in a run of an earlier version. */
export type PlanOriginView = { by: "PLANNER" | "COORDINATOR" | string; run_id: string; plan_run_id?: string; step?: string };

/** A change a coordinator proposed (M6 T6.7): PENDING, SAVED as a version, or REFUSED with Core's
 * reason, which may quote what its model wrote. */
export type PlanProposalView = { seq: number; by_step: string; run_id: string; status: string; version: number | null; reason: string | null };

/** The exact version of an output a step owns, recorded when the step succeeded. */
export type PlanOutputView = { path: string; artifact_id: string; version: number; sha256: string; data_class: string };

/** A plan as the list of plans names it (sixth independent review): its latest version's
 * number, name and number of steps; its steps come with `plan_get`. */
export type PlanSummaryView = { plan_id: string; version: number; name: string; steps: number; created_at_ms: number };

/** A step of a plan run: PENDING, RUNNING, SUCCEEDED, FAILED, STOPPED, REWORK or AGAIN. */
export type PlanRunStepView = {
  key: string;
  status: string;
  reason: string | null;
  task_id: string | null;
  acts_outside: boolean;
  outputs: PlanOutputView[];
  runs: string[];
  latest_run_status: string | null;
  /** A fan-out step's items, in order (M6 T6.6). */
  items?: PlanItemView[];
};

/** An item of a fan-out step of a plan run (M6 T6.6): PENDING, RUNNING, SUCCEEDED, FAILED,
 * STOPPED or REWORK. Its text is the plan's (`added_by` "plan"), names a document a sync gave
 * (`added_by` "sync:<sync id>", M9 T9.8: a repository's path), or a coordinator's model wrote it
 * (`added_by` is that step's key). Only the plan's is the person's text. */
export type PlanItemView = {
  item: number;
  text: string;
  added_by: string;
  status: string;
  reason: string | null;
  task_id: string | null;
  outputs: PlanOutputView[];
  runs: string[];
  latest_run_status: string | null;
};

/** A note a step's run posted (M6 T6.3): text its model wrote, never an instruction. */
export type PlanNoteView = {
  seq: number;
  step: string;
  run_id: string;
  /** OBSERVATION, QUESTION or BLOCKER. */
  kind: string;
  text: string;
  passage: { source_id: string; passage: number } | null;
  data_class: string;
  created_at_ms: number;
};

/** An issue a coordinator found (M6 T6.4): text its model wrote. */
export type PlanIssueView = { id: string; step: string; item?: number; round: number; text: string; resolved: boolean; data_class: string };

/** A coordinator's move, as Core recorded it after checking it against the plan (M6 T6.4):
 * REWORK, MARK, STOP, NEXT, ADD_ITEM (M6 T6.6) or PROPOSE (M6 T6.7). */
export type PlanMoveView = { seq: number; by_step: string; kind: string; target: string | null; detail: Record<string, unknown> };

/** A run of a plan version: RUNNING, WAITING, STOPPED or SUCCEEDED. `plan_run_get` gives one run
 * with its notes, issues and moves; the other answers leave them out, so a plan's answer stays
 * small however many runs it had. */
export type PlanRunView = {
  plan_run_id: string;
  plan_id: string;
  version: number;
  status: string;
  status_reason: string | null;
  approved_by: string;
  started_at_ms: number;
  deadline_at_ms: number;
  ended_at_ms: number | null;
  steps: PlanRunStepView[];
  notes?: PlanNoteView[];
  issues?: PlanIssueView[];
  moves?: PlanMoveView[];
  /** The changes its coordinators proposed (M6 T6.7). */
  proposals?: PlanProposalView[];
  /** M7 T7.9: its notes were deleted under retention. */
  notes_deleted?: ContentDeleted;
};
