// M7 T7.3: Settings → Engine shows each backup's time, place, size and check, says that a backup
// outside the data folder holds the documents in clear, and names a backup's folder by its own
// name, as the shell gives it.
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BackupsCard, CLEAR_TEXT_NOTE, backupCheck, backupKindText, backupWhere, madeWords, verifiedWords } from "./Backups";
import type { BackupView } from "./core";

const calls = vi.hoisted(() => ({ answers: new Map<string, unknown>() }));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string) => Promise.resolve({ kind: command, body: calls.answers.get(command) })),
}));

afterEach(cleanup);

function backup(override: Partial<BackupView> = {}): BackupView {
  return {
    backup_id: "b1",
    kind: "DAILY",
    in_data_folder: true,
    folder: "delego-backup-20261207T100000Z-daily-0a1b2c3d",
    made_at_ms: Date.UTC(2026, 11, 7, 10),
    files: 3,
    bytes: 4096,
    checked_at_ms: Date.UTC(2026, 11, 7, 10),
    problems: [],
    ...override,
  };
}

describe("a backup's words", () => {
  it("say why, where and whether it verifies", () => {
    expect(backupKindText("DAILY")).toBe("Daily");
    expect(backupKindText("BEFORE_MIGRATION")).toBe("Before a migration");
    expect(backupWhere(backup())).toBe("In Delego's data folder");
    // M7 T7.4: a folder the person chose, or the old data folder of a restored backup.
    expect(backupWhere(backup({ in_data_folder: false }))).toBe("Outside Delego's data folder");
    expect(backupCheck(backup()).tone).toBe("ok");
    expect(backupCheck(backup()).words).toMatch(/^Verifies \(checked /);
    const changed = backupCheck(backup({ problems: ["changed: delego.db"] }));
    expect(changed.tone).toBe("bad");
    expect(changed.words).toMatch(/^Does not verify .*: changed: delego\.db$/);
    expect(backupCheck(backup({ problems: undefined, checked_at_ms: undefined }))).toEqual({ words: "Not checked yet", tone: "plain" });
  });

  it("say what was made and what a check found", () => {
    expect(madeWords(backup({ in_data_folder: false, kind: "REQUESTED" }))).toBe(
      "Backed up in the folder you chose as delego-backup-20261207T100000Z-daily-0a1b2c3d: 3 files, 4.0 KB. It verifies.",
    );
    expect(verifiedWords({ ok: false, problems: ["missing: delego.db", "added: extra.txt"], files: 3, bytes: 4096 })).toBe(
      "It does not verify: missing: delego.db; added: extra.txt.",
    );
  });
});

describe("Settings → Engine: backups", () => {
  it("lists each backup and says a backup elsewhere holds the documents in clear", async () => {
    calls.answers.set("backup_list", {
      backups: [backup(), backup({ backup_id: "b2", kind: "REQUESTED", in_data_folder: false, problems: ["added: extra.txt"] })],
      last_failure: { at_ms: Date.UTC(2026, 11, 6, 10), reason: "the disk is full" },
    });
    render(<BackupsCard />);
    await waitFor(() => expect(screen.getAllByRole("row")).toHaveLength(3));
    expect(screen.getByText(/Outside Delego's data folder/)).toBeTruthy();
    expect(screen.getByText(/Does not verify .*added: extra\.txt/)).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toMatch(/The last daily backup failed at .*: the disk is full\./);
    expect(document.body.textContent).toContain(CLEAR_TEXT_NOTE);
    expect(screen.getByRole("button", { name: "Back up now" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Back up to…" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Verify the backup of / })).toHaveLength(2);
  });
});
