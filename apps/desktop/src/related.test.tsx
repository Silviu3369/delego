// M7 T7.13: "Related" on a task's, an output's and a document's page. A list grouped by
// relation, headings and lists a screen reader walks, those one step away first, then what is
// related to each of them; "more" when Core found more than it gives; a task an agent's plan
// wrote is never named by its words; no drawn graph.
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RelatedCard, groupsOf, itemText, relationLabel } from "./Related";
import type { RelatedItemView, RelatedView, RelationsListing } from "./core";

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

function item(kind: RelatedItemView["kind"], id: string, more: Partial<RelatedItemView> = {}): RelatedItemView {
  return { kind, id, by_agent: false, from_inbox: false, ...more };
}

const RUN = item("RUN", "r1", { name: "How did revenue develop in Q3?", status: "SUCCEEDED", data_class: "INTERNAL" });
const Q3 = item("DOCUMENT", "s1", { name: "q3.md", version: "1", data_class: "INTERNAL" });
const NOTES = item("DOCUMENT", "s2", { name: "notes.md", version: "2", data_class: "CONFIDENTIAL", from_inbox: true });
const OUTPUT = item("ARTIFACT", "a1", { name: "reports/q3.json", version: "1", data_class: "INTERNAL" });
const SEARCH = item("TOOL", "workspace.search", { name: "workspace.search", version: "1" });
const STEP = item("RUN", "r2", { status: "SUCCEEDED", by_agent: true, data_class: "INTERNAL" });

function related(relation: string, from: RelatedItemView, to: RelatedItemView, step = 1, through?: RelatedItemView): RelatedView {
  return { relation, from, to, step, through, at_ms: 1 };
}

function listing(more = false): RelationsListing {
  return {
    start: RUN,
    related: [
      related("CALLED_TOOL", RUN, SEARCH),
      related("RETRIEVED", RUN, Q3),
      related("RETRIEVED", RUN, NOTES),
      related("INCLUDED", RUN, Q3),
      related("GENERATED_BY", OUTPUT, RUN),
      related("REFERS_TO", OUTPUT, Q3, 2, OUTPUT),
      related("RETRIEVED", STEP, Q3, 2, Q3),
    ],
    more,
  };
}

describe("related items' words", () => {
  it("name each item, and never a task by an agent's words", () => {
    expect(itemText(RUN)).toBe('Task "How did revenue develop in Q3?" (succeeded)');
    expect(itemText(STEP)).toBe("A task of a plan an agent proposed (succeeded)");
    expect(itemText(Q3)).toBe("q3.md, version 1");
    expect(itemText(NOTES)).toBe("notes.md, version 2, added through the inbox: content Delego cannot vouch for");
    expect(itemText(OUTPUT)).toBe("Output reports/q3.json, version 1");
    expect(itemText(SEARCH)).toBe("Tool workspace.search, version 1");
    expect(itemText(item("MODEL", "provider-a", { name: "model-a" }))).toBe("Model model-a of provider provider-a");
    expect(itemText(item("SKILL", "ab".repeat(32), { name: "delego/evidence-report", version: "1.0.0" }))).toBe("Skill delego/evidence-report 1.0.0");
    expect(itemText(item("SKILL", "ab".repeat(32)))).toBe(`A skill not stored here (${"ab".repeat(6)}…)`);
    expect(itemText(item("ROUTINE", "o1", { name: "Monday inbox" }))).toBe('Routine "Monday inbox"');
    expect(itemText(item("PLAN_RUN", "p1", { name: "Quarter", status: "RUNNING" }))).toBe('Plan run of "Quarter" (running)');
    expect(itemText(item("PLAN_RUN", "p1", { by_agent: true, status: "SUCCEEDED" }))).toBe("A run of a plan an agent proposed (succeeded)");
  });

  // M9 T9.9: a synced document names its source and its path there, never the inbox.
  it("name a synced document by its source, as content Delego cannot vouch for", () => {
    const document = { kind: "DOCUMENT" as const, id: "d", name: "policy.md", version: "2", by_agent: false, from_inbox: false };
    expect(itemText({ ...document, synced_from: { source: "Company", path: "archive/policy.md" } })).toBe("policy.md, version 2, of the source Company (archive/policy.md): content Delego cannot vouch for");
    expect(itemText({ ...document, from_inbox: true })).toBe("policy.md, version 2, added through the inbox: content Delego cannot vouch for");
    expect(itemText(document)).toBe("policy.md, version 2");
    expect(itemText({ ...document, name: "policy.docx", read_from: { format: "WORD" } })).toBe("policy.docx, version 2, read from a Word file: content Delego cannot vouch for");
  });

  it("say each relation from the side of the item nearer the start, keeping retrieved, given and cited apart", () => {
    expect(relationLabel("RETRIEVED", true)).toBe("Documents it retrieved");
    expect(relationLabel("RETRIEVED", false)).toBe("Tasks that retrieved it");
    expect(relationLabel("INCLUDED", true)).toBe("Documents given to its model");
    expect(relationLabel("INCLUDED", false)).toBe("Tasks whose model was given it");
    expect(relationLabel("REFERS_TO", true)).toBe("Documents it cites");
    expect(relationLabel("REFERS_TO", false)).toBe("Outputs that cite it");
    expect(relationLabel("GENERATED_BY", true)).toBe("Task that wrote it");
    expect(relationLabel("GENERATED_BY", false)).toBe("Outputs it wrote");
    expect(relationLabel("TRIGGERED", false)).toBe("Routine that started it");
    expect(relationLabel("HAD_STEP", false)).toBe("Plan run it is a step of");
  });

  it("group those one step away by relation, then those two steps away by the item they are reached through", () => {
    const groups = groupsOf(listing());
    expect(groups.map((group) => group.title)).toEqual([
      "Tools called",
      "Documents it retrieved",
      "Documents given to its model",
      "Outputs it wrote",
      "Through Output reports/q3.json, version 1",
      "Through q3.md, version 1",
    ]);
    expect(groups[1].lines).toEqual(["q3.md, version 1", "notes.md, version 2, added through the inbox: content Delego cannot vouch for"]);
    expect(groups[4].lines).toEqual(["Documents it cites: q3.md, version 1"]);
    expect(groups[5].lines).toEqual(["Tasks that retrieved it: A task of a plan an agent proposed (succeeded)"]);
  });
});

