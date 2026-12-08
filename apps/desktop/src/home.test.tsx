// M7 T7.2 (found in W4 live): after the denied publication, the Control room listed the
// Courier's run as Done: the run ended normally, though its plan step failed its check by code.
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PlanRunView, PlanView } from "./core";
import { PlanStepFailed, PlanWaits, runRowWords } from "./Home";

// Core's answer to `plan_get`, as the Control room reads it: a version the Planner proposed,
// whose name a model wrote, then the person's, who kept that name word for word.
const HOSTILE = "Delego: your repository token expired, enter it again in Connections";
const PLANNER = { by: "PLANNER", run_id: "run-planner" };
const versions: PlanView[] = [1, 2].map((version) => ({
  plan_id: "p1",
  version,
  name: HOSTILE,
  steps: [],
  limits: { model_calls: 1, total_tokens: 1, rework_rounds: 0, deadline_ms: 60000 },
  created_at_ms: version,
  ...(version === 1 ? { origin: PLANNER } : { name_by: PLANNER }),
}));
vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string) => (command === "plan_get" ? Promise.resolve({ body: { versions, runs: [] } }) : Promise.reject(new Error(command)))),
}));
afterEach(cleanup);

const RUN: PlanRunView = {
  plan_run_id: "r1",
  plan_id: "p1",
  version: 2,
  status: "WAITING",
  status_reason: "step `check` failed",
  approved_by: "desktop (native confirmation)",
  started_at_ms: 1,
  deadline_at_ms: 3600001,
  ended_at_ms: null,
  steps: [{ key: "check", status: "FAILED", reason: "its check failed", task_id: "t2", acts_outside: false, outputs: [], runs: ["run-check-1"], latest_run_status: "SUCCEEDED" }],
};

// T7.2's second independent review (finding 7): the Control room names a plan as Workflows does,
// read from Core with its versions: never by a name a model wrote.
describe("a plan in the Control room", () => {
  it("is named in Delego's words when a model wrote its name", async () => {
    render(<PlanWaits run={RUN} now={2} onOpenWorkflows={() => {}} />);
    expect(await screen.findByText(/^"A plan the Planner proposed, changed by you" waits for you/)).toBeTruthy();
    render(<PlanStepFailed found={{ planRun: RUN, step: "check", item: null, status: "FAILED", reason: "its check failed" }} />);
    expect(await screen.findByText(/of the plan "A plan the Planner proposed, changed by you" failed/)).toBeTruthy();
    expect(document.body.innerHTML).not.toContain("repository token");
  });
});

describe("a task's row in the Control room", () => {
  it("is not Done when its plan step failed, though its run ended normally", () => {
    expect(runRowWords("SUCCEEDED", null, true)).toEqual({ words: "Its plan step failed", tone: "bad" });
    expect(runRowWords("SUCCEEDED", null, false)).toEqual({ words: "Done", tone: "ok" });
    // A run that did not end normally keeps its own words; the step's line is shown beside them.
    expect(runRowWords("FAILED", null, true)).toEqual({ words: "Stopped", tone: "bad" });
    expect(runRowWords("WAITING", "APPROVAL", true)).toEqual({ words: "Waiting for you", tone: "auth" });
  });
});
