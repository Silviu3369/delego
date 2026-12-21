// M9 T9.8: Library → Memory. A kept fact whose document has a newer version, or was removed from
// its source, waits in "Needs a look" saying so; keeping or correcting it again names exactly the
// newer versions and removals the window showed, so Core refuses the decision if they changed
// since. The WebView never sends a confirmation of its own: the shell asks natively.
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MemoryItemView } from "./core";
import { MemoryPlace } from "./Memory";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  sent: [] as [string, unknown][],
}));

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
  calls.answers.clear();
});

function fact(more: Partial<MemoryItemView> = {}): MemoryItemView {
  return {
    memory_item_id: "m1",
    memory_id: "mem-1",
    version: 1,
    statement: "FreightDesk runs on HFX-APP01.",
    sources: [{ source_id: "notes-v1", passage: 2 }],
    data_class: "INTERNAL",
    proposed_by_run: "run-1",
    tainted: true,
    status: "REVIEW",
    decided_by: "silviu",
    decided_at_ms: 1,
    expires_at_ms: null,
    supersedes: null,
    created_at_ms: 1,
    ...more,
  };
}

function sent(command: string): unknown[] {
  return calls.sent.filter(([name]) => name === command).map(([, args]) => args);
}

describe("a fact whose document changed", () => {
  it("says a newer version and a removal wait, and keeps it again naming both", async () => {
    calls.answers.set("memory_list", {
      items: [
        fact({
          newer_versions: ["notes-v2"],
          removals: [{ removal_id: "r1", source_id: "notes-v1", reason: "GONE", removed_at_ms: 1 }],
        }),
      ],
    });
    render(<MemoryPlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Fact FreightDesk runs on HFX-APP01." });
    expect(within(card).getByText("A document it rests on has a newer version: keeping it again says it still holds against it.")).toBeTruthy();
    expect(within(card).getByText("A document it rests on was removed from its source: no longer in its source.")).toBeTruthy();
    calls.answers.set("memory_keep", {});
    fireEvent.click(within(card).getByRole("button", { name: "Keep “FreightDesk runs on HFX-APP01.”…" }));
    await screen.findByText(/^Kept: /);
    const args = sent("memory_keep")[0];
    expect(args).toEqual({ memory_item_id: "m1", newer_versions: ["notes-v2"], removals: ["r1"] });
    expect(args).not.toHaveProperty("confirmed");
  });

  it("corrects it naming them, and names none for a fact with no change", async () => {
    calls.answers.set("memory_list", { items: [fact({ newer_versions: ["notes-v2"] }), fact({ memory_item_id: "m2", memory_id: "mem-2", statement: "Ana owns FreightDesk.", status: "PROPOSED" })] });
    render(<MemoryPlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Fact FreightDesk runs on HFX-APP01." });
    fireEvent.click(within(card).getByRole("button", { name: "Correct “FreightDesk runs on HFX-APP01.”…" }));
    fireEvent.change(within(card).getByRole("textbox", { name: "Your statement" }), { target: { value: "FreightDesk runs on HFX-APP02." } });
    calls.answers.set("memory_correct", {});
    fireEvent.click(within(card).getByRole("button", { name: "Keep the correction…" }));
    await screen.findByText(/^Corrected: /);
    expect(sent("memory_correct")).toEqual([{ memory_item_id: "m1", statement: "FreightDesk runs on HFX-APP02.", newer_versions: ["notes-v2"] }]);

    const other = screen.getByRole("region", { name: "Fact Ana owns FreightDesk." });
    calls.answers.set("memory_keep", {});
    fireEvent.click(within(other).getByRole("button", { name: "Keep “Ana owns FreightDesk.”…" }));
    await screen.findByText(/^Kept: /);
    expect(sent("memory_keep")).toEqual([{ memory_item_id: "m2" }]);
  });
});
