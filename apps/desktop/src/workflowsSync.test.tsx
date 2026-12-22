// M9 T9.9: Workflows with sources. A plan whose fan-out takes its items from a sync starts only
// with a sync the person chose, among a source's ended ones that gave documents; the form writes
// such a step. A routine that syncs a source has no agent, task or config, and is shown so.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FiringView, PlanView, RoutineView, SourceView, SyncView } from "./core";
import { syncsToTake } from "./Plans";
import { WorkflowsPlace } from "./Workflows";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  sent: [] as [string, unknown][],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    return Promise.resolve({ kind: command, body: calls.answers.get(command) ?? {} });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
});

function sent(command: string): unknown[] {
  return calls.sent.filter(([name]) => name === command).map(([, args]) => args);
}

function sync(number: number, more: Partial<SyncView> = {}): SyncView {
  return { sync_id: `y${number}`, number, started_by: "ON_DEMAND", status: "COMPLETE", found: "CHANGED", changes: { VERSION: 1 }, skipped: {}, skipped_files: [], started_at_ms: 1, ended_at_ms: 2, ...more };
}

const SOURCE: SourceView = {
  sync_source_id: "src-1",
  name: "Company",
  account_id: "a1",
  account_name: "w2-test",
  repository: "owner/repository",
  branch: "main",
  folder: "",
  data_class: "INTERNAL",
  added_by: "desktop",
  added_at_ms: 1,
  account_removed: false,
  waits_for_account: false,
};

const AGENT = {
  agent_id: "delego/investigator",
  name: "Investigator",
  version: 1,
  role: "role",
  purpose: "purpose",
  skill_id: "skill",
  narrowed: false,
  max_class: "R2",
  model: null,
  limits: { model_calls: 8, tool_calls: 8, total_tokens: 100000, max_output_tokens: 2000, model_attempts: 1 },
  first_party: true,
  created_at_ms: 1,
  tools: [{ tool_id: "workspace.search", class: "R1", egress: false }],
};

const PLAN: PlanView = {
  plan_id: "p1",
  version: 1,
  name: "Map what changed",
  steps: [{ key: "map", agent_id: "delego/investigator", agent_version: 1, goal: "Map it.", config: { data_class: "INTERNAL" }, acceptance: {}, waits_for: [], inputs: [], outputs: [], tools: [], fan_out: { items: [], max_items: 12, from_sync: true } }],
  limits: { model_calls: 40, total_tokens: 2000000, rework_rounds: 0, deadline_ms: 3600000 },
  created_at_ms: 1,
};

function routine(more: Partial<RoutineView> = {}): RoutineView {
  return {
    routine_id: "r1",
    version: 1,
    name: "Weekly sync",
    agent_id: "",
    agent_version: 0,
    goal: "",
    // As Core gives it for a routine that syncs.
    config: null as unknown as Record<string, unknown>,
    acceptance: null,
    trigger: { every: "week", on: "monday", at: "09:00" },
    time_zone: "Europe/Brussels",
    overlap: "SKIP",
    missed: "SKIP",
    retries: 0,
    inbox: null,
    status: "DRAFT",
    status_reason: null,
    enabled_by: null,
    enabled_at_ms: null,
    next_firing_ms: null,
    next_firing_local: null,
    created_at_ms: 1,
    sync_source_id: "src-1",
    ...more,
  };
}

function firing(outcome: string, more: Partial<FiringView> = {}): FiringView {
  return { routine_id: "r1", version: 1, scheduled_at_ms: 1_797_900_000_000, local_time: "2026-12-21T09:00", outcome, reason: null, inputs: [], task_id: null, runs: [], latest_run_status: null, attempts: 0, retry_at_ms: null, decided_at_ms: 1, ...more };
}

function open(answers: Record<string, unknown>) {
  const all = { routine_list: { routines: [] }, agent_list: { agents: [AGENT] }, plan_list: { plans: [], runs: [] }, account_list: { accounts: [], connectors: [] }, provider_list: { providers: [] }, source_list: { sources: [SOURCE] }, ...answers };
  for (const [command, body] of Object.entries(all)) {
    calls.answers.set(command, body);
  }
  render(<WorkflowsPlace onOpenRun={() => undefined} />);
}

