// M9 T9.13: a routine that syncs a source, made in the window. It names only the source, when it
// fires and what a missed firing does: Core refuses one that names anything of a task (ADR-036,
// 10). No source is chosen for the person, and one that can never sync again is not offered.
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { SourceView } from "./core";
import { REFRESH_MS } from "./poll";
import { WorkflowsPlace } from "./Workflows";

const calls = vi.hoisted(() => ({
  answers: new Map<string, unknown>(),
  refused: new Set<string>(),
  sent: [] as [string, unknown][],
}));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    return calls.refused.has(command) ? Promise.reject(new Error("Core said no")) : Promise.resolve({ kind: command, body: calls.answers.get(command) ?? {} });
  }),
}));

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
  calls.refused.clear();
});

function sent(command: string): unknown[] {
  return calls.sent.filter(([name]) => name === command).map(([, args]) => args);
}

function source(id: string, name: string, more: Partial<SourceView> = {}): SourceView {
  return {
    sync_source_id: id,
    name,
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
    ...more,
  };
}

const AGENT = {
  agent_id: "delego/investigator",
  name: "Investigator",
  version: 1,
  role: "role",
  purpose: "purpose",
  skill_id: "skill",
  narrowed: false,
  max_class: "R2",
  model: null,
  limits: { model_calls: 8, tool_calls: 8, total_tokens: 100000, max_output_tokens: 2000, model_attempts: 1 },
  first_party: true,
  created_at_ms: 1,
  tools: [{ tool_id: "workspace.search", class: "R1", egress: false }],
};

/** The form, open, over `sources`. */
async function form(sources: SourceView[]): Promise<HTMLElement> {
  const answers = { routine_list: { routines: [] }, agent_list: { agents: [AGENT] }, plan_list: { plans: [], runs: [] }, account_list: { accounts: [], connectors: [] }, provider_list: { providers: [] }, source_list: { sources }, routine_add: { routine: {} } };
  for (const [command, body] of Object.entries(answers)) {
    calls.answers.set(command, body);
  }
  render(<WorkflowsPlace onOpenRun={() => undefined} />);
  await waitFor(() => expect(sent("agent_list").length).toBeGreaterThan(0));
  fireEvent.click(await screen.findByRole("button", { name: "New routine…" }));
  return screen.findByRole("region", { name: "New routine" });
}

function saveIn(region: HTMLElement): HTMLButtonElement {
  return within(region).getByRole("button", { name: "Save as a draft" });
}

const TASK_FIELDS = ["Agent", "Task for the agent", "Model", "Data it may read", "Read the files new in the inbox since it last looked", "If a task fails, try again"];

