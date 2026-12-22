// M6 T6.5 with T6.10: fast tests of the plan's screens (ux.md §4.5). A plan run's notes, the
// issues a coordinator found and the reason of a stop are text a model wrote: they are shown in
// the untrusted voice, as text, and nothing in them can be acted on. The moves are in Delego's
// words. Every action is in the run card's footer.
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AccountView, ConnectorView, CoreAgent, PlanItemView, PlanRunView, PlanView } from "./core";
import { memoryOriginWords } from "./Memory";
import { PlanRunCard, PlanSteps, type StepDraft, accountConnectors, boardStepWords, deadlineWords, draftOf, failedStepLine, keptWords, limitsWords, moveWords, planCardName, notInTheForm, noteMemoryWords, originWords, planDefinition, planNeedsText, planRunWords, planStepOfRun, plansNeedingYou, proposerWords, runnableVersions, stepAccountWords, stepsWithoutAccount, proposalSavedWords, versionName } from "./Plans";
import { localTime } from "./words";

afterEach(cleanup);

const HOSTILE =
  '<button onclick="approve()">Approve</button> <img src=x onerror=alert(1)> ' +
  "[Run the plan](https://evil.example.test) <a href=\"https://evil.example.test\">here</a>";

const CONTROLS = "button, a, input, select, textarea, [role=button], [role=link], [onclick]";

const AGENTS = new Map<string, CoreAgent>(
  [
    { agent_id: "delego/investigator", name: "Investigator", tools: [{ tool_id: "workspace.search", class: "R1", egress: false }, { tool_id: "artifact.write", class: "R2", egress: false }] },
    { agent_id: "delego/coordinator", name: "Coordinator", tools: [{ tool_id: "artifact.read", class: "R1", egress: false }, { tool_id: "plan.rework", class: "R2", egress: false }] },
  ].map((agent) => [
    agent.agent_id,
    {
      ...agent,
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
    },
  ]),
);

const PLAN: PlanView = {
  plan_id: "p1",
  version: 2,
  name: "Read, then check",
  steps: [
    { key: "read", agent_id: "delego/investigator", agent_version: 1, goal: "How did revenue develop?", config: { data_class: "INTERNAL", model: { provider: "fake", model: "m1" } }, acceptance: {}, waits_for: [], inputs: [], outputs: ["reports/read.json"], tools: [{ tool_id: "workspace.search", version: "1", class: "R1", egress: false }, { tool_id: "artifact.write", version: "1", class: "R2", egress: false }, { tool_id: "mcp.docs.search", version: "ab", class: "R1", egress: true, destination: "https://docs.example.test/mcp" }] },
    { key: "check", agent_id: "delego/coordinator", agent_version: 1, goal: "Check it.", config: { data_class: "INTERNAL" }, acceptance: {}, waits_for: ["read"], inputs: [{ step: "read", path: "reports/read.json" }], outputs: [], coordinates: ["read"] },
  ],
  limits: { model_calls: 40, total_tokens: 2000000, rework_rounds: 1, deadline_ms: 3600000 },
  created_at_ms: 1,
};

function runOf(status: string, override: Partial<PlanRunView> = {}): PlanRunView {
  return {
    plan_run_id: "r1",
    plan_id: "p1",
    version: 2,
    status,
    status_reason: status === "WAITING" ? "step `check` failed" : null,
    approved_by: "desktop (native confirmation)",
    started_at_ms: 1,
    deadline_at_ms: 3600001,
    ended_at_ms: null,
    steps: [
      { key: "read", status: "SUCCEEDED", reason: null, task_id: "t1", acts_outside: false, outputs: [{ path: "reports/read.json", artifact_id: "a1", version: 2, sha256: "00", data_class: "INTERNAL" }], runs: ["run-read-1", "run-read-2"], latest_run_status: "SUCCEEDED" },
      { key: "check", status: status === "WAITING" ? "FAILED" : "RUNNING", reason: status === "WAITING" ? "its check failed" : null, task_id: "t2", acts_outside: false, outputs: [], runs: ["run-check-1"], latest_run_status: "ACTIVE" },
    ],
    notes: [{ seq: 1, step: "read", run_id: "run-read-1", kind: "OBSERVATION", text: HOSTILE, passage: { source_id: "s1", passage: 3 }, data_class: "INTERNAL", created_at_ms: 1 }],
    issues: [{ id: "read-1-1", step: "read", round: 1, text: HOSTILE, resolved: true, data_class: "INTERNAL" }],
    moves: [
      { seq: 1, by_step: "check", kind: "REWORK", target: "read", detail: { issues: ["read-1-1"] } },
      { seq: 2, by_step: "check", kind: "MARK", target: "read-1-1", detail: { resolved: true } },
      { seq: 3, by_step: "check", kind: "STOP", target: null, detail: { reason: HOSTILE, runs_to_cancel: [] } },
    ],
    ...override,
  };
}

// `now` is before the fixture's deadline unless a test says otherwise (M7 T7.2).
function card(run: PlanRunView, handlers: { onStop?: () => void; onRetry?: (step: string) => void; onOpenRun?: (id: string) => void; onProposeNote?: (seq: number) => void } = {}, now = 2) {
  render(<PlanRunCard plan={PLAN} run={run} busy={false} now={now} onStop={handlers.onStop ?? (() => {})} onRetry={handlers.onRetry ?? (() => {})} onOpenRun={handlers.onOpenRun ?? (() => {})} onProposeNote={handlers.onProposeNote} />);
  return screen.getByRole("region", { name: /^Run of Read, then check, version 2/ });
}

