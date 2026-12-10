// M7 T7.11: Settings → Engine → Diagnostics shows what runs and since when, the database with
// "Check the database", stored files found damaged, backups, retention and the logs by kind, and
// saves all of it through the shell's save dialog; the window names no file and no path.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DiagnosticsCard, backupsText, checkText, contentStoreText, databaseText, kindText, logsText, retentionText, workerText } from "./Diagnostics";
import type { DiagnosticsState } from "./core";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refusals: new Map<string, unknown>(),
  sent: [] as [string, unknown][],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    const refused = calls.refusals.get(command);
    if (refused) {
      return Promise.reject(refused);
    }
    return Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
  calls.refusals.clear();
});

const AT = Date.UTC(2026, 11, 10, 9);

function state(override: Partial<DiagnosticsState> = {}): DiagnosticsState {
  return {
    at_ms: AT,
    core: { version: "0.7.0", started_at_ms: AT - 3_600_000 },
    worker: { connected: true, since_ms: AT - 3_500_000, version: "0.7.0", starts: 1 },
    database: { schema_version: 34, bytes: 2 * 1024 * 1024, wal_bytes: 0 },
    content_store: { checked_at_ms: AT - 3_600_000, damaged: [] },
    backups: { count: 3, newest_at_ms: AT - 600_000, newest_kind: "DAILY", newest_verified: true },
    retention: { run_content: "DAYS_90" },
    logs: {
      files: 4,
      bytes: 20_480,
      since_ms: AT - 7 * 86_400_000,
      errors: [
        { role: "worker", level: "WARN", source: "delego", message: "run not driven", count: 2, last_at_ms: AT - 60_000 },
        { role: "core", level: "ERROR", source: "hyper_util", message: null, count: 1, last_at_ms: AT - 120_000 },
      ],
      whole: true,
    },
    ...override,
  };
}

describe("diagnostics' words", () => {
  it("say what runs, what was found, and count the logs' kinds", () => {
    expect(workerText(state())).toMatch(/^The worker runs since .*, version 0\.7\.0\.$/);
    expect(workerText(state({ worker: { connected: false, starts: 3 } }))).toBe("The worker is not connected; Delego starts it again.");
    expect(checkText({ at_ms: AT, ok: true, problems: [] })).toMatch(/: no problem found\.$/);
    expect(checkText({ at_ms: AT, ok: false, problems: ["row 1 missing from index backups_by_time", "wrong # of entries"] })).toMatch(
      /: 2 problems found\. Restore the newest backup that verifies/,
    );
    expect(contentStoreText(state({ content_store: { checked_at_ms: AT, damaged: [{ kind: "sources", sha256_start: "abcdef012345" }] } }))).toMatch(
      /^1 stored file is missing or changed/,
    );
    expect(backupsText(state())).toMatch(/^3 backups; the newest made .* \(daily\), it verifies\.$/);
    expect(backupsText(state({ backups: { count: 0 } }))).toBe("No backup yet.");
    // A part Core could not read is said so, and the rest still shows.
    const unread = state({ backups: undefined, retention: undefined, database: { bytes: 1024, wal_bytes: 0 } });
    expect(backupsText(unread)).toBe("The backups could not be read.");
    expect(retentionText(unread)).toBe("Retention could not be read.");
    expect(databaseText(unread)).toBe("Its schema version could not be read, 1.0 KB.");
    expect(logsText(state())).toBe("4 files, 20.0 KB, in the logs folder. 3 warnings and errors in the last 7 days, of 2 kinds.");
    expect(kindText(state().logs.errors[1])).toBe("From hyper_util");
    expect(kindText({ role: "core", level: "ERROR", source: "delego", message: null, count: 1, last_at_ms: AT })).toBe("A message Delego does not list");
  });
});

describe("Settings → Engine: diagnostics", () => {
  it("shows the facts and the kinds, checks the database and saves the file through the shell", async () => {
    calls.answers.set("diagnostics_get", state());
    render(<DiagnosticsCard />);
    expect(await screen.findByText(/^Version 0\.7\.0, running since /)).toBeTruthy();
    expect(screen.getByText(/^Schema version 34, 2\.0 MB\.$/)).toBeTruthy();
    expect(screen.getByText(/^Every stored document and output was found/)).toBeTruthy();
    expect(screen.getByText("run not driven")).toBeTruthy();
    expect(screen.getByText("From hyper_util")).toBeTruthy();

    // A database found damaged: said as an alert, with what to do.
    calls.answers.set("database_check", { at_ms: AT, ok: false, problems: ["row 1 missing from index backups_by_time"] });
    calls.answers.set(
      "diagnostics_get",
      state({ database: { schema_version: 34, bytes: 1024, wal_bytes: 0, last_check: { at_ms: AT, ok: false, problems: ["row 1 missing from index backups_by_time"] } } }),
    );
    fireEvent.click(screen.getByRole("button", { name: /Check the database/ }));
    expect(await screen.findByText(/1 problem found\. Restore the newest backup that verifies/)).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toMatch(/1 problem found/);

    // Saved: the window sends nothing but the command and says the file's own name.
    calls.answers.set("diagnostics_save", { name: "delego-diagnostics-20261210T090000Z.json", bytes: 900 });
    fireEvent.click(screen.getByRole("button", { name: /Save diagnostics/ }));
    expect(await screen.findByText("Saved as delego-diagnostics-20261210T090000Z.json.")).toBeTruthy();
    const sent = calls.sent.filter(([command]) => command !== "diagnostics_get");
    expect(sent).toEqual([
      ["database_check", undefined],
      ["diagnostics_save", undefined],
    ]);

    // Cancelled in the dialog: nothing saved, said plainly.
    calls.refusals.set("diagnostics_save", { code: "not_chosen", message: "no file was chosen; nothing was saved" });
    fireEvent.click(screen.getByRole("button", { name: /Save diagnostics/ }));
    expect(await screen.findByText("No file was chosen; nothing was saved.")).toBeTruthy();
  });

  it("says when the diagnostics cannot be read", async () => {
    calls.refusals.set("diagnostics_get", { code: "core_unavailable", message: "The engine is not running." });
    render(<DiagnosticsCard />);
    await waitFor(() => expect(screen.getByRole("alert").textContent).toMatch(/^The diagnostics could not be read: /));
  });
});