describe("the Related list", () => {
  it("asks Core for the item's relations and shows them as headings and lists", async () => {
    calls.answers.set("relations_get", listing());
    render(<RelatedCard kind="RUN" id="r1" />);
    const region = await screen.findByRole("region", { name: "Related" });
    // M8 T8.7: a run's Related also asks for the relations it proposed.
    expect(calls.sent).toEqual([
      ["relations_get", { kind: "RUN", id: "r1" }],
      ["knowledge_related", { run_id: "r1" }],
    ]);
    await waitFor(() => expect(within(region).getByRole("heading", { name: "Documents it retrieved" })).toBeTruthy());
    const retrieved = within(region).getByRole("list", { name: "Documents it retrieved" });
    expect(within(retrieved).getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "q3.md, version 1",
      "notes.md, version 2, added through the inbox: content Delego cannot vouch for",
    ]);
    expect(within(region).queryByText(/more are related/i)).toBeNull();
    expect(region.querySelector("svg circle, canvas")).toBeNull();
  });

  it("says when there are more than it shows, and when nothing is related", async () => {
    calls.answers.set("relations_get", listing(true));
    render(<RelatedCard kind="DOCUMENT" id="s1" />);
    expect(await screen.findByText(/More are related than the 50 shown/)).toBeTruthy();
    cleanup();
    calls.answers.set("relations_get", { start: Q3, related: [], more: false });
    render(<RelatedCard kind="DOCUMENT" id="s1" />);
    expect(await screen.findByText("Nothing is related to it yet.")).toBeTruthy();
  });

  // M9 T9.12: a task that proposed nothing because its document states nothing says so here.
  it("names the documents a task said state no relation, as its model's word", async () => {
    calls.answers.set("relations_get", listing());
    calls.answers.set("knowledge_related", {
      relations: [],
      more: false,
      entities: [],
      documents: [{ source_id: "rules-v1", name: "kitchen-rules.md", version: 1, data_class: "INTERNAL" }],
      no_relations: [{ source_id: "rules-v1", run_id: "r1", data_class: "INTERNAL", created_at_ms: 1 }],
    });
    render(<RelatedCard kind="RUN" id="r1" />);
    const list = await screen.findByRole("list", { name: "Documents its model said state no relation" });
    expect(within(list).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["kitchen-rules.md, version 1 (not verified)"]);
    expect(screen.queryByRole("list", { name: "Relations it proposed" })).toBeNull();
    expect(screen.queryByText("More than the 50 shown.")).toBeNull();
  });

  // Independent review of T9.12, finding 6: a list that was cut says so.
  it("says when a task said it of more documents than it shows", async () => {
    calls.answers.set("relations_get", listing());
    calls.answers.set("knowledge_related", {
      relations: [],
      more: false,
      entities: [],
      documents: [{ source_id: "rules-v1", name: "kitchen-rules.md", version: 1, data_class: "INTERNAL" }],
      no_relations: [{ source_id: "rules-v1", run_id: "r1", data_class: "INTERNAL", created_at_ms: 1 }],
      no_relations_more: true,
    });
    render(<RelatedCard kind="RUN" id="r1" />);
    expect(await screen.findByText("More than the 50 shown.")).toBeTruthy();
  });

  it("says why Core shows none for a task with secret data, as a note, and a failure as an alert", async () => {
    calls.refusals.set("relations_get", { code: "refused", message: "the run holds secret data, whose relations are never shown" });
    render(<RelatedCard kind="RUN" id="r9" />);
    expect(await screen.findByText("Not shown: the run holds secret data, whose relations are never shown.")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    cleanup();
    calls.refusals.set("relations_get", { code: "core_unavailable", message: "The engine is not running." });
    render(<RelatedCard kind="RUN" id="r9" />);
    expect((await screen.findByRole("alert")).textContent).toBe("Its relations could not be read: The engine is not running.");
  });
});