describe("a routine that syncs a source, made in the window", () => {
  it("names the source, when and what a missed firing does, and nothing of a task", async () => {
    const region = await form([source("s1", "Company"), source("s2", "Contracts")]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    for (const field of TASK_FIELDS) {
      expect(within(region).queryByLabelText(field), field).toBeNull();
    }
    // None is chosen for the person.
    const choice = (await within(region).findByLabelText("Source to sync")) as HTMLSelectElement;
    expect(choice.value).toBe("");
    expect(saveIn(region).disabled).toBe(true);
    fireEvent.change(choice, { target: { value: "s2" } });
    expect(region.textContent).toContain("owner/repository, branch main, folder docs");
    fireEvent.change(within(region).getByLabelText("Routine name"), { target: { value: " Contracts every morning " } });
    fireEvent.click(within(region).getByLabelText("Every day"));
    fireEvent.change(within(region).getByLabelText("At (HH:MM, local time)"), { target: { value: "07:30" } });
    fireEvent.change(within(region).getByLabelText("Time zone (IANA, as Europe/Brussels)"), { target: { value: "Europe/Brussels" } });
    fireEvent.click(within(region).getByLabelText("Sync once, for the latest missed firing"));
    fireEvent.click(saveIn(region));
    await waitFor(() =>
      expect(sent("routine_add")).toEqual([
        { routine: { name: "Contracts every morning", sync_source_id: "s2", trigger: { every: "day", at: "07:30" }, time_zone: "Europe/Brussels", missed: "LATEST_ONCE" } },
      ]),
    );
    expect(await screen.findByText("Saved as a draft: enable Contracts every morning to let it run.")).toBeTruthy();
  });

  it("proposes a name for what it does, and keeps the person's", async () => {
    const region = await form([source("s1", "Company")]);
    const name = within(region).getByLabelText("Routine name") as HTMLInputElement;
    expect(name.value).toBe("Monday inbox");
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    expect(name.value).toBe("Weekly sync");
    fireEvent.click(within(region).getByLabelText("Give an agent a task"));
    expect(name.value).toBe("Monday inbox");
    fireEvent.change(name, { target: { value: "Mine" } });
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    expect(name.value).toBe("Mine");
  });

  it("back to an agent's task, names no source", async () => {
    const region = await form([source("s1", "Company")]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    fireEvent.change(await within(region).findByLabelText("Source to sync"), { target: { value: "s1" } });
    fireEvent.click(within(region).getByLabelText("Give an agent a task"));
    expect(within(region).queryByLabelText("Source to sync")).toBeNull();
    fireEvent.click(saveIn(region));
    await waitFor(() => expect(sent("routine_add")).toHaveLength(1));
    const [{ routine }] = sent("routine_add") as [{ routine: Record<string, unknown> }];
    expect(routine).not.toHaveProperty("sync_source_id");
    expect(routine).toMatchObject({ agent_id: "delego/investigator", inbox: "NEW", retries: 0 });
  });

  it("offers no source that can never sync again, and says why", async () => {
    const region = await form([source("s1", "Company", { account_removed: true }), source("s2", "Contracts")]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    const choice = await within(region).findByLabelText("Source to sync");
    expect([...choice.querySelectorAll("option")].map((option) => option.textContent)).toEqual(["Choose a source", "Contracts"]);
    expect(within(region).getByText("Not offered, since its account was removed: Company.")).toBeTruthy();
  });

  it("lets go of the source chosen once it can never sync again", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const region = await form([source("s1", "Company"), source("s2", "Contracts")]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    fireEvent.change(await within(region).findByLabelText("Source to sync"), { target: { value: "s1" } });
    expect(saveIn(region).disabled).toBe(false);
    // The next reading says that its account was removed.
    calls.answers.set("source_list", { sources: [source("s1", "Company", { account_removed: true }), source("s2", "Contracts")] });
    await act(() => vi.advanceTimersByTimeAsync(REFRESH_MS));
    expect(saveIn(region).disabled).toBe(true);
    expect((within(region).getByLabelText("Source to sync") as HTMLSelectElement).value).toBe("");
  });

  it("says what a source waits for, and still makes the routine", async () => {
    const region = await form([source("s1", "Company", { waits_for_account: true })]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    fireEvent.change(await within(region).findByLabelText("Source to sync"), { target: { value: "s1" } });
    expect(within(region).getByText(/^The service refused its account, so nothing is sent\./)).toBeTruthy();
    expect(saveIn(region).disabled).toBe(false);
  });

  it("with no source to sync, says where to add one and saves nothing", async () => {
    const region = await form([]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    expect(await within(region).findByText("No source to sync yet: add one in Connections, Sources first.")).toBeTruthy();
    expect(within(region).queryByLabelText("Source to sync")).toBeNull();
    expect(saveIn(region).disabled).toBe(true);
  });

  it("says when the sources could not be read, never that there are none", async () => {
    calls.refused.add("source_list");
    const region = await form([]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    expect(await within(region).findByText(/^The sources could not be read: /)).toBeTruthy();
    expect(region.textContent).not.toContain("No source to sync yet");
    expect(saveIn(region).disabled).toBe(true);
  });

  it("says why Core refused it, and keeps what was written", async () => {
    calls.refused.add("routine_add");
    const region = await form([source("s1", "Company")]);
    fireEvent.click(within(region).getByLabelText("Sync a source"));
    fireEvent.change(await within(region).findByLabelText("Source to sync"), { target: { value: "s1" } });
    fireEvent.click(saveIn(region));
    expect((await within(region).findByRole("alert")).textContent).toContain("Not saved: ");
    expect((within(region).getByLabelText("Source to sync") as HTMLSelectElement).value).toBe("s1");
  });
});
