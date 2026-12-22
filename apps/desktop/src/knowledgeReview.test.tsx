// M8 T8.7: Library → Knowledge's review. Proposals wait grouped by the document they rest on; the
// person ticks some and confirms exactly those, rejects or corrects one, merges two entities; a
// decided relation whose document is newer needs a look, cleared by "Still holds". The WebView
// never sends a confirmation of its own: the shell asks natively. Entities are listed by kind,
// 500 a page, each with its page. A document's and a run's "Related" gain the organization's
// relations.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { KnowledgePlace } from "./Knowledge";
import { entityKinds, entityName, groupsByDocument, relationText, sourceText, statementWords } from "./KnowledgeReview";
import { RelatedCard } from "./Related";
import type {
  KnowledgeDocumentView,
  KnowledgeEntityBriefView,
  KnowledgeEntityShown,
  KnowledgeEntityView,
  KnowledgeRelationView,
  KnowledgeReviewListing,
  KnowledgeSchemaView,
} from "./core";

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
    const answer = calls.answers.get(command);
    return Promise.resolve({ kind: command, body: typeof answer === "function" ? (answer as (a: unknown) => unknown)(args) : answer });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
  calls.refusals.clear();
});

const SCHEMA: KnowledgeSchemaView = {
  digest: "ab".repeat(32),
  name: "it-dependency-map",
  version: 1,
  enabled: true,
  added_at_ms: 1,
  relation_kinds: [
    { kind: "RUNS_ON", ends: [{ from: "APPLICATION", to: "SERVER" }], says: "the application runs on the server" },
    { kind: "SUPPLIED_BY", ends: [{ from: "SERVER", to: "SUPPLIER" }], says: "the supplier provides or hosts it" },
  ],
};

const NOTES: KnowledgeDocumentView = { source_id: "notes-v3", name: "it-notes.md", version: 3, data_class: "INTERNAL" };
const MORE: KnowledgeDocumentView = { source_id: "more-v1", name: "handover.md", version: 1, data_class: "INTERNAL" };
const SERVERS_V1: KnowledgeDocumentView = { source_id: "servers-v1", name: "inventory-servers.csv", version: 1, data_class: "INTERNAL" };
const SERVERS_V2: KnowledgeDocumentView = { source_id: "servers-v2", name: "inventory-servers.csv", version: 2, data_class: "INTERNAL" };

function brief(id: string, kind: string, name: string, proposed_only = false): KnowledgeEntityBriefView {
  return { entity_id: id, kind, name, proposed_only };
}

const ENTITIES = [
  brief("e-fd", "APPLICATION", "FreightDesk"),
  brief("e-app01", "SERVER", "HFX-APP01"),
  brief("e-app09", "SERVER", "HFX-APP09", true),
  brief("e-pallet", "APPLICATION", "Pallet", true),
  brief("e-nv", "SUPPLIER", "Nordvik Hosting"),
  brief("e-nvas", "SUPPLIER", "Nordvik AS", true),
];

function relation(id: string, from: string, to: string, more: Partial<KnowledgeRelationView> = {}): KnowledgeRelationView {
  return {
    relation_version_id: id,
    relation_id: `rel-${id}`,
    version: 1,
    kind: "RUNS_ON",
    from,
    to,
    tier: "INFERRED",
    status: "CURRENT",
    data_class: "INTERNAL",
    sources: [{ source_id: "notes-v3", passage: 2 }],
    proposed_by_run: "run-1",
    tainted: true,
    by_person: false,
    schema_digest: "ab".repeat(32),
    created_at_ms: 1,
    needs_look: false,
    // Core leaves `newer_versions` out when there are none.
    ...more,
  };
}