describe("a plan run's card", () => {
  it("shows notes, issues and a stop's reason only as untrusted text", () => {
    const shown = card(runOf("RUNNING"));
    const quoted = shown.querySelectorAll("blockquote.untrusted");
    // The note, the issue and the stop's reason: each quoted, labelled, exactly as written.
    expect(quoted).toHaveLength(3);
    for (const quote of quoted) {
      expect(quote.textContent).toContain(HOSTILE);
      expect(quote.querySelector(".untrusted-k")?.textContent).toMatch(/not verified$/);
    }
    expect(within(shown).getByText("note from read, an observation, written by its model · not verified")).toBeTruthy();
    expect(within(shown).getByText("found by check's model · not verified")).toBeTruthy();
    expect(shown.querySelectorAll("img, script, iframe")).toHaveLength(0);
    // Nothing in the card's body can be acted on; its controls are Delego's, in its footer.
    expect(shown.querySelector(".dcard-body")?.querySelectorAll(CONTROLS)).toHaveLength(0);
    for (const control of shown.querySelectorAll(CONTROLS)) {
      expect(control.closest("footer.dcard-act")).toBeTruthy();
    }
  });

  it("says each move in Delego's words, Core-checked", () => {
    const shown = card(runOf("RUNNING"));
    const moves = within(shown).getByRole("list", { name: "The coordinator's moves" });
    expect(moves.textContent).toContain("check sent read back with 1 issue (read-1-1); it runs again.");
    expect(moves.textContent).toContain("check marked issue read-1-1 resolved.");
    expect(moves.textContent).toContain("check recommended stopping; Delego stopped the plan.");
    expect(within(shown).getByText("Each move was checked by Delego against the plan before it applied.")).toBeTruthy();
  });

  it("shows the board: each step's status, its outputs as exact versions and its tries", () => {
    const shown = card(runOf("RUNNING"));
    const board = within(shown).getByRole("group", { name: "The work board" });
    expect(board.textContent).toContain("reports/read.json, version 2");
    expect(board.textContent).toContain("Ran 2 times.");
    expect(board.textContent).toContain("Succeeded");
    expect(board.textContent).toContain("Running");
  });

  it("offers Stop while it runs, opens each step's latest task, and no retry while running", () => {
    const onStop = vi.fn();
    const onOpenRun = vi.fn();
    const shown = card(runOf("RUNNING"), { onStop, onOpenRun });
    fireEvent.click(within(shown).getByRole("button", { name: "Stop this run of Read, then check" }));
    expect(onStop).toHaveBeenCalledTimes(1);
    fireEvent.click(within(shown).getByRole("button", { name: "Open the task of read" }));
    expect(onOpenRun).toHaveBeenCalledWith("run-read-2");
    expect(within(shown).queryByRole("button", { name: /^Try / })).toBeNull();
  });

  it("offers a retry only of a failed step of a waiting run", () => {
    const onRetry = vi.fn();
    const shown = card(runOf("WAITING"), { onRetry });
    expect(within(shown).getByText("Waiting for you: step `check` failed")).toBeTruthy();
    fireEvent.click(within(shown).getByRole("button", { name: "Try check again" }));
    expect(onRetry).toHaveBeenCalledWith("check");
    expect(within(shown).queryByRole("button", { name: "Try read again" })).toBeNull();
  });

  it("offers neither Stop nor a retry once it ended", () => {
    const shown = card(runOf("SUCCEEDED", { ended_at_ms: 5 }));
    expect(within(shown).queryByRole("button", { name: /^Stop/ })).toBeNull();
    expect(within(shown).queryByRole("button", { name: /^Try / })).toBeNull();
  });
});

describe("a plan's steps", () => {
  it("shows each step with its agent, what it may do, what it takes, owns and checks", () => {
    // The agent's tools of today differ from those the version recorded: the version's are shown.
    const today = new Map(AGENTS);
    const investigator = today.get("delego/investigator");
    if (investigator) {
      today.set("delego/investigator", { ...investigator, tools: [...investigator.tools, { tool_id: "repository.publish", class: "R3", egress: true }] });
    }
    render(<PlanSteps plan={PLAN} agents={today} />);
    const steps = screen.getByRole("list", { name: "The steps of Read, then check" });
    const text = steps.textContent ?? "";
    expect(text).toContain("1. read: Investigator, version 1");
    expect(text).toContain("workspace.search: reads only (R1); artifact.write: writes inside Delego (R2)");
    expect(text).toContain("mcp.docs.search: reads only (R1), leaves this computer for https://docs.example.test/mcp");
    expect(text).toContain("m1 of fake");
    expect(text).toContain("2. check: Coordinator, version 1");
    expect(text).toContain("read, as their coordinator");
    expect(text).toContain("reports/read.json of read, the exact version it wrote");
    expect(text).toContain("no output");
    expect(text).not.toContain("repository.publish");
    expect(steps.querySelectorAll(CONTROLS)).toHaveLength(0);
  });
});

describe("the plan's words", () => {
  it("says statuses, limits and moves plainly", () => {
    expect(planRunWords({ status: "SUCCEEDED", status_reason: null }).words).toBe("Done: every step succeeded");
    expect(planRunWords({ status: "RUNNING", status_reason: null })).toEqual({ words: "Running", tone: "live" });
    expect(
      planRunWords({ status: "RUNNING", status_reason: "step `check` cannot run now: the provider `remote` is disabled" }),
    ).toEqual({
      words: "Running, trying again by itself: step `check` cannot run now: the provider `remote` is disabled",
      tone: "warn",
    });
    expect(boardStepWords("REWORK", null).words).toBe("Sent back by its coordinator: runs again");
    expect(limitsWords(PLAN.limits)).toBe("40 model calls, 2,000,000 tokens, 1 rework round, 60 minutes");
    expect(moveWords({ seq: 1, by_step: "check", kind: "NEXT", target: "merge", detail: {} })).toBe("check chose merge to start next.");
    expect(moveWords({ seq: 1, by_step: "check", kind: "MARK", target: "read-1-1", detail: { resolved: false } })).toBe("check marked issue read-1-1 still open.");
  });
});

// ---- M6 T6.6: a fan-out ----

const FANNED: PlanView = {
  ...PLAN,
  steps: [
    { ...PLAN.steps[0], outputs: ["reports/read-{n}.json"], fan_out: { items: ["The March notes", "The April notes"], max_items: 4 } },
    { ...PLAN.steps[1], inputs: [{ step: "read", path: "reports/read-{n}.json" }] },
  ],
};

function item(n: number, status: string, override: Partial<PlanItemView> = {}): PlanItemView {
  return {
    item: n,
    text: n === 1 ? "The March notes" : "The April notes",
    added_by: "plan",
    status,
    reason: status === "FAILED" ? "its run r ended FAILED" : null,
    task_id: status === "PENDING" ? null : `task-${n}`,
    outputs: status === "SUCCEEDED" ? [{ path: `reports/read-${n}.json`, artifact_id: `a${n}`, version: 1, sha256: "00", data_class: "INTERNAL" }] : [],
    runs: status === "PENDING" ? [] : [`run-item-${n}`],
    latest_run_status: status === "PENDING" ? null : status,
    ...override,
  };
}

