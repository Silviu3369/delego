// M8 T8.5: Library → Knowledge. A knowledge schema comes from the shell's dialog and is enabled by
// its digest; an import is made only with the enabled schema's relation kinds, from a CSV
// document's own header, previewed first; the WebView never sends a confirmation of its own; every
// count shown is Core's.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { KnowledgePlace, mapsOf, planFacts } from "./Knowledge";
import type { DocumentView, KnowledgeImportPlanView, KnowledgeSchemaView } from "./core";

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

function schema(enabled: boolean): KnowledgeSchemaView {
  return {
    digest: "ab".repeat(32),
    name: "it-dependency-map",
    version: 1,
    enabled,
    added_at_ms: 1,
    relation_kinds: [
      {
        kind: "SUPPLIED_BY",
        ends: [
          { from: "SERVER", to: "SUPPLIER" },
          { from: "APPLICATION", to: "SUPPLIER" },
        ],
        says: "the supplier provides or hosts it",
      },
      { kind: "MANAGED_BY", ends: [{ from: "SERVER", to: "PERSON" }], says: "the person manages it" },
    ],
  };
}

function document(name: string, media_type: string, source_id: string): DocumentView {
  return { source_id, name, data_class: "INTERNAL", version: 1, passages: 1, media_type, bytes: 100, added_at_ms: 1, from_inbox: false };
}

function plan(more: Partial<KnowledgeImportPlanView> = {}): KnowledgeImportPlanView {
  return {
    source_id: "s1",
    name: "inventory-servers.csv",
    version: 1,
    data_class: "INTERNAL",
    from_inbox: false,
    header: ["server", "role", "supplier", "managed_by"],
    rows: 13,
    first_rows: [{ row: 2, cells: ["HFX-DC01", "domain controller", "", "Tomas Brekke"] }],
    entities_new: 0,
    relations_new: 0,
    relations_restated: 0,
    relations_unchanged: 0,
    relations_decided: 0,
    refused_count: 0,
    refused: [],
    added_count: 0,
    added: [],
    changed_count: 0,
    changed: [],
    gone_count: 0,
    gone: [],
    ...more,
  };
}

const PREVIEWED = plan({
  entities_new: 22,
  relations_new: 25,
  refused_count: 102,
  refused: [{ row: 2, reason: "SUPPLIED_BY: the cell `supplier` is empty" }],
  gone_count: 1,
  gone: [{ kind: "SUPPLIED_BY", from: "HFX-APP02", to: "Nordvik Hosting" }],
});

describe("an import's words", () => {
  it("map each relation with the kinds of its chosen pair, and only when both columns are chosen", () => {
    const maps = mapsOf(
      [
        { relation: "SUPPLIED_BY", pair: 1, from: "application", to: "supplier" },
        { relation: "MANAGED_BY", pair: 0, from: "server", to: "" },
        { relation: "UNKNOWN", pair: 0, from: "a", to: "b" },
      ],
      schema(true),
    );
    expect(maps).toEqual([
      { from: { column: "application", kind: "APPLICATION" }, to: { column: "supplier", kind: "SUPPLIER" }, relation: "SUPPLIED_BY" },
    ]);
  });

  it("count what Core's preview says, in the native confirmation's words", () => {
    const facts = Object.fromEntries(planFacts(PREVIEWED));
    expect(facts["Document"]).toBe("inventory-servers.csv, version 1, Internal (INTERNAL)");
    const inbox = Object.fromEntries(planFacts({ ...PREVIEWED, from_inbox: true }));
    expect(inbox["Document"]).toBe(
      "inventory-servers.csv, version 1, Internal (INTERNAL), added through the inbox: content Delego cannot vouch for",
    );
    // M9 T9.8 (T9.7's independent review, finding 4): a synced table names its source, never the inbox.
    const synced = Object.fromEntries(planFacts({ ...PREVIEWED, synced_from: { source: "halvren-docs", path: "inventories/servers.csv" } }));
    expect(synced["Document"]).toBe(
      "inventory-servers.csv, version 1, Internal (INTERNAL), synced from the source halvren-docs (inventories/servers.csv): content Delego cannot vouch for",
    );
    expect(facts["New relations"]).toBe("25");
    expect(facts["Cells or rows refused"]).toBe("102");
    expect(facts["Stated by an earlier version, not by this one (each needs a look)"]).toBe("1");
  });
});

