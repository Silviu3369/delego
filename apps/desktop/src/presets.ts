import { Bot, FileSearch, PackageCheck, Table2, type LucideIcon } from "lucide-react";
import type { CoreAgent, Pinned, RunSummary } from "./core";
import { usePolled } from "./poll";
import { TERMINAL } from "./words";

// M3 T3.6b (ux.md §4.4): how each agent is shown: its icon, its starting points, what it reads
// and hands back. Since M5 T5.3 the agent itself is defined in Core (`coreId`): its version,
// skill, tools, default model and limits come from `agent_list`, and a task names the agent,
// whose authority Core derives. The presets' limits are only a fallback while Core is read.

export type AgentPreset = {
  id: string;
  /** The agent's id in Core; null for a planned agent. */
  coreId: string | null;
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
    coreId: "delego/investigator",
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
    coreId: "delego/courier",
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
    coreId: "delego/collator",
    name: "Collator",
    role: "Tables from documents",
    purpose: "Builds a table from your documents, one row per item, each cell traced to the passage it comes from.",
    icon: Table2,
    skill: "delego/extract-table",
    planned: null,
    output: "A table (JSON): its columns, one row per item with every cell citing its passage, and the values the documents do not give. Checked by code when it finishes; a CSV copy can be saved.",
    reads: "The documents in your Library.",
    starters: [
      "Compare the supplier offers: supplier, unit price, delivery time and how long each offer is valid. Build a table.",
      "List the invoices: supplier, invoice number, amount and due date. Build a table.",
      "Extract every contract's party, start date and end date into a table.",
    ],
    maxClass: "R2",
    budgets: { model_calls: 16, tool_calls: 30, total_tokens: 400000, max_output_tokens: 8000, model_attempts: 2 },
    handover: false,
  },
];

/** How to give work to an agent started only by a hand-over. */
export const HANDOVER_NOTE = 'Courier starts from a report: open the report\'s task page and use "Publish this version…".';

export function agentById(id: string | undefined, yours: AgentPreset[] = []): AgentPreset | undefined {
  return AGENTS.find((agent) => agent.id === id) ?? yours.find((agent) => agent.id === id);
}

/** An agent the person made (M5 T5.13, Agent Studio), shown like the app's own: everything
 * from its definition in Core; its authority stays Core's to derive. */
export function presetOfCore(agent: CoreAgent): AgentPreset {
  return {
    id: agent.agent_id,
    coreId: agent.agent_id,
    name: agent.name,
    role: agent.role,
    purpose: agent.purpose,
    icon: Bot,
    skill: agent.skill_id,
    planned: null,
    output: "What its skill writes, checked by code when it finishes.",
    reads: "What its skill's tools read, within your data rules.",
    starters: [],
    maxClass: agent.max_class,
    budgets: agent.limits,
    handover: false,
  };
}

/** The agents the person made: those Core defines beyond the app's own. */
export function useYourAgents(): { agents: AgentPreset[]; loaded: boolean; reload: () => void } {
  const core = useCoreAgents();
  const own = new Set(AGENTS.map((agent) => agent.coreId));
  const agents = [...core.byId.values()].filter((agent) => !own.has(agent.agent_id)).map(presetOfCore);
  return { agents, loaded: core.loaded, reload: core.reload };
}

/** The agent a run belongs to: the preset whose skill the run pinned, the app's own first,
 * then the person's (`yours`, M5 T5.13). */
export function agentOfSkill(skill: string | null | undefined, yours: AgentPreset[] = []): AgentPreset | undefined {
  return skill ? (AGENTS.find((agent) => agent.skill === skill) ?? yours.find((agent) => agent.skill === skill)) : undefined;
}

/** The name a run's agent goes by in the conversation; "the agent" for a run of no preset. */
export function agentName(skill: string | null | undefined, yours: AgentPreset[] = []): string {
  return agentOfSkill(skill, yours)?.name ?? "the agent";
}

/** The text with its first letter in capitals, to start a sentence or a label. */
export function cap(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** A task's configuration for this agent: choices only. Core takes the agent's tools, system
 * texts and highest class from its definition and skill, and refuses a task from this window
 * that sends them (M5 T5.3, external audit F2). A planned agent has no definition in Core yet,
 * so Core refuses its task. */
export function presetConfig(
  agent: AgentPreset,
  choice: { provider: string; model: string } | null,
  dataClass: string,
  askUser: boolean,
  budgets: AgentPreset["budgets"],
): Record<string, unknown> {
  const config: Record<string, unknown> = {
    data_class: dataClass,
    budgets,
    ask_user: askUser,
  };
  if (agent.coreId) {
    config.agent = { id: agent.coreId };
  }
  if (choice) {
    config.model = choice;
  }
  return config;
}

/** The agents Core defines, by id (M5 T5.3). */
export function useCoreAgents(): { byId: Map<string, CoreAgent>; problem: string | null; loaded: boolean; reload: () => void } {
  const listed = usePolled<{ agents: CoreAgent[] }>("agent_list");
  const byId = new Map((listed.value?.agents ?? []).map((agent) => [agent.agent_id, agent]));
  return { byId, problem: listed.problem, loaded: listed.value !== null, reload: listed.reload };
}

/** An agent's Core definition in plain words: its version, its tools and their effect. */
export function coreAgentText(agent: CoreAgent): string {
  const tools = agent.tools.map((tool) => tool.tool_id).join(", ");
  return `Defined in Core, version ${agent.version}${agent.first_party ? " (comes with Delego)" : ""}; it may use ${tools}${agent.narrowed ? ", a narrowing of its skill's tools" : ""}.`;
}

/** The agent a follow-up of a run goes to: the one the run pinned, or, for a run from before
 * agents were defined in Core, the agent of its skill; null when there is none. */
export function followUpAgent(pinned: Pinned, agents: Map<string, CoreAgent>): string | null {
  if (pinned.agent?.id) {
    return pinned.agent.id;
  }
  const bySkill = [...agents.values()].find((agent) => agent.skill_id === pinned.skill?.id);
  return bySkill?.agent_id ?? null;
}

/** The configuration of a follow-up: the same agent, inputs and limits as the run it follows;
 * choices only, as for any task from this window. */
export function followUpConfig(pinned: Pinned, agentId: string): Record<string, unknown> {
  const config: Record<string, unknown> = {
    data_class: pinned.data_class ?? "INTERNAL",
    budgets: pinned.budgets ?? {},
    ask_user: pinned.ask_user,
    agent: { id: agentId },
  };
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
