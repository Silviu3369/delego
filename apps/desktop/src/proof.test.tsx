// M7 T7.10: "Export proof…" says the proof's data class before the folder is chosen, sends only
// the run (the folder comes from the shell's dialog), and says what was written by the folder's
// own name.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ProofCard, exportedWords, proofNote } from "./Proof";
import type { RunExported } from "./core";

const calls = vi.hoisted(() => ({
  sent: [] as [string, unknown][],
  answer: null as null | { ok: true; body: unknown } | { ok: false; error: unknown },
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    const answer = calls.answer;
    if (answer && !answer.ok) {
      return Promise.reject(answer.error);
    }
    return Promise.resolve({ kind: "run.exported", body: answer?.body });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answer = null;
});

function exported(override: Partial<RunExported> = {}): RunExported {
  return {
    bundle_id: "b",
    run_id: "r1",
    folder: "delego-proof-20261209T100000Z-0190a000",
    data_class: "CONFIDENTIAL",
    exported_at_ms: 1,
    streams: [
      {
        stream: "RUN",
        stream_id: "r1",
        events: 14,
        head_seq: 14,
        head_hash: "ab".repeat(32),
        payloads: 11,
        payloads_deleted: 2,
        payloads_left_out: 0,
      },
    ],
    artifacts: 1,
    ...override,
  };
}

describe("a proof's words", () => {
  it("say its data class before the folder is chosen", () => {
    expect(proofNote("CONFIDENTIAL")).toContain("in clear, at the task's data class CONFIDENTIAL");
    expect(proofNote(null)).toContain("It holds them in clear");
    expect(proofNote("INTERNAL")).toContain("delego-verify.exe");
  });

  it("say what was written, by the folder's own name", () => {
    expect(exportedWords(exported())).toBe(
      "Written as delego-proof-20261209T100000Z-0190a000 in the folder you chose, at data class CONFIDENTIAL. The task: 14 events, 11 contents kept (2 deleted under retention); 1 output. It verifies.",
    );
    const step = exported({
      streams: [
        { ...exported().streams[0], payloads_deleted: 0 },
        { stream: "PLAN", stream_id: "p1", events: 9, head_seq: 9, head_hash: "cd".repeat(32), payloads: 8, payloads_deleted: 0, payloads_left_out: 1 },
      ],
      artifacts: 0,
    });
    expect(exportedWords(step)).toBe(
      "Written as delego-proof-20261209T100000Z-0190a000 in the folder you chose, at data class CONFIDENTIAL. The task: 14 events, 11 contents kept; its plan run: 9 events, 8 contents kept (1 other steps' notes left out); 0 outputs. It verifies.",
    );
  });
});

describe("Export proof…", () => {
  it("sends the run only and shows what was written", async () => {
    calls.answer = { ok: true, body: exported() };
    render(<ProofCard runId="r1" dataClass="CONFIDENTIAL" />);
    expect(screen.getByText(/at the task's data class CONFIDENTIAL/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Export proof…" }));
    await waitFor(() => expect(screen.getByRole("status").textContent).toContain("It verifies."));
    expect(calls.sent).toEqual([["run_export_choose", { run_id: "r1" }]]);
  });

  it("says when no folder was chosen, and why nothing was written", async () => {
    calls.answer = { ok: false, error: { code: "not_chosen", message: "no folder was chosen; no proof was written" } };
    render(<ProofCard runId="r1" dataClass="INTERNAL" />);
    fireEvent.click(screen.getByRole("button", { name: "Export proof…" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("No folder was chosen; no proof was written."));
    cleanup();
    calls.answer = { ok: false, error: { code: "refused", message: "choose a folder outside Delego's data folder for the proof" } };
    render(<ProofCard runId="r1" dataClass="INTERNAL" />);
    fireEvent.click(screen.getByRole("button", { name: "Export proof…" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("outside Delego's data folder"));
  });
});