describe("Tables changed since you imported them", () => {
  // M9 T9.8 (Silviu, 21 Dec 2026: the maps of the last confirmed import, for any document): a
  // newer version of an imported table waits with those maps; it is previewed and imported with
  // them, the import completed only in the native confirmation.
  it("lists a newer version with the maps it was imported with, previews and imports it with them", async () => {
    const maps = [{ from: { column: "server", kind: "SERVER" }, to: { column: "supplier", kind: "SUPPLIER" }, relation: "SUPPLIED_BY" }];
    calls.answers.set("knowledge_schema_list", { schemas: [schema(true)] });
    calls.answers.set("document_list", { documents: [] });
    calls.answers.set("knowledge_entity_list", { entities: [], more: false });
    calls.answers.set("knowledge_review", {
      proposals: [],
      proposals_more: false,
      to_look_at: [],
      to_look_at_more: false,
      merges: [],
      merges_more: false,
      entities: [],
      documents: [],
      imports: [
        {
          source_id: "s3",
          name: "inventory-servers.csv",
          version: 3,
          data_class: "INTERNAL",
          from_inbox: false,
          synced_from: { source: "halvren-docs", path: "inventories/servers.csv" },
          imported_source_id: "s2",
          imported_version: 2,
          maps,
        },
      ],
      imports_more: false,
    });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Tables changed since you imported them" });
    // M9 T9.10, found live: it stands above "Needs a look", since importing it settles what its
    // rows still state; below, it is hidden under every relation the new version marked.
    const looks = screen.getByRole("region", { name: "Needs a look" });
    expect(card.compareDocumentPosition(looks) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const item = within(card).getByRole("listitem", { name: "inventory-servers.csv, version 3" });
    expect(within(item).getByText("Synced from the source halvren-docs (inventories/servers.csv): content Delego cannot vouch for")).toBeTruthy();
    expect(within(item).getByText("Imported last as version 2, with: SERVER in column server SUPPLIED_BY SUPPLIER in column supplier")).toBeTruthy();
    const importButton = within(item).getByRole("button", { name: "Import inventory-servers.csv, version 3…" }) as HTMLButtonElement;
    expect(importButton.disabled).toBe(true);

    calls.answers.set("knowledge_import_preview", { plan: plan({ source_id: "s3", version: 3, relations_new: 1 }) });
    fireEvent.click(within(item).getByRole("button", { name: "Preview inventory-servers.csv, version 3" }));
    await waitFor(() => expect(importButton.disabled).toBe(false));
    expect(calls.sent.filter(([command]) => command === "knowledge_import_preview").map(([, args]) => args)).toEqual([{ source_id: "s3", maps }]);

    calls.answers.set("knowledge_import", { plan: plan({ source_id: "s3", version: 3, relations_new: 1 }) });
    fireEvent.click(importButton);
    await within(item).findByText("Imported from inventory-servers.csv, version 3: 1 new relation and 0 new entities.");
    const args = calls.sent.filter(([command]) => command === "knowledge_import").map(([, args]) => args);
    expect(args).toEqual([{ source_id: "s3", maps }]);
    expect(args[0]).not.toHaveProperty("confirmed");
  });
});

describe("Library → Knowledge", () => {
  it("adds a schema only through the shell's dialog and enables it by its digest", async () => {
    calls.answers.set("knowledge_schema_list", { schemas: [schema(false)] });
    calls.answers.set("knowledge_schema_choose", { schema: schema(false) });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    expect(await screen.findByText(/Enable a knowledge schema first/)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Import relations from a table" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Add a knowledge schema…" }));
    await screen.findByText("Added it-dependency-map, version 1. Enable it to use it.");
    expect(calls.sent.find(([command]) => command === "knowledge_schema_choose")?.[1]).toEqual({});

    fireEvent.click(screen.getByRole("button", { name: "Enable it-dependency-map, version 1" }));
    await screen.findByText("Enabled it-dependency-map, version 1.");
    expect(calls.sent.find(([command]) => command === "knowledge_schema_enable")?.[1]).toEqual({ digest: "ab".repeat(32) });
  });

  it("previews an import from the table's own header, then imports exactly that, with no confirmation of its own", async () => {
    calls.answers.set("knowledge_schema_list", { schemas: [schema(true)] });
    calls.answers.set("document_list", {
      documents: [document("notes.md", "text/markdown", "s0"), document("inventory-servers.csv", "text/csv", "s1")],
    });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Import relations from a table" });
    const table = await within(card).findByRole("combobox", { name: "CSV document to import" });
    // Only a CSV document is offered.
    expect(within(table).getAllByRole("option").map((option) => option.textContent)).toEqual(["inventory-servers.csv, version 1 (INTERNAL)"]);

    calls.answers.set("knowledge_import_preview", { plan: plan() });
    fireEvent.click(within(card).getByRole("button", { name: "Import relations from this table…" }));
    await within(card).findByRole("table", { name: "The first rows" });
    expect(calls.sent.find(([command]) => command === "knowledge_import_preview")?.[1]).toEqual({ source_id: "s1", maps: [] });
    // A cell is the document's text.
    expect(within(card).getByText("Tomas Brekke")).toBeTruthy();

    // Nothing to preview or import until both columns are chosen.
    expect((within(card).getByRole("button", { name: "Preview" }) as HTMLButtonElement).disabled).toBe(true);
    const relation = within(card).getByRole("group", { name: "Relation 1" });
    fireEvent.change(within(relation).getByRole("combobox", { name: "Relation 1: between" }), { target: { value: "0" } });
    fireEvent.change(within(relation).getByRole("combobox", { name: "Relation 1: from column" }), { target: { value: "server" } });
    // The columns offered are the header's.
    const columns = within(relation).getByRole("combobox", { name: "Relation 1: to column" });
    expect(within(columns).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Choose a column",
      "server",
      "role",
      "supplier",
      "managed_by",
    ]);
    fireEvent.change(columns, { target: { value: "supplier" } });
    expect((within(card).getByRole("button", { name: "Import…" }) as HTMLButtonElement).disabled).toBe(true);

    calls.answers.set("knowledge_import_preview", { plan: PREVIEWED });
    fireEvent.click(within(card).getByRole("button", { name: "Preview" }));
    await within(card).findByText("Row 2: SUPPLIED_BY: the cell `supplier` is empty");
    expect(within(card).getByText("and 101 more")).toBeTruthy();
    expect(within(card).getByText("HFX-APP02 SUPPLIED_BY Nordvik Hosting")).toBeTruthy();
    const maps = [{ from: { column: "server", kind: "SERVER" }, to: { column: "supplier", kind: "SUPPLIER" }, relation: "SUPPLIED_BY" }];
    const previews = calls.sent.filter(([command]) => command === "knowledge_import_preview");
    expect(previews[previews.length - 1]?.[1]).toEqual({ source_id: "s1", maps });

    calls.answers.set("knowledge_import", { plan: PREVIEWED });
    fireEvent.click(within(card).getByRole("button", { name: "Import…" }));
    await within(card).findByText("Imported from inventory-servers.csv, version 1: 25 new relations and 22 new entities.");
    const sent = calls.sent.find(([command]) => command === "knowledge_import")?.[1];
    expect(sent).toEqual({ source_id: "s1", maps });
    expect(sent).not.toHaveProperty("confirmed");
  });

  // M9 T9.9: Core refuses a table removed from its source, so the list leaves it out.
  it("offers a synced table by its source and path, and never one removed from it", async () => {
    calls.answers.set("knowledge_schema_list", { schemas: [schema(true)] });
    calls.answers.set("document_list", {
      documents: [
        { ...document("servers.csv", "text/csv", "s1"), synced_from: { source: "Company", path: "inventories/servers.csv" } },
        { ...document("gone.csv", "text/csv", "s2"), synced_from: { source: "Company", path: "gone.csv" }, removed: { reason: "GONE", at_ms: 1 } },
      ],
    });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Import relations from a table" });
    const table = await within(card).findByRole("combobox", { name: "CSV document to import" });
    expect(within(table).getAllByRole("option").map((option) => option.textContent)).toEqual(["servers.csv, version 1, of the source Company (inventories/servers.csv) (INTERNAL)"]);
  });

  it("says when the person did not confirm, and a change of the maps asks for a new preview", async () => {
    calls.answers.set("knowledge_schema_list", { schemas: [schema(true)] });
    calls.answers.set("document_list", { documents: [document("inventory-servers.csv", "text/csv", "s1")] });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Import relations from a table" });
    calls.answers.set("knowledge_import_preview", { plan: plan() });
    fireEvent.click(await within(card).findByRole("button", { name: "Import relations from this table…" }));
    const relation = await within(card).findByRole("group", { name: "Relation 1" });
    fireEvent.change(within(relation).getByRole("combobox", { name: "Relation 1: from column" }), { target: { value: "server" } });
    fireEvent.change(within(relation).getByRole("combobox", { name: "Relation 1: to column" }), { target: { value: "supplier" } });
    calls.answers.set("knowledge_import_preview", { plan: PREVIEWED });
    fireEvent.click(within(card).getByRole("button", { name: "Preview" }));
    await within(card).findByRole("region", { name: "What the import makes" });

    // A changed map: the preview is gone, and Import waits for a new one.
    fireEvent.change(within(relation).getByRole("combobox", { name: "Relation 1: to column" }), { target: { value: "managed_by" } });
    await waitFor(() => expect(within(card).queryByRole("region", { name: "What the import makes" })).toBeNull());
    expect((within(card).getByRole("button", { name: "Import…" }) as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(within(card).getByRole("button", { name: "Preview" }));
    await within(card).findByRole("region", { name: "What the import makes" });
    calls.refusals.set("knowledge_import", {
      code: "not_confirmed",
      message: "the change was not confirmed in the native window; nothing was changed",
    });
    fireEvent.click(within(card).getByRole("button", { name: "Import…" }));
    await within(card).findByText(/^Not imported: /);
  });
});