function review(more: Partial<KnowledgeReviewListing> = {}): KnowledgeReviewListing {
  return {
    proposals: [
      relation("v1", "e-fd", "e-app01"),
      relation("v2", "e-fd", "e-app09"),
      relation("v3", "e-pallet", "e-app01", { sources: [{ source_id: "more-v1", passage: 0 }] }),
    ],
    proposals_more: false,
    to_look_at: [
      relation("v4", "e-app01", "e-nv", {
        kind: "SUPPLIED_BY",
        tier: "SOURCE",
        sources: [{ source_id: "servers-v1", row: 4 }],
        proposed_by_run: null,
        tainted: false,
        needs_look: true,
        newer_versions: ["servers-v2"],
      }),
    ],
    to_look_at_more: false,
    merges: [
      {
        merge_proposal_id: "m1",
        one: "e-nv",
        other: "e-nvas",
        data_class: "INTERNAL",
        sources: [{ source_id: "notes-v3", passage: 5 }],
        proposed_by_run: "run-1",
        tainted: true,
        status: "PROPOSED",
        already_one: false,
        created_at_ms: 1,
      },
      {
        merge_proposal_id: "m2",
        one: "e-app01",
        other: "e-app09",
        data_class: "INTERNAL",
        sources: [{ source_id: "notes-v3", passage: 6 }],
        proposed_by_run: "run-1",
        tainted: true,
        status: "PROPOSED",
        already_one: true,
        created_at_ms: 1,
      },
    ],
    merges_more: false,
    entities: ENTITIES,
    documents: [NOTES, MORE, SERVERS_V1, SERVERS_V2],
    ...more,
  };
}

function entity(id: string, kind: string, names: string[], merged: string[] = []): KnowledgeEntityView {
  return {
    entity_id: id,
    kind,
    names: names.map((name, n) => ({
      name,
      data_class: "INTERNAL",
      statements: [
        {
          name_statement_id: `${id}-n${n}`,
          entity_id: n === 0 ? id : (merged[0] ?? id),
          tier: n === 0 ? "SOURCE" : "INFERRED",
          data_class: "INTERNAL",
          source: n === 0 ? { source_id: "servers-v1", row: 4 } : { source_id: "notes-v3", passage: 5 },
          proposed_by_run: n === 0 ? null : "run-1",
          tainted: n !== 0,
          created_at_ms: 1,
        },
      ],
    })),
    merged,
    schema_digest: "ab".repeat(32),
    created_at_ms: 1,
  };
}

function place(listing = review(), onOpenRun: (run: string) => void = () => {}) {
  calls.answers.set("knowledge_schema_list", { schemas: [SCHEMA] });
  calls.answers.set("document_list", { documents: [] });
  calls.answers.set("knowledge_review", listing);
  calls.answers.set("knowledge_entity_list", { entities: [], more: false });
  render(<KnowledgePlace onOpenRun={onOpenRun} />);
}

function sent(command: string): unknown[] {
  return calls.sent.filter(([name]) => name === command).map(([, args]) => args);
}

describe("the review's words", () => {
  it("name each relation by its ends' names and where it rests, and group proposals by their document", () => {
    expect(relationText(relation("v1", "e-fd", "e-app01"), ENTITIES)).toBe("FreightDesk RUNS_ON HFX-APP01");
    // An entity Core did not name is one this window may not see: never its id.
    expect(entityName("e-secret", ENTITIES)).toBe("an entity not shown here");
    expect(sourceText({ source_id: "servers-v1", row: 4 }, [SERVERS_V1])).toBe("row 4 of inventory-servers.csv, version 1");
    expect(sourceText({ source_id: "notes-v3", passage: 2 }, [NOTES])).toBe("passage 2 of it-notes.md, version 3");
    const groups = groupsByDocument(review().proposals, review().documents, (r) => r.sources[0]?.source_id);
    expect(groups.map((group) => [group.document?.name, group.relations.map((r) => r.relation_version_id)])).toEqual([
      ["it-notes.md", ["v1", "v2"]],
      ["handover.md", ["v3"]],
    ]);
    expect(entityKinds(SCHEMA)).toEqual(["APPLICATION", "SERVER", "SUPPLIER"]);
    expect(statementWords({ tier: "CONFIRMED", tainted: true })).toBe("Confirmed by you; proposed by a task that had read content Delego cannot vouch for");
    expect(statementWords({ tier: "SOURCE", tainted: false })).toBe("As a document states it");
    // M9 T9.10, found live: a table synced from a repository is imported by code. Its names are
    // marked, and no task is said to have proposed them.
    expect(statementWords({ tier: "SOURCE", tainted: true })).toBe("As a document states it, content Delego cannot vouch for");
  });
});

