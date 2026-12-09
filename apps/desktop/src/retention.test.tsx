// M7 T7.9: Settings → Engine → Retention offers four rules, says what goes and what stays, says
// honestly that a deleted payload stays in a backup until that backup is replaced, and shows the
// last sweep.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BACKUP_TRUTH, RetentionCard, ruleText, sweepText } from "./Retention";
import { linesOf } from "./Conversation";
import { memoryOriginWords } from "./Memory";
import { notesDeletedText } from "./Plans";
import type { RetentionState, RunState } from "./core";

const calls = vi.hoisted(() => ({ answers: new Map<string, unknown>(), sent: [] as [string, unknown][] }));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    return Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
});

function state(override: Partial<RetentionState> = {}): RetentionState {
  return {
    run_content: "DAYS_90",
    choices: ["DAYS_30", "DAYS_90", "DAYS_365", "NEVER"],
    logs_days: 30,
    ...override,
  };
}

describe("retention's words", () => {
  it("name each rule and say what a sweep did", () => {
    expect(ruleText("DAYS_30")).toBe("30 days");
    expect(ruleText("DAYS_90")).toBe("90 days");
    expect(ruleText("DAYS_365")).toBe("A year");
    expect(ruleText("NEVER")).toBe("Never");
    expect(
      sweepText({ at_ms: Date.UTC(2026, 11, 9, 3), run_content: "DAYS_90", runs: 2, payloads: 9, plan_runs: 1, notes: 3, logs: 4 }),
    ).toMatch(/: the content of 2 tasks, the notes of 1 plan run and 4 log files$/);
    expect(
      sweepText({ at_ms: Date.UTC(2026, 11, 9, 3), run_content: "DAYS_90", runs: 1, payloads: 3, plan_runs: 0, notes: 0, logs: 0, failed: 2 }),
    ).toMatch(/: the content of 1 task\. 2 tasks could not be deleted now; Delego tries again at the next check$/);
    expect(sweepText({ at_ms: Date.UTC(2026, 11, 9, 3), run_content: "NEVER", runs: 0, payloads: 0, plan_runs: 0, notes: 0, logs: 0 })).toMatch(
      /: nothing was due$/,
    );
  });
});

describe("Settings → Engine: retention", () => {
  it("offers the four rules, says what stays and that backups keep what was deleted", async () => {
    calls.answers.set(
      "retention_get",
      state({ last_sweep: { at_ms: Date.UTC(2026, 11, 9, 3), run_content: "DAYS_90", runs: 1, payloads: 5, plan_runs: 0, notes: 0, logs: 0 } }),
    );
    render(<RetentionCard />);
    const rule = await screen.findByRole("radiogroup", { name: "Delete a task's content after it ends" });
    const options = Array.from(rule.querySelectorAll("input[type=radio]")) as HTMLInputElement[];
    expect(options.map((option) => option.value)).toEqual(["DAYS_30", "DAYS_90", "DAYS_365", "NEVER"]);
    await waitFor(() => expect((screen.getByLabelText("90 days") as HTMLInputElement).checked).toBe(true));
    expect(screen.getByText(BACKUP_TRUTH)).toBeTruthy();
    expect(screen.getByText(/Logs are deleted 30 days after their day/)).toBeTruthy();
    expect(screen.getByText(/the content of 1 task$/)).toBeTruthy();
  });

  it("sets the rule the person chooses, with no confirmation", async () => {
    calls.answers.set("retention_get", state());
    calls.answers.set("retention_set", state({ run_content: "NEVER" }));
    render(<RetentionCard />);
    fireEvent.click(await screen.findByLabelText("Never"));
    await waitFor(() => expect(calls.sent).toContainEqual(["retention_set", { run_content: "NEVER" }]));
    await waitFor(() => expect((screen.getByLabelText("Never") as HTMLInputElement).checked).toBe(true));
    expect(await screen.findByRole("status")).toHaveProperty("textContent", "From now on a task's content is kept.");
  });
});

describe("what a page says once content was deleted", () => {
  const deleted = { deleted_at_ms: Date.UTC(2027, 2, 9, 3), rule_days: 90 };

  it("a task's conversation says its content was deleted, and when", () => {
    const state: RunState = {
      run_id: "r1",
      goal: "Send the Q3 report",
      status: "SUCCEEDED",
      waiting_reason: null,
      cancel_requested: false,
      detail: {},
      pinned: { skill: null, model: null, data_class: null, max_class: null, tools: null, budgets: null, ask_user: false },
      follows: null,
      follow_ups: [],
      content_deleted: deleted,
    };
    const events = [
      { gseq: 1, seq: 1, kind: "operation.proposed", payload: { operation_id: "o1", kind: "MODEL" } },
      { gseq: 2, seq: 2, kind: "operation.succeeded", payload: null },
      { gseq: 3, seq: 3, kind: "run.succeeded", payload: { checks: "passed" } },
    ];
    const lines = linesOf(state, events);
    expect(lines.map((line) => line.kind)).toEqual(["you", "deleted", "end"]);
    expect(lines[1].text).toMatch(/^What the model answered, what its tools returned, its questions and your answers were deleted on .*, 90 days after the task ended \(Settings → Engine → Retention\)\. The task, its history, its summary and its outputs stay\.$/);
    expect(linesOf({ ...state, content_deleted: undefined }, events).map((line) => line.kind)).toEqual(["you", "end"]);
  });

  it("a plan run says its notes were deleted", () => {
    expect(notesDeletedText(deleted)).toMatch(/^Its notes were deleted on .*, 90 days after it ended \(Settings → Engine → Retention\)\.$/);
  });

  it("a fact kept from a deleted note says its note is gone", () => {
    const note = { plan_run_id: "p1", seq: 2, step: "read", source_deleted: true };
    expect(memoryOriginWords({ proposed_by_run: "r1", tainted: false, version: 1, note })).toBe(
      "note 2 of step read in a plan run; its words are that step's model's; the note itself was deleted under retention",
    );
  });
});