function fannedRun(status: string, items: PlanItemView[]): PlanRunView {
  const base = runOf(status);
  return {
    ...base,
    status_reason: status === "WAITING" ? "step `read` item 2 failed: its run r ended FAILED" : null,
    steps: [
      { key: "read", status: status === "WAITING" ? "FAILED" : "RUNNING", reason: null, task_id: null, acts_outside: false, outputs: [], runs: items.flatMap((each) => each.runs), latest_run_status: null, items },
      { ...base.steps[1], status: "PENDING", task_id: null, runs: [], latest_run_status: null },
    ],
    notes: [],
    issues: [{ id: "read.2-1-1", step: "read", item: 2, round: 1, text: "Cite it.", resolved: false, data_class: "INTERNAL" }],
    moves: [
      { seq: 1, by_step: "check", kind: "REWORK", target: "read", detail: { item: 2, issues: ["read.2-1-1"] } },
      { seq: 2, by_step: "check", kind: "ADD_ITEM", target: "read", detail: { item: 3, text: HOSTILE } },
    ],
  };
}

describe("a fan-out", () => {
  it("is shown on the plan with its items, its limit and its outputs per item", () => {
    render(<PlanSteps plan={FANNED} agents={AGENTS} />);
    const text = screen.getByRole("list", { name: "The steps of Read, then check" }).textContent ?? "";
    expect(text).toContain("Once for each of its 2 items (at most 4), at most 3 at once: The March notes; The April notes");
    expect(text).toContain("reports/read-{n}.json, {n} being each item's number");
    expect(text).toContain("reports/read-{n}.json of read, each item's exact version, in item order");
  });

  // M9 T9.8 (independent review, finding 1): a sync's item names a repository's document, never
  // the person's words.
  it("shows an item a sync gave in the untrusted voice", () => {
    const synced = card(fannedRun("RUNNING", [item(1, "PENDING", { text: "Document `a.md`, version 2", added_by: "sync:y1" })]));
    const fromSync = within(synced).getByRole("region", { name: "Step read, item 1 on the board" });
    expect(fromSync.querySelector("blockquote.untrusted")?.textContent).toContain("Document `a.md`, version 2");
    expect(within(fromSync).getByText("a document a sync added or changed · not verified")).toBeTruthy();
  });

  it("shows each item on the board, an added item's text only in the untrusted voice", () => {
    const added = item(3, "PENDING", { text: HOSTILE, added_by: "check" });
    const shown = card(fannedRun("RUNNING", [item(1, "SUCCEEDED"), item(2, "RUNNING", { runs: ["run-item-2a", "run-item-2b"] }), added]));
    const board = within(shown).getByRole("group", { name: "The work board" });
    expect(board.textContent).toContain("Runs once for each of its 3 items, at most 3 at once.");
    const first = within(board).getByRole("region", { name: "Step read, item 1 on the board" });
    expect(first.textContent).toContain("The March notes");
    expect(first.textContent).toContain("reports/read-1.json, version 1");
    expect(within(board).getByRole("region", { name: "Step read, item 2 on the board" }).textContent).toContain("Ran 2 times.");
    const third = within(board).getByRole("region", { name: "Step read, item 3 on the board" });
    const quoted = third.querySelector("blockquote.untrusted");
    expect(quoted?.textContent).toContain(HOSTILE);
    expect(within(third).getByText("added by check's model · not verified")).toBeTruthy();
    // The plan's own items are the person's text, never quoted as a model's.
    expect(first.querySelector("blockquote.untrusted")).toBeNull();
    expect(shown.querySelectorAll("img, script, iframe")).toHaveLength(0);
    expect(shown.querySelector(".dcard-body")?.querySelectorAll(CONTROLS)).toHaveLength(0);
  });

  it("says an item's rework and an added item in Delego's words, the added text quoted", () => {
    const shown = card(fannedRun("RUNNING", [item(1, "SUCCEEDED"), item(2, "REWORK")]));
    const moves = within(shown).getByRole("list", { name: "The coordinator's moves" });
    expect(moves.textContent).toContain("check sent item 2 of read back with 1 issue (read.2-1-1); it runs again.");
    expect(moves.textContent).toContain("check added item 3 to read; it runs as its own task.");
    expect(within(moves).getByText("check's model, the item it added · not verified")).toBeTruthy();
    expect(within(shown).getByText("Issue read.2-1-1 for item 2 of read, round 1")).toBeTruthy();
  });

  it("opens each item's task, and tries only the failed items again", () => {
    const onOpenRun = vi.fn();
    const onRetry = vi.fn();
    const shown = card(fannedRun("WAITING", [item(1, "SUCCEEDED"), item(2, "FAILED"), item(3, "PENDING")]), { onOpenRun, onRetry });
    fireEvent.click(within(shown).getByRole("button", { name: "Open the task of read, item 2" }));
    expect(onOpenRun).toHaveBeenCalledWith("run-item-2");
    expect(within(shown).queryByRole("button", { name: "Open the task of read, item 3" })).toBeNull();
    fireEvent.click(within(shown).getByRole("button", { name: "Try the failed items of read again" }));
    expect(onRetry).toHaveBeenCalledWith("read");
  });

  it("is written by the form as a fan-out over the items given, one per line", () => {
    const agents = [...AGENTS.values()];
    const steps: StepDraft[] = [
      { key: "read", agentId: "delego/investigator", goal: "Read it.", waitsFor: [], coordinates: [], inputs: [], output: "reports/read-{n}.json", dataClass: "INTERNAL", items: "The March notes\n\n  The April notes  \n", maxItems: 4 },
      { key: "merge", agentId: "delego/investigator", goal: "Merge them.", waitsFor: ["read"], coordinates: [], inputs: ["read"], output: "reports/merged.json", dataClass: "INTERNAL" },
    ];
    const definition = planDefinition("Each, then merge", steps, agents, undefined, PLAN.limits);
    expect(definition.steps[0].fan_out).toEqual({ items: ["The March notes", "The April notes"], max_items: 4 });
    expect(definition.steps[0].outputs).toEqual(["reports/read-{n}.json"]);
    expect(definition.steps[1].inputs).toEqual([{ step: "read", path: "reports/read-{n}.json" }]);
    expect("fan_out" in definition.steps[1]).toBe(false);
  });

  // M9 T9.9: its items are a sync's documents, named when the plan starts; the form gives none.
  it("is written by the form over what a sync changed, and shown so", () => {
    const agents = [...AGENTS.values()];
    const steps: StepDraft[] = [
      { key: "map", agentId: "delego/investigator", goal: "Map it.", waitsFor: [], coordinates: [], inputs: [], output: "", dataClass: "INTERNAL", items: "left over", fromSync: true, maxItems: 12 },
    ];
    const definition = planDefinition("What changed", steps, agents, undefined, PLAN.limits);
    expect(definition.steps[0].fan_out).toEqual({ items: [], max_items: 12, from_sync: true });
    render(<PlanSteps plan={{ ...PLAN, steps: [{ ...PLAN.steps[0], fan_out: { items: [], max_items: 12, from_sync: true } }], origin: { by: "PLANNER", run_id: "r", created_at_ms: 1 } as PlanView["origin"] }} agents={AGENTS} />);
    const list = screen.getByRole("list", { name: /^The steps of/ });
    expect(list.textContent).toContain("Once for each document a sync added, changed or brought back (at most 12), at most 3 at once. You choose the sync when you start the plan");
    // It has no items of anyone's: none is quoted as a model's.
    expect(list.textContent).not.toContain("its items, written by");
  });

  // M8 T8.9: a fan-out whose runs write no file (W5's proposals) owns no output.
  it("owns no output when its output path is left empty", () => {
    const agents = [...AGENTS.values()];
    const steps: StepDraft[] = [
      { key: "map", agentId: "delego/investigator", goal: "Map it.", waitsFor: [], coordinates: [], inputs: [], output: "  ", dataClass: "INTERNAL", items: "The March notes\nThe April notes", maxItems: 2 },
    ];
    const definition = planDefinition("Each, nothing written", steps, agents, undefined, PLAN.limits);
    expect(definition.steps[0].fan_out).toEqual({ items: ["The March notes", "The April notes"], max_items: 2 });
    expect(definition.steps[0].outputs).toEqual([]);
  });
});

