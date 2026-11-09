import { ClipboardCheck } from "lucide-react";
import type { ReactNode } from "react";
import type { BriefTool, TaskBriefed } from "./core";
import { DelegoCard, Facts } from "./ui";
import { dataClassText, denyText, effectText, inferenceRefusalText, localitiesText, reasonText, toolAbility } from "./words";

// M3 T3.6b (ux.md §2.3): the brief, as Core composed it (task.brief). It shows authority, not a
// plan of steps: where the data may go, what the agent may do without asking, what it must ask
// first, what it never does, when the task is done and its limits. The WebView decides none of
// it; every line is read from Core's answer.

type Sorted = { may: BriefTool[]; asks: BriefTool[]; never: BriefTool[]; missing: BriefTool[] };

function sortTools(tools: BriefTool[]): Sorted {
  const sorted: Sorted = { may: [], asks: [], never: [], missing: [] };
  for (const tool of tools) {
    const decision = tool.decision?.decision;
    if (!tool.decision) {
      sorted.missing.push(tool);
    } else if (decision === "ALLOW") {
      sorted.may.push(tool);
    } else if (decision === "REQUIRE_APPROVAL") {
      sorted.asks.push(tool);
    } else {
      sorted.never.push(tool);
    }
  }
  return sorted;
}

function toolLine(tool: BriefTool): string {
  return `${toolAbility(tool.tool_id)}: ${effectText(tool.class)}`;
}

/** What the agent may do, must ask, never does: Core's policy decision for each tool. */
export function Authority({ tools, asksUser }: { tools: BriefTool[]; asksUser: boolean }) {
  const sorted = sortTools(tools);
  const untrustedAsks = sorted.may.filter((tool) => tool.decision_untrusted?.decision === "REQUIRE_APPROVAL");
  const list = (items: ReactNode[], empty: string) =>
    items.length === 0 ? <p className="muted small">{empty}</p> : <ul className="brief-list">{items}</ul>;
  return (
    <div className="authority">
      <div>
        <h4 className="sub">May do without asking</h4>
        {list(
          sorted.may.map((tool) => <li key={tool.tool_id}>{toolLine(tool)}</li>),
          "Nothing.",
        )}
      </div>
      <div>
        <h4 className="sub">Asks you first</h4>
        {list(
          [
            ...sorted.asks.map((tool) => <li key={tool.tool_id}>{`${toolLine(tool)}, because ${reasonText(tool.decision?.reason ?? null)}`}</li>),
            ...untrustedAsks.map((tool) => (
              <li key={`${tool.tool_id}-untrusted`}>{`${toolLine(tool)}, once it has read content Delego cannot vouch for`}</li>
            )),
            ...(asksUser ? [<li key="questions">It may ask you questions while it works; your answers approve nothing.</li>] : []),
          ],
          "Nothing.",
        )}
      </div>
      <div>
        <h4 className="sub">Never</h4>
        <ul className="brief-list">
          {sorted.never.map((tool) => (
            <li key={tool.tool_id}>{`${toolLine(tool)}: ${denyText(tool.decision?.reason)}`}</li>
          ))}
          {sorted.missing.map((tool) => (
            <li key={tool.tool_id}>{`${tool.tool_id}: this build has no such tool, so it is never offered`}</li>
          ))}
          <li>Sends secret data (SECRET) to any model or destination.</li>
          <li>Takes destructive or bulk actions (R4).</li>
          <li>Uses a tool outside this list.</li>
        </ul>
      </div>
    </div>
  );
}

function modelLines(brief: TaskBriefed): [string, ReactNode][] {
  const model = brief.model;
  if (!model) {
    return [["Model", "none chosen: the run cannot call a model"]];
  }
  if (model.scripted) {
    return [["Model", "a model script of a development build; it sends nothing anywhere"]];
  }
  const where = model.refused ? (
    <span className="warning-text">{`Its calls would be refused: ${inferenceRefusalText(model.refused)} (${model.refused}).`}</span>
  ) : (
    `its context may go ${localitiesText(model.localities)}`
  );
  return [
    ["Model", `${model.model_id ?? "?"}, from provider ${model.provider_id ?? "?"}${model.declared_locality ? `, declared ${localitiesText([model.declared_locality])}` : ""}`],
    ["Model calls", where],
  ];
}

function doneWhen(brief: TaskBriefed): string {
  const parts: string[] = [];
  for (const tool of brief.acceptance.required_receipts ?? []) {
    parts.push(`${tool} has succeeded`);
  }
  for (const artifact of brief.acceptance.required_artifacts ?? []) {
    parts.push(`${artifact} exists`);
  }
  if (brief.skill) {
    parts.push("its output can be checked by code against the skill (every citation names a passage it read)");
  }
  return parts.length > 0 ? parts.join("; ") : "the model says it has finished and no step is unresolved";
}

/** The whole brief, as a Delego card with the actions the caller gives. */
export function BriefCard({ brief, follows, actions }: { brief: TaskBriefed; follows?: string; actions?: ReactNode }) {
  const budgets = brief.budgets;
  return (
    <DelegoCard label="Brief, checked by Delego" icon={ClipboardCheck} tone={brief.model?.refused ? "warn" : "plain"} actions={actions}>
      <p className="you-said">{brief.goal}</p>
      <Facts
        rows={[
          ...(follows ? ([["Follows up", follows]] as [string, ReactNode][]) : []),
          ["Skill", brief.skill ? `${brief.skill.id}, version ${brief.skill.version} (fingerprint ${brief.skill.digest.slice(0, 16)}…)` : "none"],
          ...modelLines(brief),
          ["Data", dataClassText(brief.data_class)],
          ["Your data rules", `data of this class may go ${localitiesText(brief.data_localities)}`],
          ["Most it may do", effectText(brief.max_class)],
          ["Done when", doneWhen(brief)],
          [
            "Limits",
            `${budgets.model_calls ?? "?"} model calls, ${budgets.tool_calls ?? "?"} tool calls, ${(budgets.total_tokens ?? 0).toLocaleString()} tokens, ${(budgets.max_output_tokens ?? 0).toLocaleString()} output tokens per call`,
          ],
        ]}
      />
      <Authority tools={brief.tools} asksUser={brief.asks_user} />
      <p className="small muted">The model chooses its steps as it works; the policy checks each one again when it is proposed, with its real destination.</p>
    </DelegoCard>
  );
}
