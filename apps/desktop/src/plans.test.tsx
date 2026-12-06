// M6 T6.5 with T6.10: fast tests of the plan's screens (ux.md §4.5). A plan run's notes, the
// issues a coordinator found and the reason of a stop are text a model wrote: they are shown in
// the untrusted voice, as text, and nothing in them can be acted on. The moves are in Delego's
// words. Every action is in the run card's footer.
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AccountView, ConnectorView, CoreAgent, PlanItemView, PlanRunView, PlanView } from "./core";
import { memoryOriginWords } from "./Memory";
import { PlanRunCard, PlanSteps, type StepDraft, accountConnectors, boardStepWords, limitsWords, moveWords, noteMemoryWords, originWords, planDefinition, planRunWords, proposerWords, runnableVersions, stepAccountWords, stepsWithoutAccount } from "./Plans";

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

function card(run: PlanRunView, handlers: { onStop?: () => void; onRetry?: (step: string) => void; onOpenRun?: (id: string) => void; onProposeNote?: (seq: number) => void } = {}) {
  render(<PlanRunCard plan={PLAN} run={run} busy={false} onStop={handlers.onStop ?? (() => {})} onRetry={handlers.onRetry ?? (() => {})} onOpenRun={handlers.onOpenRun ?? (() => {})} onProposeNote={handlers.onProposeNote} />);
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
    const steps = screen.getByRole("list", { name: "The steps of Read, then check" });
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
    const steps = screen.getByRole("list", { name: "The steps of Read, then check" });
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