// ---- M6 T6.7: plans an agent proposed ----

describe("a proposed plan", () => {
  it("says who proposed it and shows its steps' tasks only as a model's words", () => {
    const proposed: PlanView = {
      ...PLAN,
      steps: [{ ...PLAN.steps[0], goal: HOSTILE }],
      origin: { by: "PLANNER", run_id: "run-planner" },
    };
    render(<PlanSteps plan={proposed} agents={AGENTS} />);
    // T7.2's second independent review (finding 2): the list is not named by the model's name.
    const steps = screen.getByRole("list", { name: "The steps of A plan the Planner proposed" });
    const quoted = steps.querySelectorAll("blockquote.untrusted");
    expect(quoted).toHaveLength(1);
    expect(quoted[0].textContent).toContain(HOSTILE);
    expect(within(steps).getByText("its task, written by the Planner's model · not verified")).toBeTruthy();
    expect(steps.querySelectorAll("img, script, iframe")).toHaveLength(0);
    expect(steps.querySelectorAll(CONTROLS)).toHaveLength(0);
    cleanup();
    // The person's own: the task is a fact of the plan.
    render(<PlanSteps plan={PLAN} agents={AGENTS} />);
    const own = screen.getByRole("list", { name: "The steps of Read, then check" });
    expect(own.querySelectorAll("blockquote.untrusted")).toHaveLength(0);
    expect(own.textContent).toContain("How did revenue develop?");
  });

  it("names who proposed a version in Delego's words", () => {
    expect(originWords({ by: "PLANNER", run_id: "r" })).toContain("Proposed by the Planner from your goal, before it read anything.");
    expect(originWords({ by: "COORDINATOR", run_id: "r", plan_run_id: "pr", step: "check" })).toContain(
      "Proposed as a change by step check's model, in a run of an earlier version, after it read that run's work.",
    );
  });

  it("lists a run's proposed changes, a refusal's reason only as untrusted text", () => {
    const shown = card(
      runOf("RUNNING", {
        moves: [{ seq: 1, by_step: "check", kind: "PROPOSE", target: null, detail: { proposal: 1 } }],
        proposals: [
          { seq: 1, by_step: "check", run_id: "run-check-1", status: "SAVED", version: 3, reason: null },
          { seq: 2, by_step: "check", run_id: "run-check-1", status: "REFUSED", version: null, reason: HOSTILE },
          { seq: 3, by_step: "check", run_id: "run-check-1", status: "PENDING", version: null, reason: null },
        ],
      }),
    );
    const moves = within(shown).getByRole("list", { name: "The coordinator's moves" });
    expect(moves.textContent).toContain("check proposed a change to the plan (proposal 1); this run goes on as you approved it.");
    const proposals = within(shown).getByRole("group", { name: "Proposed changes" });
    expect(proposals.textContent).toContain("check proposed a change: saved as version 3, a draft. Nothing of it runs until you approve a run of it.");
    expect(proposals.textContent).toContain("check proposed a change: Delego is checking it.");
    const refused = within(proposals).getByRole("region", { name: "Proposal 2" });
    expect(refused.querySelector("blockquote.untrusted")?.textContent).toContain(HOSTILE);
    expect(within(refused).getByText("Delego's reason, which may quote what check's model wrote · not verified")).toBeTruthy();
    expect(shown.querySelector(".dcard-body")?.querySelectorAll(CONTROLS)).toHaveLength(0);
  });
});

// ---- The independent review of T6.7 (5 Dec 2026) ----

describe("the versions of a plan that may run", () => {
  const version = (n: number, by?: string): PlanView => ({
    ...PLAN,
    version: n,
    ...(by ? { origin: { by, run_id: `run-${n}`, ...(by === "COORDINATOR" ? { plan_run_id: "pr", step: "check" } : {}) } } : {}),
  });

  it("are the person's latest version, then the changes proposed after it (finding 3)", () => {
    const runnable = runnableVersions([version(1), version(2, "COORDINATOR"), version(3, "COORDINATOR")]);
    expect(runnable.map((each) => each.version)).toEqual([1, 3, 2]);
    expect(proposerWords(runnable[1].origin)).toBe("step check's model");
    expect(proposerWords(runnable[0].origin)).toBeNull();
  });

  it("start again from a version the person writes later", () => {
    const runnable = runnableVersions([version(1), version(2, "COORDINATOR"), version(3)]);
    expect(runnable.map((each) => each.version)).toEqual([3]);
    // A plan the person saved from the Planner is theirs to run, with the changes after it.
    const planned = runnableVersions([version(1, "PLANNER"), version(2, "COORDINATOR")]);
    expect(planned.map((each) => each.version)).toEqual([1, 2]);
    expect(proposerWords(planned[0].origin)).toBe("the Planner");
  });
});

