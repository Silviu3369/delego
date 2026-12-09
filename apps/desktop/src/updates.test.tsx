// M7 T7.8: Settings → Engine says which version runs and how the last update ended, and installs
// an update only through the shell's dialog and the Windows confirmation; every reason a package
// is refused reaches the window as the shell gives it.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UPDATE_NOTE, UpdatesCard, installWords, lastUpdateWords } from "./Updates";
import type { UpdateOutcome } from "./core";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refusals: new Map<string, { code: string; message: string }>(),
  sent: [] as { command: string; args: unknown }[],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args: unknown = {}) => {
    calls.sent.push({ command, args });
    const refusal = calls.refusals.get(command);
    return refusal ? Promise.reject(refusal) : Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

afterEach(() => {
  cleanup();
  calls.answers.clear();
  calls.refusals.clear();
  calls.sent.length = 0;
});

function last(override: Partial<UpdateOutcome> = {}): UpdateOutcome {
  return {
    update_id: "u1",
    from_version: "0.7.0",
    to_version: "0.7.1",
    outcome: "INSTALLED",
    at_ms: Date.UTC(2026, 11, 9, 10),
    backup_id: "b1",
    ...override,
  };
}

describe("an update's words", () => {
  it("say how the last update ended, with its reason", () => {
    expect(lastUpdateWords(last())).toMatch(/^Updated from 0\.7\.0 to 0\.7\.1 \(.+\)\.$/);
    expect(lastUpdateWords(last({ outcome: "NOT_INSTALLED", reason: "Delego 0.7.0 started, not 0.7.1" }))).toMatch(
      /^The update to 0\.7\.1 was not installed \(.+\): Delego 0\.7\.0 started, not 0\.7\.1$/,
    );
    expect(lastUpdateWords(last({ outcome: "NOT_STARTED", reason: "the backup before it failed: the disk is full" }))).toMatch(
      /did not start \(.+\): the backup before it failed: the disk is full$/,
    );
    // Independent review of T7.8: restored from a backup made during the update.
    const restored = "This workspace was restored from a backup made during the update to 0.7.1, so how the update ended is not recorded in it. Delego 0.7.1 runs now.";
    expect(lastUpdateWords(last({ outcome: "RESTORED", reason: restored }))).toMatch(
      /^The update to 0\.7\.1 \(.+\): This workspace was restored from a backup made during the update to 0\.7\.1, .*Delego 0\.7\.1 runs now\.$/,
    );
  });

  it("say what happened when the person tried to install one", () => {
    expect(installWords({ started: { version: "0.7.1", from_version: "0.7.0" } })).toBe(
      "Installing Delego 0.7.1: Delego closes now and starts again by itself once it is installed.",
    );
    expect(installWords({ error: { code: "not_chosen", message: "no file was chosen" } })).toBe("No file was chosen; nothing was installed.");
    expect(installWords({ error: { code: "not_confirmed", message: "x" } })).toBe(
      "Not installed: it was not confirmed in the Windows confirmation.",
    );
    // Core's reasons are shown as Core gives them.
    const refused = "Not installed: The package is not signed with Delego's key, or its manifest was changed after it was signed.";
    expect(installWords({ error: { code: "refused", message: refused } })).toBe(refused);
    expect(installWords({ error: { code: "internal", message: "No update was installed: the backup before it failed: full" } })).toBe(
      "No update was installed: the backup before it failed: full",
    );
    expect(installWords({ error: { code: "core_unavailable", message: "Core is not reachable" } })).toBe("Not installed: Core is not reachable");
  });
});

describe("Settings → Engine: updates", () => {
  it("shows the running version, how the last update ended, and installs only through the shell", async () => {
    calls.answers.set("update_get", {
      running_version: "0.7.0",
      trusted_key: "RELEASE",
      last: last({ outcome: "NOT_INSTALLED", reason: "Delego 0.7.0 started, not 0.7.1" }),
    });
    calls.refusals.set("update_choose", {
      code: "refused",
      message: "Not installed: The package holds Delego 0.6.9, which is not newer than the running 0.7.0.",
    });
    render(<UpdatesCard />);
    await waitFor(() => expect(screen.getByText("Delego 0.7.0 is running.")).toBeTruthy());
    expect(screen.getByRole("alert").textContent).toMatch(/was not installed .*: Delego 0\.7\.0 started, not 0\.7\.1$/);
    expect(document.body.textContent).toContain(UPDATE_NOTE);

    fireEvent.click(screen.getByRole("button", { name: "Install an update from a file…" }));
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(
        "Not installed: The package holds Delego 0.6.9, which is not newer than the running 0.7.0.",
      ),
    );
    // The window names no file: the shell's dialog chooses it.
    const install = calls.sent.find((sent) => sent.command === "update_choose");
    expect(install?.args).toEqual({});
  });
});