describe("a plan over what a sync changed", () => {
  it("offers only ended syncs that gave documents", () => {
    const syncs = [sync(6, { status: "RUNNING" }), sync(5, { changes: {} }), sync(4, { changes: { REMOVED: 2 } }), sync(3, { changes: { BACK: 1 } }), sync(2, { status: "INCOMPLETE", changes: { NEW: 1 } }), sync(1, { changes: { NEW: 3 } })];
    expect(syncsToTake(syncs).map((each) => each.number)).toEqual([3, 2, 1]);
  });

  it("starts only with the sync the person chose, and asks again for another source", async () => {
    open({
      plan_list: { plans: [{ plan_id: "p1", version: 1, name: PLAN.name, steps: 1, created_at_ms: 1 }], runs: [] },
      plan_get: { versions: [PLAN], runs: [] },
      source_get: { source: SOURCE, syncs: [sync(2), sync(1, { changes: { NEW: 3 } })], changes: [], same_content: [], documents: 3, removed_documents: 0 },
      plan_start: { run: {} },
    });
    const run = (await screen.findByRole("button", { name: "Approve and run “Map what changed”…" })) as HTMLButtonElement;
    expect(run.disabled).toBe(true);
    fireEvent.change(await screen.findByLabelText("Source to take documents from"), { target: { value: "src-1" } });
    const choice = (await screen.findByLabelText("Sync to take documents from")) as HTMLSelectElement;
    expect(sent("source_get")).toContainEqual({ sync_source_id: "src-1" });
    // None is chosen for the person.
    expect(choice.value).toBe("");
    expect(run.disabled).toBe(true);
    fireEvent.change(choice, { target: { value: "y1" } });
    expect(run.disabled).toBe(false);
    fireEvent.change(screen.getByLabelText("Source to take documents from"), { target: { value: "" } });
    expect(run.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Source to take documents from"), { target: { value: "src-1" } });
    fireEvent.change(await screen.findByLabelText("Sync to take documents from"), { target: { value: "y2" } });
    fireEvent.click(run);
    await waitFor(() => expect(sent("plan_start")).toEqual([{ plan_id: "p1", version: 1, sync_id: "y2" }]));
  });

  it("is started without a sync when it takes none", async () => {
    const own: PlanView = { ...PLAN, steps: [{ ...PLAN.steps[0], fan_out: undefined }] };
    open({
      plan_list: { plans: [{ plan_id: "p1", version: 1, name: PLAN.name, steps: 1, created_at_ms: 1 }], runs: [] },
      plan_get: { versions: [own], runs: [] },
      plan_start: { run: {} },
    });
    fireEvent.click(await screen.findByRole("button", { name: "Approve and run “Map what changed”…" }));
    await waitFor(() => expect(sent("plan_start")).toEqual([{ plan_id: "p1", version: 1 }]));
    expect(screen.queryByLabelText("Source to take documents from")).toBeNull();
  });

  it("is written in the form with a step over a sync, with no item named", async () => {
    open({ plan_add: { plan: PLAN } });
    await waitFor(() => expect(sent("agent_list").length).toBeGreaterThan(0));
    fireEvent.click(await screen.findByRole("button", { name: "New plan…" }));
    const form = await screen.findByRole("region", { name: "New plan" });
    const save = within(form).getByRole("button", { name: "Save the plan as a draft" }) as HTMLButtonElement;
    fireEvent.click(within(form).getByLabelText("Step 1 runs once for each item"));
    expect(save.disabled).toBe(true);
    fireEvent.click(within(form).getByLabelText("Step 1 takes its items from a sync of a source"));
    expect(within(form).queryByLabelText(/^Step 1 items, one per line/)).toBeNull();
    expect(save.disabled).toBe(false);
    fireEvent.click(save);
    await waitFor(() => expect(sent("plan_add")).toHaveLength(1));
    const [{ plan }] = sent("plan_add") as [{ plan: { steps: { fan_out: unknown }[] } }];
    expect(plan.steps[0].fan_out).toEqual({ items: [], max_items: 12, from_sync: true });
  });
});

describe("a routine that syncs a source", () => {
  it("is shown by its source, with no agent, task or model", async () => {
    open({
      routine_list: { routines: [routine({ status: "ENABLED" })] },
      routine_get: { firings: [firing("ON_TIME", { sync_id: "y3" }), firing("OVERLAP", { scheduled_at_ms: 2 })] },
      source_get: { source: SOURCE, syncs: [], changes: [], same_content: [], documents: 0, removed_documents: 0 },
    });
    const card = await screen.findByRole("region", { name: "Routine Weekly sync" });
    expect(await within(card).findByText("the source Company: owner/repository, branch main, the whole repository")).toBeTruthy();
    expect(card.textContent).toContain("No agent and no model takes part");
    expect(card.textContent).not.toMatch(/version 0|the agent's/);
    expect(card.textContent).toContain("If a sync fails");
    expect(await within(card).findByText("It began a sync: see the source in Connections, Sources.")).toBeTruthy();
    expect(within(card).getByText("Skipped: its source was still syncing")).toBeTruthy();
  });

  it("held once its source is removed, says so and offers no agent to take", async () => {
    open({
      routine_list: { routines: [routine({ status: "NEEDS_REVIEW", status_reason: "its source was removed" })] },
      routine_get: { firings: [] },
      source_get: { source: { ...SOURCE, removed_at_ms: 5 }, syncs: [], changes: [], same_content: [], documents: 0, removed_documents: 3 },
    });
    const card = await screen.findByRole("region", { name: "Routine Weekly sync" });
    expect(await within(card).findByText(/removed from Delego$/)).toBeTruthy();
    expect(within(card).getByText("its source was removed")).toBeTruthy();
    expect(within(card).queryByRole("button", { name: "Take the agent as it is now" })).toBeNull();
    expect(within(card).getByRole("button", { name: "Pause “Weekly sync”" })).toBeTruthy();
  });
});