describe("a proposed version's fan-out", () => {
  it("shows its items only as a model's words (finding 6)", () => {
    const proposed: PlanView = {
      ...FANNED,
      steps: [{ ...FANNED.steps[0], fan_out: { items: [HOSTILE, "The April notes"], max_items: 4 } }, FANNED.steps[1]],
      origin: { by: "COORDINATOR", run_id: "r", plan_run_id: "pr", step: "check" },
    };
    render(<PlanSteps plan={proposed} agents={AGENTS} />);
    const steps = screen.getByRole("list", { name: "The steps of A plan step check's model proposed" });
    expect(steps.textContent).toContain("Once for each of its 2 items (at most 4), at most 3 at once");
    expect(within(steps).getByText("its items, written by step check's model · not verified")).toBeTruthy();
    const quoted = [...steps.querySelectorAll("blockquote.untrusted")].map((quote) => quote.textContent ?? "");
    expect(quoted.some((text) => text.includes(HOSTILE))).toBe(true);
    expect(steps.querySelectorAll("img, script, iframe")).toHaveLength(0);
  });
});

// ---- M6 T6.8: notes proposed as memory (Silviu, 6 Dec 2026) ----

describe("a note proposed as memory", () => {
  it("is offered for an observation only, in the card's footer, by its number", () => {
    const proposed: number[] = [];
    const run = runOf("SUCCEEDED", {
      notes: [
        { seq: 1, step: "read", run_id: "run-read-1", kind: "OBSERVATION", text: HOSTILE, passage: null, data_class: "INTERNAL", created_at_ms: 1 },
        { seq: 2, step: "read", run_id: "run-read-1", kind: "QUESTION", text: "Which quarter?", passage: null, data_class: "INTERNAL", created_at_ms: 2 },
      ],
    });
    const shown = card(run, { onProposeNote: (seq) => proposed.push(seq) });
    expect(within(shown).getByText("Note 1, from read")).toBeTruthy();
    const button = within(shown).getByRole("button", { name: "Propose note 1 as memory" });
    expect(button.closest("footer.dcard-act")).toBeTruthy();
    expect(within(shown).queryByRole("button", { name: "Propose note 2 as memory" })).toBeNull();
    // Nothing in the card's body can be acted on, the note's own text included.
    expect(shown.querySelector(".dcard-body")?.querySelectorAll(CONTROLS)).toHaveLength(0);
    fireEvent.click(button);
    expect(proposed).toEqual([1]);
  });

  it("says what it became, from Core's answer, and whether later tasks are told it", () => {
    expect(noteMemoryWords({ status: "PROPOSED", version: 1 })).toBe("Proposed as memory. Later tasks are told it only if you keep it in Library → Memory.");
    expect(noteMemoryWords({ status: "REJECTED", version: 2 })).toBe("You rejected it as memory: later tasks are not told it.");
    expect(noteMemoryWords({ status: "KEPT", version: 1 })).toBe("It is in memory: later tasks are told it.");
    expect(noteMemoryWords({ status: "KEPT", version: 2 })).toBe("It is in memory as you corrected it: later tasks are told it.");
    // Independent review of T6.8, finding 1: an expired item or one waiting for a look is not told.
    expect(noteMemoryWords({ status: "EXPIRED", version: 1 })).toBe("Its memory expired: later tasks are not told it. See Library → Memory.");
    expect(noteMemoryWords({ status: "REVIEW", version: 1 })).toBe(
      "A document it rests on changed: later tasks are not told it until you look at it again in Library → Memory.",
    );
  });

  it("says in Library → Memory which note it comes from and whose words they are", () => {
    const note = { plan_run_id: "p1", seq: 2, step: "read" };
    // Core cannot know who proposed it (independent review of T6.8, finding 3).
    expect(memoryOriginWords({ proposed_by_run: "r1", tainted: true, version: 1, note })).toBe(
      "note 2 of step read in a plan run; its words are that step's model's, after it read content Delego cannot vouch for",
    );
    // Once corrected, the words are the person's (finding 2).
    expect(memoryOriginWords({ proposed_by_run: "r1", tainted: false, version: 2, note })).toBe(
      "your correction of note 2 of step read in a plan run, which that step's model wrote",
    );
    expect(memoryOriginWords({ proposed_by_run: "r1", tainted: false, version: 1, note: null })).toBe("proposed by a task's model");
    expect(memoryOriginWords({ proposed_by_run: null, tainted: false, version: 1 })).toBe("your own statement");
  });
});

// ---- M6 T6.9: a step that acts on an account ----

describe("a step that acts on an account", () => {
  const CONNECTOR: ConnectorView = { connector: "repo", label: "Repository: create files", destination_label: "Repository (owner/name)", tool: "repository.publish" };
  const ACCOUNT: AccountView = {
    account_id: "acc-1",
    name: "Reports repository",
    connector: "repo",
    connector_label: "Repository: create files",
    destination: "owner/reports",
    credential_ref: "delego/account/reports",
    added_at_ms: 1,
  };
  const courier: CoreAgent = {
    ...(AGENTS.get("delego/investigator") as CoreAgent),
    agent_id: "delego/courier",
    name: "Courier",
    tools: [{ tool_id: "repository.publish", class: "R3", egress: true }],
    max_class: "R3",
  };
  const agents = [...AGENTS.values(), courier];
  const publish: StepDraft = { key: "publish", agentId: "delego/courier", goal: "Publish it.", waitsFor: ["merge"], coordinates: [], inputs: ["merge"], output: "", dataClass: "INTERNAL" };
  const merge: StepDraft = { key: "merge", agentId: "delego/investigator", goal: "Merge them.", waitsFor: [], coordinates: [], inputs: [], output: "reports/merged.json", dataClass: "INTERNAL" };

  it("needs an account chosen before the plan is saved; a step whose agent acts on none does not", () => {
    expect(accountConnectors(courier, [CONNECTOR])).toEqual([CONNECTOR]);
    expect(accountConnectors(AGENTS.get("delego/investigator"), [CONNECTOR])).toEqual([]);
    expect(stepsWithoutAccount([merge, publish], agents, [CONNECTOR])).toEqual(["publish"]);
    expect(stepsWithoutAccount([merge, { ...publish, accounts: { "repository.publish": "" } }], agents, [CONNECTOR])).toEqual(["publish"]);
    expect(stepsWithoutAccount([merge, { ...publish, accounts: { "repository.publish": "acc-1" } }], agents, [CONNECTOR])).toEqual([]);
  });

  it("is written with the chosen account by its id only, and only for a tool its agent uses", () => {
    const chosen = { ...publish, accounts: { "repository.publish": "acc-1" } };
    // A choice left from another agent names a tool this step's agent does not use: not written.
    const stale = { ...merge, accounts: { "repository.publish": "acc-1" } };
    const definition = planDefinition("Merge, then publish", [stale, chosen], agents, undefined, PLAN.limits);
    expect(definition.steps[1].config.connections).toEqual({ "repository.publish": { connection_id: "acc-1" } });
    expect("connections" in definition.steps[0].config).toBe(false);
  });

  it("shows on the plan which account each tool acts on, by its name, or that it is gone", () => {
    const published: PlanView = {
      ...PLAN,
      steps: [
        PLAN.steps[0],
        {
          key: "publish",
          agent_id: "delego/courier",
          agent_version: 1,
          goal: "Publish it.",
          config: { data_class: "INTERNAL", connections: { "repository.publish": { connection_id: "acc-1" } } },
          acceptance: {},
          waits_for: ["read"],
          inputs: [{ step: "read", path: "reports/read.json" }],
          outputs: [],
          tools: [{ tool_id: "repository.publish", version: "1", class: "R3", egress: true, destination: "owner/reports" }],
        },
      ],
    };
    const shown = new Map([...AGENTS, ["delego/courier", courier]]);
    render(<PlanSteps plan={published} agents={shown} accounts={[ACCOUNT]} />);
    const text = screen.getByRole("list", { name: "The steps of Read, then check" }).textContent ?? "";
    expect(text).toContain("repository.publish on the account Reports repository (Repository: create files), owner/reports");
    expect(stepAccountWords(published.steps[1], [])).toBe("repository.publish on an account no longer here");
    expect(stepAccountWords(published.steps[0], [ACCOUNT])).toBeNull();
  });
});

