import { FileSearch, PackageCheck, Table2, type LucideIcon } from "lucide-react";
import type { Pinned, RunSummary } from "./core";
import { TERMINAL } from "./words";

// M3 T3.6b (ux.md §4.4): agents are presets of this app, labelled as such. A preset is a skill,
// the limits a task starts with and the starting points the form offers; the model is chosen
// for each task from the models enabled in Core (no model name is written here), and what the
// agent may do is derived by Core from the skill's tools and the person's rules (task.brief).
// Agent definitions stored in Core come with M5.

export type AgentPreset = {
  id: string;
  name: string;
  role: string;
  purpose: string;
  icon: LucideIcon;
  /** The skill a task of this agent follows; null for a planned agent. */
  skill: string | null;
  /** When a planned agent arrives. */
  planned: string | null;
  /** What it hands back, from its skill. */
  output: string;
  /** What it reads. */
  reads: string;
  starters: string[];
  /** The highest action class a task of this agent may use (its skill asks for no more). */
  maxClass: string;
  /** The limits a task starts with; Core caps them at the skill's own limits. */
  budgets: { model_calls: number; tool_calls: number; total_tokens: number; max_output_tokens: number; model_attempts: number };
  /** Started only by a hand-over from another task's page (M4 T4.6), never from Assign work. */
  handover: boolean;
};

export const AGENTS: AgentPreset[] = [
  {
    id: "investigator",
    name: "Investigator",
    role: "Evidence reports",
    purpose: "Answers a question from your documents and the files you add, with a citation for every claim.",
    icon: FileSearch,
    skill: "delego/evidence-report",
    planned: null,
    output: "An evidence report (JSON): a summary, findings that each cite the passages they rest on, and the gaps the documents leave. Checked by code when it finishes.",
    reads: "The documents in your workspace and the files you add to the inbox; the inbox's text is treated as content Delego cannot vouch for.",
    starters: [
      "How did revenue develop in Q3? Write an evidence report.",
      "What do our documents say about the supplier contracts? Cite every claim.",
      "Summarise the decisions recorded in the meeting notes, with citations.",
    ],
    maxClass: "R2",
    budgets: { model_calls: 16, tool_calls: 24, total_tokens: 400000, max_output_tokens: 8000, model_attempts: 2 },
    handover: false,
  },
  {
    id: "courier",
    name: "Courier",
    role: "Publishes an exact version",
    purpose: "Publishes a checked report to an account's repository, exactly the version you saw, once you approve.",
    icon: PackageCheck,
    skill: "delego/publish-report",
    planned: null,
    output: "A receipt: the repository, the file's path, its commit and the hash of the published bytes. Checked by code when it finishes.",
    reads: "One exact report version another agent wrote, handed over from that report's task page.",
    starters: [],
    maxClass: "R3",
    budgets: { model_calls: 4, tool_calls: 2, total_tokens: 60000, max_output_tokens: 2000, model_attempts: 2 },
    handover: true,
  },
  {
    id: "collator",
    name: "Collator",
    role: "Tables from documents",
    purpose: "Builds a table from many documents, each cell traced to its passage.",
    icon: Table2,
    skill: null,
    planned: "M5",
    output: "A table with a citation per cell.",
    reads: "The documents you choose.",
    starters: [],
    maxClass: "R2",
    budgets: { model_calls: 16, tool_calls: 24, total_tokens: 400000, max_output_tokens: 8000, model_attempts: 2 },
    handover: false,
  },
];

/** How to give work to an agent started only by a hand-over. */
export const HANDOVER_NOTE = 'Courier starts from a report: open the report\'s task page and use "Publish this version…".';

export function agentById(id: string | undefined): AgentPreset | undefined {
  return AGENTS.find((agent) => agent.id === id);
}

/** The agent a run belongs to: the preset whose skill the run pinned. */
export function agentOfSkill(skill: string | null | undefined): AgentPreset | undefined {
  return skill ? AGENTS.find((agent) => agent.skill === skill) : undefined;
}

/** The name a run's agent goes by in the conversation; "the agent" for a run of no preset. */
export function agentName(skill: string | null | undefined): string {
  return agentOfSkill(skill)?.name ?? "the agent";
}

/** The text with its first letter in capitals, to start a sentence or a label. */
export function cap(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** A task's configuration for this agent, as Core resolves it (the skill's tools, its caps). */
export function presetConfig(
  agent: AgentPreset,
  choice: { provider: string; model: string } | null,
  dataClass: string,
  askUser: boolean,
  budgets: AgentPreset["budgets"],
): Record<string, unknown> {
  const config: Record<string, unknown> = {
    system: [],
    tools: [],
    max_class: agent.maxClass,
    data_class: dataClass,
    budgets,
    ask_user: askUser,
  };
  if (agent.skill) {
    config.skill = { id: agent.skill };
  }
  if (choice) {
    config.model = choice;
  }
  return config;
}

/** The configuration of a follow-up: the same inputs and limits as the run it follows. */
export function followUpConfig(pinned: Pinned): Record<string, unknown> {
  const config: Record<string, unknown> = {
    system: [],
    tools: pinned.skill ? [] : (pinned.tools ?? []),
    max_class: pinned.max_class ?? "R1",
    data_class: pinned.data_class ?? "INTERNAL",
    budgets: pinned.budgets ?? {},
    ask_user: pinned.ask_user,
  };
  if (pinned.skill) {
    config.skill = { id: pinned.skill.id };
  }
  if (pinned.model) {
    config.model = { provider: pinned.model.provider, model: pinned.model.model };
  }
  return config;
}

export type AgentState = { words: string; tone: "plain" | "live" | "auth" | "warn" | "bad" | "ok"; live: RunSummary[]; waiting: RunSummary[] };

/** An agent's state from the runs Core lists: waiting for you, working, idle or planned. */
export function agentState(agent: AgentPreset, runs: RunSummary[]): AgentState {
  if (agent.planned) {
    return { words: `Planned · ${agent.planned}`, tone: "plain", live: [], waiting: [] };
  }
  const mine = runs.filter((run) => run.skill_id === agent.skill && !TERMINAL.includes(run.status));
  const waiting = mine.filter((run) => run.waiting_reason === "APPROVAL" || run.waiting_reason === "USER_INPUT");
  if (waiting.length > 0) {
    return { words: "Waiting for you", tone: "auth", live: mine, waiting };
  }
  if (mine.length > 0) {
    return { words: "Working", tone: "live", live: mine, waiting };
  }
  return { words: "Idle", tone: "plain", live: mine, waiting };
}
