// M7 T7.15: the rail's watchlist read again once Core answers. Its first read fails while a data
// folder has no workspace (T7.4: no Core runs until the person starts one or restores a backup);
// the manual part on Silviu's computer saw it keep saying Core was not reachable afterwards,
// until the window was started again.
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { REFRESH_MS } from "./poll";

const NO_WORKSPACE = "Core is not reachable: this data folder has no workspace yet: start a new one or restore a backup";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refused: new Map<string, { code: string; message: string }>(),
  sent: [] as string[],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string) => {
    calls.sent.push(command);
    const refused = calls.refused.get(command);
    return refused ? Promise.reject(refused) : Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

// The watchlist keeps Core's last answer in its module: each test loads it afresh.
beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
});

async function rail() {
  const { WatchlistRail } = await import("./Watchlist");
  return <WatchlistRail go={() => {}} />;
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  calls.answers.clear();
  calls.refused.clear();
  calls.sent.length = 0;
});

async function settle() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

describe("the rail's watchlist", () => {
  it("is read again once Core answers, after a first read that found no Core", async () => {
    calls.refused.set("watchlist_get", { code: "core_unavailable", message: NO_WORKSPACE });
    calls.refused.set("run_list", { code: "core_unavailable", message: NO_WORKSPACE });
    render(await rail());
    await settle();
    expect(screen.getByText(NO_WORKSPACE)).toBeTruthy();

    // The person starts a new workspace: Core answers from now on.
    calls.refused.clear();
    calls.answers.set("watchlist_get", { items: [] });
    calls.answers.set("run_list", { runs: [] });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(REFRESH_MS);
    });
    await settle();

    expect(screen.queryByText(NO_WORKSPACE)).toBeNull();
    expect(screen.getByText("Pin a task or an agent to keep it here.")).toBeTruthy();
    expect(calls.sent.filter((command) => command === "watchlist_get").length).toBe(2);
  });

  it("is not read again while Core does not answer", async () => {
    calls.refused.set("watchlist_get", { code: "core_unavailable", message: NO_WORKSPACE });
    calls.refused.set("run_list", { code: "core_unavailable", message: NO_WORKSPACE });
    render(await rail());
    await settle();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3 * REFRESH_MS);
    });
    await settle();
    expect(screen.getByText(NO_WORKSPACE)).toBeTruthy();
    expect(calls.sent.filter((command) => command === "watchlist_get").length).toBe(1);
  });
});