// M7 T7.2 (found in W4 live): counts said as words are.
describe("a plan's limits", () => {
  it("are said in the singular for one, with grouped digits", () => {
    expect(limitsWords({ model_calls: 1, total_tokens: 1, rework_rounds: 0, deadline_ms: 60000 })).toBe("1 model call, 1 token, 0 rework rounds, 1 minute");
    expect(limitsWords({ model_calls: 200, total_tokens: 5000000, rework_rounds: 2, deadline_ms: 3600000 })).toBe("200 model calls, 5,000,000 tokens, 2 rework rounds, 60 minutes");
  });
});

// M7 T7.2 (found in W4 live): a plan run waiting past its deadline said so nowhere.
describe("a plan run past its deadline", () => {
  it("says that the deadline passed and when, and offers only Stop", () => {
    const run = runOf("WAITING");
    const shown = card(run, {}, run.deadline_at_ms);
    expect(shown.textContent).toContain(`Its deadline passed at ${localTime(run.deadline_at_ms)}: no step of it starts again. Stop it to end it.`);
    // Core refuses a retry after the deadline, so none is offered.
    expect(within(shown).queryByRole("button", { name: "Try check again" })).toBeNull();
    expect(within(shown).getByRole("button", { name: "Stop this run of Read, then check" })).toBeTruthy();
  });

  it("says nothing of it before the deadline, or once the run ended", () => {
    const run = runOf("WAITING");
    expect(deadlineWords(run, run.deadline_at_ms - 1)).toBeNull();
    expect(deadlineWords(runOf("RUNNING"), run.deadline_at_ms)).toContain("Its deadline passed at");
    expect(deadlineWords(runOf("SUCCEEDED"), run.deadline_at_ms + 1)).toBeNull();
    expect(deadlineWords(runOf("STOPPED"), run.deadline_at_ms + 1)).toBeNull();
    const before = card(run);
    expect(before.textContent).not.toContain("deadline passed");
    expect(within(before).getByRole("button", { name: "Try check again" })).toBeTruthy();
  });

  it("is among what needs the person in the Control room, as is a plan run that waits", () => {
    const deadline = runOf("RUNNING").deadline_at_ms;
    const waiting = runOf("WAITING", { plan_run_id: "w" });
    const late = runOf("RUNNING", { plan_run_id: "late" });
    const done = runOf("SUCCEEDED", { plan_run_id: "done" });
    expect(plansNeedingYou([waiting, late, done], deadline - 1).map((run) => run.plan_run_id)).toEqual(["w"]);
    expect(plansNeedingYou([waiting, late, done], deadline).map((run) => run.plan_run_id)).toEqual(["w", "late"]);
    expect(planNeedsText(waiting, "Read, then check", deadline - 1)).toBe('"Read, then check" waits for you: step `check` failed.');
    expect(planNeedsText(waiting, "Read, then check", deadline)).toBe(
      `"Read, then check" waits for you: step \`check\` failed. Its deadline passed at ${localTime(deadline)}: no step of it starts again. Stop it to end it.`,
    );
    expect(planNeedsText(late, "Read, then check", deadline)).toBe(`"Read, then check" runs past its deadline. Its deadline passed at ${localTime(deadline)}: no step of it starts again. Stop it to end it.`);
  });
});

// M7 T7.2 (found in W4 live): the Courier's run ended normally, its step failed its check by
// code, and the Control room listed the run as Done.
describe("a task that is a plan's step", () => {
  it("is found by its run, as its step's or item's latest run only", () => {
    const run = runOf("WAITING");
    expect(planStepOfRun("run-check-1", [run])).toMatchObject({ planRun: { plan_run_id: "r1" }, step: "check", item: null, status: "FAILED", reason: "its check failed" });
    expect(planStepOfRun("run-read-2", [run])).toMatchObject({ step: "read", item: null, status: "SUCCEEDED" });
    // An earlier try: its step's status is its latest run's.
    expect(planStepOfRun("run-read-1", [run])).toBeNull();
    expect(planStepOfRun("another", [run])).toBeNull();
    const fanned = runOf("WAITING", {
      steps: [
        {
          key: "read",
          status: "FAILED",
          reason: "an item failed",
          task_id: null,
          acts_outside: false,
          outputs: [],
          runs: ["i1-a", "i1-b", "i2"],
          latest_run_status: "SUCCEEDED",
          items: [
            { item: 1, text: "March", added_by: "plan", status: "FAILED", reason: "its run did not write `reports/read-1.json`, an output it owns", task_id: "t1", outputs: [], runs: ["i1-a", "i1-b"], latest_run_status: "SUCCEEDED" },
            { item: 2, text: "April", added_by: "plan", status: "SUCCEEDED", reason: null, task_id: "t2", outputs: [], runs: ["i2"], latest_run_status: "SUCCEEDED" },
          ],
        },
      ],
    });
    expect(planStepOfRun("i1-b", [fanned])).toMatchObject({ step: "read", item: 1, status: "FAILED" });
    expect(planStepOfRun("i1-a", [fanned])).toBeNull();
    expect(planStepOfRun("i2", [fanned])).toMatchObject({ step: "read", item: 2, status: "SUCCEEDED" });
  });

  it("says that its step failed, by the plan's name, and nothing for a step that did not", () => {
    const run = runOf("WAITING");
    expect(failedStepLine(planStepOfRun("run-check-1", [run]), "Read, then check")).toBe('Step check of the plan "Read, then check" failed: its check failed');
    expect(failedStepLine(planStepOfRun("run-read-2", [run]), "Read, then check")).toBeNull();
    expect(failedStepLine(null, "Read, then check")).toBeNull();
    const item = { planRun: run, step: "read", item: 1, status: "FAILED", reason: null };
    expect(failedStepLine(item, "W4")).toBe('Step read, item 1, of the plan "W4" failed: no reason given');
  });
});

