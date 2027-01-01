// M9 T9.9: Connections → Sources, and a synced document in Library → Documents. A source is
// added only through the shell's native confirmation, with a class the person chooses and the
// whole repository said as such, never by an empty folder; each one shows its last sync and what
// it changed; names from a repository are shown with what they hide; a removed document says so.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AssignWork } from "./Assign";
import { ConnectionsPlace } from "./Connections";
import type { DocumentView, SourceView, SyncView } from "./core";
import { LibraryPlace } from "./Library";
import { changesWords, sourceWaits, syncWords } from "./Sources";
import { passageFrom, pathText, versionText } from "./words";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refusals: new Map<string, { code: string; message: string }>(),
  sent: [] as [string, unknown][],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    const refusal = calls.refusals.get(command);
    return refusal ? Promise.reject(refusal) : Promise.resolve({ kind: command, body: calls.answers.get(command) ?? {} });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
  calls.refusals.clear();
});

const HOUR = 3_600_000;

function sync(more: Partial<SyncView> = {}): SyncView {
  return {
    sync_id: "y1",
    number: 1,
    started_by: "ADDED",
    status: "COMPLETE",
    found: "CHANGED",
    changes: { NEW: 3 },
    skipped: {},
    skipped_files: [],
    started_at_ms: 1_797_900_000_000,
    ended_at_ms: 1_797_900_001_000,
    ...more,
  };
}

function source(more: Partial<SourceView> = {}): SourceView {
  return {
    sync_source_id: "src-1",
    name: "Company",
    account_id: "a1",
    account_name: "w2-test",
    repository: "owner/repository",
    branch: "main",
    folder: "docs",
    data_class: "INTERNAL",
    added_by: "desktop",
    added_at_ms: 1,
    account_removed: false,
    waits_for_account: false,
    last_sync: sync(),
    ...more,
  };
}

function sent(command: string): unknown[] {
  return calls.sent.filter(([name]) => name === command).map(([, args]) => args);
}

const ACCOUNT = { account_id: "a1", name: "w2-test", connector: "c", connector_label: "A repository", destination: "owner/repository", credential_ref: "delego/account/w2-test", added_at_ms: 1 };

async function openSources(sources: SourceView[], accounts: unknown[] = [ACCOUNT]) {
  calls.answers.set("source_list", { sources });
  calls.answers.set("account_list", { accounts, connectors: [] });
  render(<ConnectionsPlace initial="sources" />);
  await waitFor(() => expect(sent("source_list").length).toBeGreaterThan(0));
}

describe("a sync in words", () => {
  it("says what it changed, that nothing changed, that it runs, or why it did not finish", () => {
    expect(changesWords({ NEW: 2, VERSION: 1, BACK: 1, REMOVED: 4 })).toBe("2 new, 1 changed, 1 back, 4 removed");
    expect(syncWords(sync({ number: 2, changes: { VERSION: 1 } }))).toBe("Sync 2: 1 changed");
    expect(syncWords(sync({ number: 3, found: "NOT_MODIFIED", changes: {} }))).toBe("Sync 3: nothing changed");
    expect(syncWords(sync({ number: 3, found: "SAME_FOLDER", changes: {} }))).toBe("Sync 3: nothing changed");
    // The folder's tree changed, no document did: another type of file, for one.
    expect(syncWords(sync({ number: 3, found: "CHANGED", changes: {} }))).toBe("Sync 3: no document changed");
    expect(syncWords(sync({ number: 4, status: "RUNNING", found: undefined, changes: {} }))).toBe("Sync 4 is running");
    expect(syncWords(sync({ number: 5, status: "INCOMPLETE", found: undefined, because: "BRANCH_GONE", changes: {} }))).toBe("Sync 5 did not finish: its branch is no longer there");
    // Cut off after some files: both are said.
    expect(syncWords(sync({ number: 6, status: "INCOMPLETE", found: undefined, because: "INTERRUPTED", changes: { NEW: 1 } }))).toBe("Sync 6 did not finish: Delego stopped while it ran. Before that: 1 new");
    expect(syncWords(sync({ number: 7, status: "INCOMPLETE", found: undefined, because: "SOMETHING_ELSE", changes: {} }))).toBe("Sync 7 did not finish: SOMETHING_ELSE");
  });

  it("says why a source syncs nothing now", () => {
    expect(sourceWaits(source(), 10 * HOUR)).toBeNull();
    expect(sourceWaits(source({ waits_for_account: true }), 10 * HOUR)).toContain("Enter a new token for w2-test in Accounts");
    expect(sourceWaits(source({ account_removed: true, waits_for_account: true }), 10 * HOUR)).toContain("Its account was removed");
    expect(sourceWaits(source({ not_before_ms: 11 * HOUR }), 10 * HOUR)).toContain("asked to wait until");
    expect(sourceWaits(source({ not_before_ms: 9 * HOUR }), 10 * HOUR)).toBeNull();
  });
});