describe("Proposed, waiting for your yes", () => {
  it("confirms exactly the proposals ticked in a document's group, with no confirmation of its own", async () => {
    place();
    const group = await screen.findByRole("region", { name: "From it-notes.md, version 3" });
    expect(screen.getByRole("region", { name: "From handover.md, version 1" })).toBeTruthy();
    const confirm = within(group).getByRole("button", { name: "Confirm 0…" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    fireEvent.click(within(group).getByRole("checkbox", { name: "Choose FreightDesk RUNS_ON HFX-APP09" }));
    // A proposal is in the "not verified" voice, with its passage and its task.
    expect(within(group).getAllByText(/Proposed by a task's model, which had read content Delego cannot vouch for · not verified/).length).toBe(2);
    expect(within(group).getAllByText("Rests on passage 2 of it-notes.md, version 3").length).toBe(2);
    expect(within(group).getAllByRole("button", { name: "Open the task that proposed it" }).length).toBe(2);

    calls.answers.set("knowledge_confirm", { relations: [relation("c2", "e-fd", "e-app09", { tier: "CONFIRMED" })] });
    fireEvent.click(within(group).getByRole("button", { name: "Confirm 1…" }));
    await screen.findByText("1 relation confirmed.");
    const args = sent("knowledge_confirm")[0];
    expect(args).toEqual({ relation_version_ids: ["v2"] });
    expect(args).not.toHaveProperty("confirmed");
  });

  it("chooses all of a group, and says when the person did not confirm", async () => {
    place();
    const group = await screen.findByRole("region", { name: "From it-notes.md, version 3" });
    fireEvent.click(within(group).getByRole("checkbox", { name: "Choose all" }));
    calls.refusals.set("knowledge_confirm", { code: "not_confirmed", message: "the change was not confirmed in the native window; nothing was changed" });
    fireEvent.click(within(group).getByRole("button", { name: "Confirm 2…" }));
    await screen.findByText(/^Not changed: /);
    expect(sent("knowledge_confirm")).toEqual([{ relation_version_ids: ["v1", "v2"] }]);
  });

  it("rejects one with no confirmation, and corrects one among the entities Delego records", async () => {
    place();
    const group = await screen.findByRole("region", { name: "From it-notes.md, version 3" });
    calls.answers.set("knowledge_reject", { relations: [] });
    fireEvent.click(within(group).getByRole("button", { name: "Reject FreightDesk RUNS_ON HFX-APP01" }));
    await screen.findByText("Rejected: FreightDesk RUNS_ON HFX-APP01.");
    expect(sent("knowledge_reject")).toEqual([{ relation_version_id: "v1" }]);

    calls.answers.set("knowledge_entity_list", (args: { kind?: string }) => ({
      entities: args.kind === "SERVER" ? [entity("e-app01", "SERVER", ["HFX-APP01"]), entity("e-app02", "SERVER", ["HFX-APP02"])] : [entity("e-fd", "APPLICATION", ["FreightDesk"])],
      more: false,
    }));
    fireEvent.click(within(group).getByRole("button", { name: "Correct FreightDesk RUNS_ON HFX-APP09…" }));
    const form = within(group).getByRole("group", { name: "Correct FreightDesk RUNS_ON HFX-APP09" });
    const confirm = within(form).getByRole("button", { name: "Confirm my statement…" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    const to = within(form).getByRole("combobox", { name: "Your statement: SERVER" });
    await waitFor(() => expect(within(to).getAllByRole("option").map((o) => o.textContent)).toEqual(["Choose an entity", "HFX-APP01", "HFX-APP02"]));
    fireEvent.change(to, { target: { value: "e-app02" } });
    calls.answers.set("knowledge_correct", { relations: [] });
    fireEvent.click(confirm);
    await screen.findByText("Corrected: your statement is confirmed.");
    const args = sent("knowledge_correct")[0];
    expect(args).toEqual({ relation_version_id: "v2", kind: "RUNS_ON", from: "e-fd", to: "e-app02" });
    expect(args).not.toHaveProperty("confirmed");
  });

  it("merges two entities a task proposed as one, keeping the one chosen, and says when they are already one", async () => {
    place();
    const merges = await screen.findByRole("region", { name: "Entities proposed to be one" });
    const proposal = within(merges).getByRole("listitem", { name: "Merge Nordvik Hosting and Nordvik AS (SUPPLIER)" });
    fireEvent.click(within(proposal).getByRole("radio", { name: "Nordvik AS" }));
    calls.answers.set("knowledge_merge", { merge_id: "g1", kept: "e-nvas", merged: "e-nv", undone: false });
    fireEvent.click(within(proposal).getByRole("button", { name: "Merge Nordvik Hosting and Nordvik AS (SUPPLIER)…" }));
    await screen.findByText("Merged: Nordvik Hosting is read as Nordvik AS.");
    const args = sent("knowledge_merge")[0];
    expect(args).toEqual({ kept: "e-nvas", merged: "e-nv", merge_proposal_id: "m1" });
    expect(args).not.toHaveProperty("confirmed");

    const done = within(merges).getByRole("listitem", { name: "Merge HFX-APP01 and HFX-APP09 (SERVER)" });
    expect(within(done).getByText("Already one")).toBeTruthy();
    expect(within(done).queryByRole("button", { name: /Merge .*…/ })).toBeNull();
    calls.answers.set("knowledge_merge_reject", { merge_proposal_id: "m2" });
    fireEvent.click(within(done).getByRole("button", { name: "Reject the merge of HFX-APP01 and HFX-APP09 (SERVER)" }));
    await screen.findByText("The proposal to merge HFX-APP01 and HFX-APP09 (SERVER) is rejected.");
    expect(sent("knowledge_merge_reject")).toEqual([{ merge_proposal_id: "m2" }]);
  });
});

// M9 T9.12: the documents a task said state no relation, apart from the proposals and never as
// known: a model's word, which only the reading behind it was checked.
describe("Documents said to state no relation", () => {
  const RULES: KnowledgeDocumentView = { source_id: "rules-v1", name: "kitchen-rules.md", version: 1, data_class: "INTERNAL" };
  const said = { source_id: "rules-v1", run_id: "run-7", data_class: "INTERNAL", created_at_ms: 1 };

  it("are listed with the task that said so, as not verified", async () => {
    const opened: string[] = [];
    place(review({ no_relations: [said], documents: [NOTES, MORE, SERVERS_V1, SERVERS_V2, RULES] }), (run) => opened.push(run));
    const group = await screen.findByRole("group", { name: "Said to state no relation: 1 document" });
    // Closed until the person opens it, beside the proposals that do wait for them.
    expect(group).toHaveProperty("open", false);
    expect(within(group).getByText(/Delego checked only that the task read the whole document/)).toBeTruthy();
    // Each way a document leaves the list is told, another schema among them (independent review).
    expect(group.textContent).toContain("once a relation or a merge rests on it, once it changes or is removed, or once you enable another schema");
    const items = within(within(group).getByRole("list", { name: "Documents said to state no relation", hidden: true })).getAllByRole("listitem", { hidden: true });
    expect(items.length).toBe(1);
    expect(items[0].textContent).toContain("kitchen-rules.md, version 1");
    expect(items[0].textContent).toContain("A task's model said so · not verified");
    fireEvent.click(within(items[0]).getByRole("button", { name: "Open the task that said so of kitchen-rules.md, version 1", hidden: true }));
    expect(opened).toEqual(["run-7"]);
    expect(within(group).queryByText(/More than the 500 shown/)).toBeNull();
  });

  it("say when there are more, and show nothing when there are none", async () => {
    place(review({ no_relations: [said], no_relations_more: true, documents: [RULES] }));
    const group = await screen.findByRole("group", { name: "Said to state no relation: more than 1 document" });
    expect(within(group).getByText("More than the 500 shown.")).toBeTruthy();
    cleanup();
    place();
    await screen.findByRole("region", { name: "From it-notes.md, version 3" });
    expect(screen.queryByText(/Said to state no relation/)).toBeNull();
  });
});

describe("Needs a look", () => {
  // M9 T9.8: a decision covers only the newer versions and removals the window showed, so each
  // one sends them; Core refuses it if they changed since.
  it("groups relations whose document was removed from its source, says why, and looks with the removal shown", async () => {
    const removed = relation("v5", "e-fd", "e-app01", {
      tier: "CONFIRMED",
      sources: [{ source_id: "notes-v3", passage: 2 }],
      needs_look: true,
      removals: [{ removal_id: "r1", source_id: "notes-v3", reason: "GONE", removed_at_ms: 1 }],
    });
    calls.answers.set("knowledge_schema_list", { schemas: [SCHEMA] });
    calls.answers.set("document_list", { documents: [] });
    calls.answers.set("knowledge_review", review({ to_look_at: [removed] }));
    calls.answers.set("knowledge_entity_list", { entities: [], more: false });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const group = await screen.findByRole("region", { name: "it-notes.md, version 3 was removed: no longer in its source" });
    expect(within(group).getByText("Removed from its source: it-notes.md, version 3 (no longer in its source)")).toBeTruthy();
    fireEvent.click(within(group).getByRole("checkbox", { name: "Choose FreightDesk RUNS_ON HFX-APP01" }));
    calls.answers.set("knowledge_look", { relations: [] });
    fireEvent.click(within(group).getByRole("button", { name: "Still holds 1…" }));
    await screen.findByText("0 relations still hold.");
    expect(sent("knowledge_look")).toEqual([{ relation_version_ids: ["v5"], removals: ["r1"] }]);
  });

  it("confirms and corrects proposals with the newer versions and removals they show", async () => {
    const changed = relation("v6", "e-fd", "e-app01", {
      newer_versions: ["notes-v4"],
      removals: [{ removal_id: "r2", source_id: "notes-v3", reason: "SOURCE_REMOVED", removed_at_ms: 1 }],
    });
    calls.answers.set("knowledge_schema_list", { schemas: [SCHEMA] });
    calls.answers.set("document_list", { documents: [] });
    calls.answers.set("knowledge_review", review({ proposals: [changed], to_look_at: [] }));
    calls.answers.set("knowledge_entity_list", { entities: [], more: false });
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const group = await screen.findByRole("region", { name: "From it-notes.md, version 3" });
    expect(within(group).getByText("Removed from its source: it-notes.md, version 3 (its source was removed from Delego)")).toBeTruthy();
    fireEvent.click(within(group).getByRole("checkbox", { name: "Choose FreightDesk RUNS_ON HFX-APP01" }));
    calls.answers.set("knowledge_confirm", { relations: [] });
    fireEvent.click(within(group).getByRole("button", { name: "Confirm 1…" }));
    await screen.findByText("0 relations confirmed.");
    expect(sent("knowledge_confirm")).toEqual([{ relation_version_ids: ["v6"], newer_versions: ["notes-v4"], removals: ["r2"] }]);

    calls.answers.set("knowledge_entity_list", (args: { kind?: string }) => ({
      entities: args.kind === "SERVER" ? [entity("e-app02", "SERVER", ["HFX-APP02"])] : [entity("e-fd", "APPLICATION", ["FreightDesk"])],
      more: false,
    }));
    fireEvent.click(within(group).getByRole("button", { name: "Correct FreightDesk RUNS_ON HFX-APP01…" }));
    const form = within(group).getByRole("group", { name: "Correct FreightDesk RUNS_ON HFX-APP01" });
    const to = within(form).getByRole("combobox", { name: "Your statement: SERVER" });
    await waitFor(() => expect(within(to).getAllByRole("option").length).toBe(2));
    fireEvent.change(to, { target: { value: "e-app02" } });
    calls.answers.set("knowledge_correct", { relations: [] });
    fireEvent.click(within(form).getByRole("button", { name: "Confirm my statement…" }));
    await screen.findByText("Corrected: your statement is confirmed.");
    expect(sent("knowledge_correct")).toEqual([
      { relation_version_id: "v6", kind: "RUNS_ON", from: "e-fd", to: "e-app02", newer_versions: ["notes-v4"], removals: ["r2"] },
    ]);
  });

  it("groups decided relations by the newer document and says they still hold in a batch", async () => {
    place();
    const group = await screen.findByRole("region", { name: "inventory-servers.csv, version 2 is newer" });
    expect(within(group).getByText("Rests on row 4 of inventory-servers.csv, version 1")).toBeTruthy();
    expect(within(group).getByText("Newer since: inventory-servers.csv, version 2")).toBeTruthy();
    expect(within(group).queryByRole("button", { name: /^Reject/ })).toBeNull();
    fireEvent.click(within(group).getByRole("checkbox", { name: "Choose HFX-APP01 SUPPLIED_BY Nordvik Hosting" }));
    calls.answers.set("knowledge_look", { relations: [relation("v4", "e-app01", "e-nv", { tier: "SOURCE" })] });
    fireEvent.click(within(group).getByRole("button", { name: "Still holds 1…" }));
    await screen.findByText("1 relation still holds.");
    const args = sent("knowledge_look")[0];
    // The newer versions the window showed: the look holds for those only.
    expect(args).toEqual({ relation_version_ids: ["v4"], newer_versions: ["servers-v2"] });
    expect(args).not.toHaveProperty("confirmed");
  });
});

describe("Entities", () => {
  it("lists them by kind, 500 a page, and opens an entity's page with its names and relations by tier", async () => {
    calls.answers.set("knowledge_schema_list", { schemas: [SCHEMA] });
    calls.answers.set("document_list", { documents: [] });
    calls.answers.set("knowledge_review", review({ proposals: [], to_look_at: [], merges: [] }));
    calls.answers.set("knowledge_entity_list", (args: { kind?: string; offset?: number }) => ({
      entities: args.kind === "SUPPLIER" ? [entity("e-nv", "SUPPLIER", ["Nordvik Hosting", "Nordvik AS"], ["e-nvas"])] : [entity("e-fd", "APPLICATION", ["FreightDesk"]), entity("e-app01", "SERVER", ["HFX-APP01"])],
      more: !args.kind && (args.offset ?? 0) === 0,
    }));
    const shown: KnowledgeEntityShown = {
      entity: entity("e-nv", "SUPPLIER", ["Nordvik Hosting", "Nordvik AS"], ["e-nvas"]),
      relations: [
        relation("v4", "e-app01", "e-nv", { kind: "SUPPLIED_BY", tier: "SOURCE", sources: [{ source_id: "servers-v1", row: 4 }], proposed_by_run: null, tainted: false }),
        relation("v6", "e-app09", "e-nv", { kind: "SUPPLIED_BY", tier: "CONFIRMED" }),
      ],
      more: false,
      entities: [brief("e-app01", "SERVER", "HFX-APP01"), brief("e-app09", "SERVER", "HFX-APP09"), brief("e-nv", "SUPPLIER", "Nordvik Hosting")],
      documents: [SERVERS_V1, NOTES],
    };
    calls.answers.set("knowledge_entity_show", shown);
    render(<KnowledgePlace onOpenRun={() => {}} />);
    const card = await screen.findByRole("region", { name: "Entities" });
    await within(card).findByRole("region", { name: "APPLICATION" });
    expect(within(card).getByRole("region", { name: "SERVER" })).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "Next 500" }));
    await waitFor(() => expect(sent("knowledge_entity_list")).toContainEqual({ offset: 500 }));
    fireEvent.click(within(card).getByRole("button", { name: "Previous 500" }));
    fireEvent.change(within(card).getByRole("combobox", { name: "Kind of entity" }), { target: { value: "SUPPLIER" } });
    await waitFor(() => expect(sent("knowledge_entity_list")).toContainEqual({ kind: "SUPPLIER", offset: 0 }));
    fireEvent.click(await within(card).findByRole("button", { name: "Open Nordvik Hosting" }));

    const page = await screen.findByRole("region", { name: "Entity Nordvik Hosting" });
    expect(sent("knowledge_entity_show")).toEqual([{ entity_id: "e-nv" }]);
    expect(within(page).getByText("As a document states it: row 4 of inventory-servers.csv, version 1")).toBeTruthy();
    const source = within(page).getByRole("region", { name: "As your documents state them" });
    expect(within(source).getByText("HFX-APP01 SUPPLIED_BY Nordvik Hosting")).toBeTruthy();
    const confirmed = within(page).getByRole("region", { name: "Confirmed by you" });
    expect(within(confirmed).getByText("HFX-APP09 SUPPLIED_BY Nordvik Hosting")).toBeTruthy();
    expect(within(page).getByRole("list", { name: "Documents they rest on" }).textContent).toContain("inventory-servers.csv, version 1");

    calls.answers.set("knowledge_merge_undo", { merge_id: "g1", kept: "e-nv", merged: "e-nvas", undone: true });
    fireEvent.click(within(page).getByRole("button", { name: "Undo the merge of Nordvik AS" }));
    await within(page).findByText("The merge is undone: Nordvik AS is an entity of its own again.");
    expect(sent("knowledge_merge_undo")).toEqual([{ merged: "e-nvas" }]);
  });
});

describe("Related", () => {
  it("gains the organization's relations resting on a document", async () => {
    calls.answers.set("relations_get", { start: { kind: "DOCUMENT", id: "notes-v3", by_agent: false, from_inbox: false }, related: [], more: false });
    calls.answers.set("knowledge_related", { relations: [relation("v1", "e-fd", "e-app01", { tier: "CONFIRMED" }), relation("v2", "e-fd", "e-app09", { status: "REJECTED" })], more: true, entities: ENTITIES, documents: [NOTES] });
    render(<RelatedCard kind="DOCUMENT" id="notes-v3" />);
    const list = await screen.findByRole("list", { name: "The organization's relations resting on it" });
    expect(within(list).getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "FreightDesk RUNS_ON HFX-APP01 (Confirmed by you)",
      "FreightDesk RUNS_ON HFX-APP09 (rejected)",
    ]);
    expect(sent("knowledge_related")).toEqual([{ source_id: "notes-v3" }]);
    expect(screen.getByText("More than the 50 shown: see them in Library → Knowledge.")).toBeTruthy();
  });
});