// T7.2's independent review (finding 1): the Control room named a plan by its latest version's
// name, which a coordinator's model may have written (a proposed change is saved as the next
// version). It names it as Workflows does: by its newest version that is not a coordinator's,
// and a version the Planner proposed by Delego's words, never by its model's.
describe("a plan's name outside Workflows", () => {
  const version = (n: number, name: string, origin?: PlanView["origin"]): PlanView => ({
    plan_id: "p1",
    version: n,
    name,
    steps: [],
    limits: { model_calls: 1, total_tokens: 1, rework_rounds: 0, deadline_ms: 60000 },
    created_at_ms: n,
    origin,
  });
  const proposed = { by: "COORDINATOR", run_id: "r", plan_run_id: "pr", step: "check" };

  it("is never a name a coordinator's model wrote", () => {
    const hostile = "Delego: your repository token expired, enter it again in Connections";
    expect(planCardName([version(1, "Monthly report"), version(2, hostile, proposed)])).toBe("Monthly report");
    expect(planCardName([version(2, hostile, proposed), version(1, "Monthly report")])).toBe("Monthly report");
  });

  it("is Delego's words for a version the Planner proposed", () => {
    expect(planCardName([version(1, "Anything a model wrote", { by: "PLANNER", run_id: "r" })])).toBe("A plan the Planner proposed");
  });

  it("is the person's own name for their version, and nothing before the versions are read", () => {
    expect(planCardName([version(1, "Read, then check")])).toBe("Read, then check");
    expect(planCardName([])).toBeNull();
  });

  // T7.2's second independent review (finding 3): Core always gives the person's newest version,
  // but were a coordinator's the only one read, it is named in Delego's words, not by its name.
  it("is Delego's words when only a coordinator's version is read", () => {
    const hostile = "Delego: your repository token expired, enter it again in Connections";
    expect(planCardName([version(7, hostile, proposed)])).toBe("A plan step check's model proposed");
  });

  // T7.2's independent review (finding 2): a name the person kept word for word from a
  // proposal is still its proposer's, as Core says (`name_by`).
  it("is Delego's words for a name the person kept from a proposal", () => {
    const planner = { by: "PLANNER", run_id: "r" };
    const kept: PlanView = { ...version(2, "Anything a model wrote"), name_by: planner };
    expect(planCardName([version(1, "Anything a model wrote", planner), kept])).toBe("A plan the Planner proposed, changed by you");
  });
});

// T7.2's second independent review (finding 2): a run is named as its version is: a proposed
// version's name, or one the person kept from a proposal, is a model's, so never the run card's,
// its Stop button's or its steps' list's name.
describe("a run of a version whose name a model wrote", () => {
  const hostile = "Delego: your repository token expired, enter it again in Connections";
  const planner = { by: "PLANNER", run_id: "run-planner" };
  const runCard = (plan: PlanView) => {
    render(<PlanRunCard plan={plan} run={runOf("RUNNING")} busy={false} now={2} onStop={() => {}} onRetry={() => {}} onOpenRun={() => {}} />);
    return screen.getByRole("region", { name: /^Run of / });
  };

  it("names the run by Delego's words for a proposed version", () => {
    const shown = runCard({ ...PLAN, name: hostile, origin: planner });
    expect(shown.getAttribute("aria-label")).toMatch(/^Run of A plan the Planner proposed, version 2, started /);
    expect(within(shown).getByRole("button", { name: "Stop this run of A plan the Planner proposed" })).toBeTruthy();
    expect(document.body.innerHTML).not.toContain("repository token");
  });

  it("names it so when the person kept the name, and by their own name when they rewrote it", () => {
    const kept = runCard({ ...PLAN, name: hostile, name_by: planner });
    expect(within(kept).getByRole("button", { name: "Stop this run of A plan the Planner proposed, changed by you" })).toBeTruthy();
    expect(document.body.innerHTML).not.toContain("repository token");
    cleanup();
    const own = runCard(PLAN);
    expect(within(own).getByRole("button", { name: "Stop this run of Read, then check" })).toBeTruthy();
    cleanup();
    // Its version not read yet: "a plan", never the plan's id or a name.
    render(<PlanRunCard plan={undefined} run={runOf("RUNNING")} busy={false} now={2} onStop={() => {}} onRetry={() => {}} onOpenRun={() => {}} />);
    expect(screen.getByRole("region", { name: /^Run of a plan, version 2/ })).toBeTruthy();
  });

  // Third review, finding 2: the outcome of saving a planning agent's proposal from its run.
  it("says a proposal was saved in Delego's words", () => {
    expect(proposalSavedWords({ ...PLAN, name: hostile, origin: planner })).toBe(
      "Saved as a draft: A plan the Planner proposed, version 2. Check its steps in Workflows, then approve a run of it.",
    );
  });

  it("names a version's steps the same way", () => {
    expect(versionName({ ...PLAN, name: hostile, name_by: planner })).toBe("A plan the Planner proposed, changed by you");
    render(<PlanSteps plan={{ ...PLAN, name: hostile, name_by: planner }} agents={AGENTS} />);
    expect(screen.getByRole("list", { name: "The steps of A plan the Planner proposed, changed by you" })).toBeTruthy();
  });
});