describe("a name from a repository", () => {
  it("shows what it hides, and keeps the file's name when it is long", () => {
    expect(pathText("notes/policy.md")).toBe("notes/policy.md");
    expect(pathText("notes/été – plan.md")).toBe("notes/été – plan.md");
    expect(pathText("a\u202Egpj.md")).toBe("a‹U+202E›gpj.md");
    expect(pathText("a\u200Bb\u0007\n.md")).toBe("a‹U+200B›b‹U+0007›‹U+000A›.md");
    expect(pathText("a\u00A0b\u{E0041}.md")).toBe("a‹U+00A0›b‹U+E0041›.md");
    expect(pathText("a    b.md")).toBe("a‹4 spaces›b.md");
    const long = `${"d/".repeat(300)}last.md`;
    expect(pathText(long).length).toBeLessThanOrEqual(200);
    expect(pathText(long).endsWith("d/last.md")).toBe(true);
    expect(pathText(long)).toContain("…");
  });

  it("names a synced document's version by its source, and its path when it is not its name", () => {
    expect(versionText({ name: "policy.md", version: 2 })).toBe("policy.md, version 2");
    expect(versionText({ name: "policy.md", version: 2, synced_from: { source: "Company", path: "policy.md" } })).toBe("policy.md, version 2, of the source Company");
    expect(versionText({ name: "policy.md", version: 1, synced_from: { source: "Company", path: "archive/policy.md" } })).toBe("policy.md, version 1, of the source Company (archive/policy.md)");
  });
});

