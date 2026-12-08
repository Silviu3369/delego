// M7 T7.4: the window's first start on a data folder with no workspace (a new one, or a backup
// restored into it), the keys and tokens to enter again after a restore, and a run that went on
// in a new model segment.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CredentialView, EventView } from "./core";
import { KeysCard, MissingKeysCard, keyStatusWords, missingKeys, storedWords } from "./Keys";
import { newSegmentOf, newSegmentWords } from "./RunView";
import { RESTORE_NOTE, Welcome, notRestoredWords, restoredWords } from "./Welcome";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refused: new Map<string, { code: string; message: string }>(),
  sent: [] as { command: string; args: unknown }[],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args: unknown = {}) => {
    calls.sent.push({ command, args });
    const refused = calls.refused.get(command);
    return refused ? Promise.reject(refused) : Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

afterEach(() => {
  cleanup();
  calls.answers.clear();
  calls.refused.clear();
  calls.sent.length = 0;
});

function credential(override: Partial<CredentialView> = {}): CredentialView {
  return { kind: "PROVIDER", id: "hosted", name: "hosted", credential_ref: "delego/provider/hosted", status: "MISSING", ...override };
}

describe("the first start on an empty data folder", () => {
  it("offers a new workspace or a restore, and names no path", () => {
    render(<Welcome onStarted={() => {}} />);
    expect(screen.getByRole("button", { name: "Start a new workspace" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Restore from a backup…" })).toBeTruthy();
    expect(screen.getByText(RESTORE_NOTE)).toBeTruthy();
    expect(RESTORE_NOTE).toMatch(/checks every file .* before it copies anything/);
    expect(RESTORE_NOTE).toMatch(/Keys and tokens are never in a backup/);
  });

  it("restores the backup the shell's dialog chose, sending nothing of its own", async () => {
    calls.answers.set("restore_choose", { backup_id: "b1", kind: "DAILY", made_at_ms: Date.UTC(2026, 11, 7, 10), files: 3, bytes: 4096, streams: 2 });
    const started = vi.fn();
    render(<Welcome onStarted={started} />);
    fireEvent.click(screen.getByRole("button", { name: "Restore from a backup…" }));
    await waitFor(() => expect(started).toHaveBeenCalledTimes(1));
    expect(calls.sent).toEqual([{ command: "restore_choose", args: {} }]);
    expect(started.mock.calls[0][0]).toMatchObject({ backup_id: "b1", files: 3 });
  });

  it("says why nothing was restored", async () => {
    calls.refused.set("restore_choose", { code: "not_restored", message: "not restored: the backup in `x` does not verify, so nothing was copied: changed: delego.db" });
    const started = vi.fn();
    render(<Welcome onStarted={started} />);
    fireEvent.click(screen.getByRole("button", { name: "Restore from a backup…" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toMatch(/^Nothing was restored: .*does not verify/);
    expect(started).not.toHaveBeenCalled();
    expect(notRestoredWords({ code: "not_chosen", message: "no backup was chosen" })).toBe("No backup was chosen; nothing was restored.");
  });

  it("starts a new workspace", async () => {
    calls.answers.set("workspace_new", { new: false });
    const started = vi.fn();
    render(<Welcome onStarted={started} />);
    fireEvent.click(screen.getByRole("button", { name: "Start a new workspace" }));
    await waitFor(() => expect(started).toHaveBeenCalledWith(null));
  });

  it("says what was restored and that keys are entered again", () => {
    const words = restoredWords({ backup_id: "b1", kind: "DAILY", made_at_ms: Date.UTC(2026, 11, 7, 10), files: 3, bytes: 4096, streams: 2 });
    expect(words).toMatch(/^Restored the backup of .*: 3 files, 4\.0 KB, 2 histories checked\./);
    expect(words).toMatch(/Enter the keys and tokens again in Settings, Keys and tokens\.$/);
  });
});

describe("keys and tokens", () => {
  it("say whether each is stored here, and what entering one did", () => {
    expect(keyStatusWords("STORED")).toEqual({ words: "Stored on this computer", tone: "ok" });
    expect(keyStatusWords("MISSING")).toEqual({ words: "Missing on this computer", tone: "warn" });
    expect(keyStatusWords("UNREADABLE").tone).toBe("bad");
    expect(missingKeys([credential(), credential({ id: "b", status: "STORED" })]).map((c) => c.id)).toEqual(["hosted"]);
    expect(storedWords(credential(), 0)).toBe("Key stored in Windows Credential Manager as delego/provider/hosted. Delego never shows it.");
    expect(storedWords(credential(), 2)).toMatch(/ 2 tasks waiting for it go on\.$/);
    const account = credential({ kind: "ACCOUNT", id: "c1", name: "w2-test", credential_ref: "delego/account/w2-test" });
    expect(storedWords(account, 1)).toMatch(/^Token stored .* 1 task waiting for it goes on; each asks for your approval again before it acts\.$/);
  });

  it("are listed in Settings by name, and a missing one is entered in the shell's prompt", async () => {
    calls.answers.set("credential_list", {
      credentials: [credential(), credential({ kind: "ACCOUNT", id: "c1", name: "w2-test", credential_ref: "delego/account/w2-test", status: "STORED" })],
    });
    calls.answers.set("key_enter", { provider_id: "hosted", credential_ref: "delego/provider/hosted", resumed_runs: 1 });
    render(<KeysCard />);
    expect(await screen.findByText("The key of the model provider hosted")).toBeTruthy();
    expect(screen.getByText("The token of the account w2-test")).toBeTruthy();
    expect(screen.getByText("Missing on this computer")).toBeTruthy();
    expect(screen.getByText("Stored on this computer")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Enter the key for hosted" }));
    expect(await screen.findByRole("status")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toMatch(/1 task waiting for it goes on\.$/);
    expect(calls.sent.filter((sent) => sent.command === "key_enter")).toEqual([{ command: "key_enter", args: { provider_id: "hosted" } }]);
    // The window never holds a value: nothing it sent or shows carries one.
    expect(JSON.stringify(calls.sent)).not.toMatch(/"key"|"token"|"secret"/);
  });

  it("are in the Control room's Needs you when missing", () => {
    const open = vi.fn();
    render(<MissingKeysCard missing={[credential(), credential({ id: "x", name: "lab" })]} onOpenSettings={open} />);
    expect(screen.getByText(/^2 keys and tokens are not stored on this computer \(hosted, lab\)/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Enter them in Settings" }));
    expect(open).toHaveBeenCalledTimes(1);
  });
});

describe("a run restored from another computer", () => {
  it("says it went on in a new model segment, and from which call", () => {
    const events: EventView[] = [
      { gseq: 1, seq: 1, kind: "run.created", payload: {} },
      { gseq: 9, seq: 7, kind: "model.segment_started", payload: { from_model_step: 2, reason: "…", error: "sealed on another computer" } },
    ];
    const segment = newSegmentOf(events);
    expect(segment).toEqual({ fromModelStep: 2, error: "sealed on another computer" });
    expect(newSegmentWords(segment!)).toMatch(/^This run was restored from a backup made on another computer\. .* before call 2 .* Nothing failed\.$/);
    expect(newSegmentOf(events.slice(0, 1))).toBeNull();
  });
});