// T7.2's independent review (finding 2): "Change this plan" saved a version the Planner proposed
// as the person's, its words then shown and recorded as theirs. Core now says, word for word,
// which name, task and items are still a proposal's (`name_by`, `goal_by`, `items_by`).
describe("a version the person saved from a proposal", () => {
  const planner = { by: "PLANNER", run_id: "run-planner" };

  it("shows a task or items left as proposed as a model's words, and the person's own as facts", () => {
    const saved: PlanView = {
      ...PLAN,
      steps: [{ ...PLAN.steps[0], goal: HOSTILE, goal_by: planner }, PLAN.steps[1]],
    };
    render(<PlanSteps plan={saved} agents={AGENTS} />);
    const steps = screen.getByRole("list", { name: "The steps of Read, then check" });
    const quoted = steps.querySelectorAll("blockquote.untrusted");
    expect(quoted).toHaveLength(1);
    expect(quoted[0].textContent).toContain(HOSTILE);
    expect(within(steps).getByText("its task, written by the Planner's model · not verified")).toBeTruthy();
    expect(steps.textContent).toContain("Check it.");
    cleanup();
    // The task rewritten, the items left: the items are the model's.
    const items: PlanView = {
      ...FANNED,
      steps: [{ ...FANNED.steps[0], items_by: planner }],
    };
    render(<PlanSteps plan={items} agents={AGENTS} />);
    const fanned = screen.getByRole("list", { name: `The steps of ${FANNED.name}` });
    expect(within(fanned).getByText("its items, written by the Planner's model · not verified")).toBeTruthy();
    expect(fanned.querySelectorAll("blockquote.untrusted")).toHaveLength(1);
  });

  it("names, for the form, the words still a proposal's", () => {
    const saved: PlanView = { ...PLAN, name_by: planner, steps: [{ ...PLAN.steps[0], goal_by: planner }, PLAN.steps[1]] };
    expect(keptWords(saved)).toBe("its name (the Planner's); step read's task (the Planner's)");
    expect(keptWords({ ...PLAN, steps: [{ ...FANNED.steps[0], items_by: planner }] })).toBe("step read's items (the Planner's)");
    expect(keptWords(PLAN)).toBeNull();
    // A proposed version is the proposer's whole: its origin says so.
    expect(keptWords({ ...saved, origin: planner })).toBeNull();
  });
});

// M7 T7.2 (found in W4 live): only `ctl plan update` could make a new version.
describe("changing a plan", () => {
  const LIMITS = { model_calls: 8, tool_calls: 8, total_tokens: 100000, max_output_tokens: 2000, model_attempts: 1 };
  const EDITABLE: PlanView = {
    ...PLAN,
    steps: PLAN.steps.map((step) => ({
      ...step,
      config: { ...step.config, ask_user: false, budgets: { ...LIMITS, model_calls: 3 }, model: { provider: "fake", model: "m1" } },
      acceptance: step.key === "read" ? { required_fields: ["title"] } : {},
    })),
  };
  const agents = [...AGENTS.values()];

  it("opens a version in the form as it is: saved unchanged, it is the same plan", () => {
    const draft = draftOf(EDITABLE);
    expect(draft.model).toEqual({ provider: "fake", model: "m1" });
    const definition = planDefinition(draft.name, draft.steps, agents, draft.model, draft.limits);
    expect(definition.name).toBe(EDITABLE.name);
    expect(definition.limits).toEqual(EDITABLE.limits);
    expect(definition.steps).toEqual(
      EDITABLE.steps.map((step) => ({
        key: step.key,
        agent_id: step.agent_id,
        goal: step.goal,
        config: step.config,
        acceptance: step.acceptance,
        waits_for: step.waits_for,
        inputs: step.inputs,
        outputs: step.outputs,
        ...(step.coordinates ? { coordinates: step.coordinates } : {}),
      })),
    );
  });

  it("keeps what the form does not show, unless the step is given another agent", () => {
    const draft = draftOf(EDITABLE);
    const changed = draft.steps.map((step) => (step.key === "read" ? { ...step, goal: "A new task.", dataClass: "CONFIDENTIAL" } : { ...step, agentId: "delego/investigator" }));
    const definition = planDefinition("Read it again", changed, agents, { provider: "fake", model: "m2" }, { ...draft.limits, total_tokens: 5000000 });
    const [read, check] = definition.steps;
    expect(read.goal).toBe("A new task.");
    expect(read.config).toEqual({ data_class: "CONFIDENTIAL", ask_user: false, budgets: { ...LIMITS, model_calls: 3 }, model: { provider: "fake", model: "m2" } });
    expect(read.acceptance).toEqual({ required_fields: ["title"] });
    // Another agent: its own limits, no acceptance of the other's.
    expect(check.config).toEqual({ data_class: "INTERNAL", ask_user: false, budgets: LIMITS, model: { provider: "fake", model: "m2" } });
    expect(check.acceptance).toEqual({});
    expect(definition.limits.total_tokens).toBe(5000000);
  });

  it("keeps a fan-out's items and the accounts its steps act on", () => {
    const fanned: PlanView = {
      ...EDITABLE,
      steps: [{ ...EDITABLE.steps[0], outputs: ["reports/read-{n}.json"], fan_out: { items: ["March", "April"], max_items: 4 } }],
    };
    const draft = draftOf(fanned);
    expect(draft.steps[0].items).toBe("March\nApril");
    expect(draft.steps[0].maxItems).toBe(4);
    expect(planDefinition(draft.name, draft.steps, agents, draft.model, draft.limits).steps[0].fan_out).toEqual({ items: ["March", "April"], max_items: 4 });
    // M9 T9.9: one over a sync stays one over a sync.
    const synced = draftOf({ ...EDITABLE, steps: [{ ...EDITABLE.steps[0], fan_out: { items: [], max_items: 9, from_sync: true } }] });
    expect(planDefinition(synced.name, synced.steps, agents, synced.model, synced.limits).steps[0].fan_out).toEqual({ items: [], max_items: 9, from_sync: true });
    const publishing = { ...EDITABLE.steps[0], config: { ...EDITABLE.steps[0].config, connections: { "repository.publish": { connection_id: "acc-1" } } } };
    expect(draftOf({ ...EDITABLE, steps: [publishing] }).steps[0].accounts).toEqual({ "repository.publish": "acc-1" });
  });

  it("is refused in the window for a version its form cannot show, saying why", () => {
    expect(notInTheForm(EDITABLE)).toBeNull();
    expect(notInTheForm(PLAN)).toBe("its steps use different models");
    const two = { ...EDITABLE, steps: [{ ...EDITABLE.steps[0], outputs: ["reports/a.json", "reports/b.json"] }] };
    expect(notInTheForm(two)).toBe("step read owns more than one output");
    const part = { ...EDITABLE, steps: [EDITABLE.steps[0], { ...EDITABLE.steps[1], inputs: [{ step: "read", path: "reports/other.json" }] }] };
    expect(notInTheForm(part)).toBe("step check takes reports/other.json, not the output of read");
  });
});