describe("Connections → Sources", () => {
  it("shows each source, its last sync and, opened, what it changed and left out", async () => {
    const last = sync({ number: 2, changes: { NEW: 1, VERSION: 1, REMOVED: 1 }, skipped: { OTHER_TYPE: 1, NOT_UTF8: 3 }, skipped_files: [{ path: "la\u200Btin.txt", reason: "NOT_UTF8" }] });
    calls.answers.set("source_get", {
      source: source(),
      syncs: [last, sync()],
      changes: [
        { path: "contracts.md", change: "NEW", source_id: "d3", version: 1 },
        { path: "policy.md", change: "VERSION", source_id: "d1", version: 2 },
        { path: "supp\u202Eliers.csv", change: "REMOVED", source_id: "d2", version: 1, removal_id: "r1", reason: "GONE" },
      ],
      same_content: [{ removed: "suppliers.csv", new: "contracts.md" }],
      documents: 3,
      removed_documents: 1,
    });
    await openSources([source({ last_sync: last })]);
    const card = await screen.findByRole("region", { name: "Source Company" });
    expect(within(card).getByText("owner/repository, branch main, folder docs")).toBeTruthy();
    expect(within(card).getByText(/^Sync 2: 1 new, 1 changed, 1 removed/)).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "What the last sync of Company changed" }));
    expect(await within(card).findByText("contracts.md: new")).toBeTruthy();
    expect(within(card).getByText("policy.md: changed, now version 2")).toBeTruthy();
    expect(within(card).getByText("supp‹U+202E›liers.csv: removed, no longer in its source")).toBeTruthy();
    expect(within(card).getByText(/suppliers\.csv was removed and contracts\.md is new, with the same content/)).toBeTruthy();
    expect(within(card).getByText("la‹U+200B›tin.txt: not text Delego reads")).toBeTruthy();
    // Core names the first ones only: the others are counted, never left unsaid.
    expect(within(card).getByText("and 2 more")).toBeTruthy();
    expect(within(card).getByText("1 file of another type")).toBeTruthy();
    expect(sent("source_get")[0]).toEqual({ sync_source_id: "src-1" });
  });

  it("syncs now, says a refusal, and offers nothing while one runs", async () => {
    await openSources([source()]);
    calls.answers.set("source_sync", { sync: sync({ number: 2, status: "RUNNING" }) });
    fireEvent.click(await screen.findByRole("button", { name: "Sync Company now" }));
    expect(await screen.findByText("Sync 2 started.")).toBeTruthy();
    expect(sent("source_sync")).toEqual([{ sync_source_id: "src-1" }]);
    calls.refusals.set("source_sync", { code: "conflict", message: "the service asked to wait" });
    fireEvent.click(screen.getByRole("button", { name: "Sync Company now" }));
    expect(await screen.findByText(/^Not synced: .*the service asked to wait/)).toBeTruthy();
    cleanup();
    await openSources([source({ last_sync: sync({ status: "RUNNING" }) })]);
    expect((await screen.findByRole("button", { name: "Sync Company now" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("removes a source only after saying what it does", async () => {
    await openSources([source()]);
    fireEvent.click(await screen.findByRole("button", { name: "Remove Company…" }));
    expect(sent("source_remove")).toEqual([]);
    const ask = screen.getByRole("group", { name: "Remove the source Company" });
    expect(ask.textContent).toContain("Nothing is deleted, here or in the repository");
    calls.answers.set("source_remove", { source: source({ removed_at_ms: 5 }), documents: 3 });
    fireEvent.click(within(ask).getByRole("button", { name: "Remove the source" }));
    expect(await screen.findByText(/^Removed Company: its 3 documents are marked as removed/)).toBeTruthy();
    expect(sent("source_remove")).toEqual([{ sync_source_id: "src-1" }]);
  });

  it("adds one folder with a class the person chooses, and no default", async () => {
    await openSources([]);
    expect(await screen.findByText("No source yet.")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Add a source…" }));
    const form = screen.getByRole("form", { name: "Add a source" });
    const add = within(form).getByRole("button", { name: "Add the source…" }) as HTMLButtonElement;
    expect((within(form).getByLabelText("Branch") as HTMLInputElement).value).toBe("main");
    expect((within(form).getByLabelText("Data class of its documents") as HTMLSelectElement).value).toBe("");
    expect(form.textContent).toContain("Contents: read");
    fireEvent.change(within(form).getByLabelText("Source name"), { target: { value: " Company " } });
    fireEvent.change(within(form).getByLabelText("Data class of its documents"), { target: { value: "CONFIDENTIAL" } });
    // One folder is chosen, and none is named yet: it is not sent as the whole repository.
    expect(add.disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText("Folder"), { target: { value: "docs/policies" } });
    expect(add.disabled).toBe(false);
    calls.answers.set("source_add", { source: source(), sync: sync({ status: "RUNNING" }) });
    fireEvent.click(add);
    expect(await screen.findByText("Added Company. Its first sync started.")).toBeTruthy();
    expect(sent("source_add")).toEqual([{ name: "Company", account_id: "a1", branch: "main", folder: "docs/policies", data_class: "CONFIDENTIAL" }]);
  });

  it("adds the whole repository only when that is chosen, and never sends an empty folder", async () => {
    await openSources([]);
    fireEvent.click(await screen.findByRole("button", { name: "Add a source…" }));
    const form = screen.getByRole("form", { name: "Add a source" });
    fireEvent.change(within(form).getByLabelText("Source name"), { target: { value: "Company" } });
    fireEvent.change(within(form).getByLabelText("Folder"), { target: { value: "docs" } });
    fireEvent.click(within(form).getByLabelText("The whole repository"));
    expect(within(form).queryByLabelText("Folder")).toBeNull();
    // No class chosen yet.
    expect((within(form).getByRole("button", { name: "Add the source…" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText("Data class of its documents"), { target: { value: "PUBLIC" } });
    calls.answers.set("source_add", { source: source({ folder: "" }), not_started: "the account's token is not stored" });
    fireEvent.click(within(form).getByRole("button", { name: "Add the source…" }));
    expect(await screen.findByText("Added Company. Its first sync did not start: the account's token is not stored")).toBeTruthy();
    expect(sent("source_add")).toEqual([{ name: "Company", account_id: "a1", branch: "main", whole_repository: true, data_class: "PUBLIC" }]);
  });

  it("keeps the form when the person did not confirm, and needs an account first", async () => {
    await openSources([]);
    fireEvent.click(await screen.findByRole("button", { name: "Add a source…" }));
    const form = screen.getByRole("form", { name: "Add a source" });
    fireEvent.change(within(form).getByLabelText("Source name"), { target: { value: "Company" } });
    fireEvent.change(within(form).getByLabelText("Folder"), { target: { value: "docs" } });
    fireEvent.change(within(form).getByLabelText("Data class of its documents"), { target: { value: "INTERNAL" } });
    calls.refusals.set("source_add", { code: "not_confirmed", message: "nothing was changed" });
    fireEvent.click(within(form).getByRole("button", { name: "Add the source…" }));
    expect(await within(form).findByText(/^Not added: /)).toBeTruthy();
    expect((within(form).getByLabelText("Folder") as HTMLInputElement).value).toBe("docs");
    cleanup();
    await openSources([], []);
    expect(await screen.findByText(/^A source is read with an account: add one in Accounts first/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Add a source…" })).toBeNull();
  });
});

describe("a passage shown", () => {
  it("says which document's it is, a synced one by its source too", () => {
    const passage = { source_id: "d1", version: 2, passage: 3, name: "policy.md", text: "Every invoice is approved." };
    expect(passageFrom(passage)).toBe("From policy.md (version 2), passage 3");
    expect(passageFrom({ ...passage, synced_from: { source: "Company", path: "archive/policy.md" } })).toBe("From policy.md (version 2), of the source Company (archive/policy.md), passage 3");
  });
});

describe("Library → Documents", () => {
  function document(name: string, more: Partial<DocumentView> = {}): DocumentView {
    return { source_id: name, name, data_class: "INTERNAL", version: 1, passages: 2, media_type: "text/markdown", bytes: 10, added_at_ms: 1, from_inbox: false, ...more };
  }

  it("are counted for new work without the removed ones, which no task reads", async () => {
    calls.answers.set("document_list", { documents: [document("policy.md"), document("notes.md", { removed: { reason: "GONE", at_ms: 1 } })] });
    calls.answers.set("provider_list", { providers: [] });
    calls.answers.set("agent_list", { agents: [] });
    calls.answers.set("artifact_list", { artifacts: [] });
    render(<AssignWork onOpenRun={() => undefined} onBack={() => undefined} />);
    expect(await screen.findByText(/^1 document in the workspace\./)).toBeTruthy();
  });

  it("names a synced document's source and path, and says a removed one is removed and why", async () => {
    calls.answers.set("document_list", {
      documents: [
        document("policy.md", { source_id: "d1", synced_from: { source: "Company", path: "archive/policy.md" } }),
        document("suppliers.csv", { source_id: "d2", synced_from: { source: "Company", path: "suppliers.csv" }, removed: { reason: "GONE", at_ms: 1_797_900_000_000 } }),
        document("note.md", { source_id: "d3", from_inbox: true }),
        document("own.md", { source_id: "d4" }),
        document("contract.pdf", { source_id: "d5", read_from: { format: "PDF", unread: "1 picture" } }),
        document("list.xlsx", { source_id: "d6", synced_from: { source: "Company", path: "list.xlsx" }, read_from: { format: "EXCEL" }, removed: { reason: "NOT_READ", refusal: "it needs a password", at_ms: 1_797_900_000_000 } }),
      ],
    });
    render(<LibraryPlace onOpenRun={() => undefined} />);
    fireEvent.click(screen.getByRole("tab", { name: "Documents" }));
    const row = async (name: string) => (await screen.findByText(name)).closest("tr") as HTMLElement;
    const synced = await row("policy.md");
    expect(synced.textContent).toContain("Synced from the source Company: archive/policy.md");
    expect(synced.textContent).toContain("Its text is content Delego cannot vouch for.");
    expect(synced.textContent).not.toContain("inbox");
    expect(synced.textContent).not.toContain("Removed");
    const removed = await row("suppliers.csv");
    expect(removed.textContent).toContain("Removed: no longer in its source");
    expect(removed.textContent).toContain("no task reads it any more");
    expect((await row("note.md")).textContent).toContain("Added through the inbox");
    // A quote in a cell is left out of what a screen reader says of it: the marking is none.
    expect(screen.getByRole("table").querySelector("blockquote")).toBeNull();
    expect((await row("own.md")).textContent).not.toMatch(/cannot vouch|Removed|Synced/);
    // M10 T10.7: the person added it, and it says why its text is still not vouched for.
    const read = (await row("contract.pdf")).textContent;
    expect(read).toContain("Read from a PDF file · not verified");
    expect(read).toContain("may hold text you do not see when you open it");
    expect((await row("list.xlsx")).textContent).toContain("Removed: Delego cannot read it: it needs a password");
  });
});
