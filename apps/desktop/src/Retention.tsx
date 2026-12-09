import { useState } from "react";
import { call, type RetentionState, type RetentionSweep } from "./core";
import { usePolled } from "./poll";
import { describe, localTime, plural } from "./words";

// M7 T7.9 (architecture.md §18): Settings → Engine → Retention. How long a task's content (what
// its model answered, what its tools returned, its questions and your answers) is kept after the
// task ends: 30 days, 90 days, a year or never. A plain setting: it widens nothing, so no
// confirmation. It says what stays, that logs go after 30 days, and honestly that a backup keeps
// what was deleted until that backup is replaced.

const RULE_WORDS: Record<string, string> = {
  DAYS_30: "30 days",
  DAYS_90: "90 days",
  DAYS_365: "A year",
  NEVER: "Never",
};

/** A rule, in words. */
export function ruleText(rule: string): string {
  return RULE_WORDS[rule] ?? rule;
}

/** What the window says once the rule changed. */
function changedText(rule: string): string {
  return rule === "NEVER" ? "From now on a task's content is kept." : `From now on a task's content is deleted ${ruleText(rule).toLowerCase()} after it ends.`;
}

/** What a sweep did, in words. */
export function sweepText(sweep: RetentionSweep): string {
  const did: string[] = [];
  if (sweep.runs > 0) {
    did.push(`the content of ${plural(sweep.runs, "task", "tasks")}`);
  }
  if (sweep.plan_runs > 0) {
    did.push(`the notes of ${plural(sweep.plan_runs, "plan run", "plan runs")}`);
  }
  if (sweep.logs > 0) {
    did.push(plural(sweep.logs, "log file", "log files"));
  }
  const what = did.length === 0 ? "nothing was due" : did.length === 1 ? did[0] : `${did.slice(0, -1).join(", ")} and ${did[did.length - 1]}`;
  // M7 T7.9 (independent review, finding 7): what could not be deleted is tried again.
  const failed = sweep.failed ?? 0;
  const left = failed > 0 ? `. ${plural(failed, "task", "tasks")} could not be deleted now; Delego tries again at the next check` : "";
  return `Last checked ${localTime(sweep.at_ms)}: ${what}${left}`;
}

/** Said under the rule. */
export const KEPT_TEXT =
  "A task's content is what its model answered, what its tools returned, its questions and your answers, and a plan run's notes. The task itself stays, with its history, its summary and its outputs, and what Delego did outside your computer. Your documents and the facts you kept stay.";

/** Said under the rule (T7.9: Settings says it honestly). */
export const BACKUP_TRUTH =
  "A backup made before the content was deleted still holds it, until that backup is replaced (Delego keeps its last 7), and so does any copy of a backup you saved elsewhere.";

export function RetentionCard() {
  const state = usePolled<RetentionState>("retention_get");
  const [busy, setBusy] = useState(false);
  const [chosen, setChosen] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const current = chosen ?? state.value?.run_content ?? null;
  const choose = (rule: string) => {
    setBusy(true);
    setOutcome(null);
    call<RetentionState>("retention_set", { run_content: rule })
      .then((answer) => {
        setChosen(answer.body.run_content);
        setOutcome(changedText(answer.body.run_content));
      })
      .catch((error: unknown) => setOutcome(`Not changed: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        state.reload();
      });
  };
  const choices = state.value?.choices ?? [];
  return (
    <section className="stack" aria-labelledby="retention-title">
      <h4 id="retention-title" className="block-title">
        Retention
      </h4>
      {state.problem && <p role="alert">{`Retention could not be read: ${state.problem}`}</p>}
      {choices.length > 0 && (
        <div className="small grant-pick" role="radiogroup" aria-label="Delete a task's content after it ends">
          <span>Delete a task's content after it ends:</span>
          {choices.map((rule) => (
            <label key={rule}>
              <input type="radio" name="retention-rule" value={rule} checked={current === rule} disabled={busy} onChange={() => choose(rule)} /> {ruleText(rule)}
            </label>
          ))}
        </div>
      )}
      <p className="small muted">{KEPT_TEXT}</p>
      <p className="small muted">{BACKUP_TRUTH}</p>
      {state.value && <p className="small muted">{`Logs are deleted ${state.value.logs_days} days after their day.`}</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {state.value?.last_sweep && <p className="small">{sweepText(state.value.last_sweep)}</p>}
    </section>
  );
}
