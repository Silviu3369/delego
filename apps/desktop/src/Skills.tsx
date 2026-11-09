import { FolderOpen, PackageCheck } from "lucide-react";
import { useState } from "react";
import { call, type SkillView } from "./core";
import { usePolled } from "./poll";
import { DelegoCard, Facts, Glyph, Pill } from "./ui";
import { capabilityText, describe, toolAbility } from "./words";

// M3 T3.7 (ux.md §4.4): Agents → Skills. Every stored package with what a review needs: what
// it is for, the tools it requests (it grants nothing), the capabilities its model must have,
// the limits it caps a run at, and any problem its validation found. Importing takes a folder
// the person chooses in the shell's Windows dialog; the WebView never names a path. A new
// version is enabled only by the person.

const STATUS_WORDS: Record<string, { words: string; tone: "ok" | "plain" | "warn" | "bad" }> = {
  ENABLED: { words: "Enabled", tone: "ok" },
  VALIDATED: { words: "Checked, not enabled", tone: "warn" },
  IMPORTED: { words: "Did not pass its checks", tone: "bad" },
  DEPRECATED: { words: "Replaced by a newer version", tone: "plain" },
  REVOKED: { words: "Revoked", tone: "bad" },
};

function limitsText(limits: SkillView["limits"]): string {
  if (!limits) {
    return "none";
  }
  const parts: string[] = [];
  if (limits.model_calls != null) parts.push(`${limits.model_calls} model calls`);
  if (limits.tool_calls != null) parts.push(`${limits.tool_calls} tool calls`);
  if (limits.total_tokens != null) parts.push(`${limits.total_tokens.toLocaleString()} tokens`);
  if (limits.max_output_tokens != null) parts.push(`${limits.max_output_tokens.toLocaleString()} output tokens per call`);
  return parts.length ? parts.join(", ") : "none";
}

function SkillCard({ skill, onChanged }: { skill: SkillView; onChanged: () => void }) {
  const [outcome, setOutcome] = useState<string | null>(null);
  const status = STATUS_WORDS[skill.status] ?? { words: skill.status, tone: "plain" as const };
  const enable = () => {
    setOutcome(null);
    call("skill_enable", { digest: skill.digest })
      .then(() => setOutcome("Enabled: new tasks pin this version."))
      .catch((error: unknown) => setOutcome(`Not enabled: ${describe(error)}`))
      .finally(onChanged);
  };
  return (
    <DelegoCard
      label={skill.skill_id ?? skill.name}
      icon={PackageCheck}
      tone={skill.status === "ENABLED" ? "ok" : skill.status === "IMPORTED" ? "bad" : "plain"}
      aside={<Pill tone={status.tone}>{`${status.words} (${skill.status})`}</Pill>}
      actions={
        skill.status === "VALIDATED" ? (
          <button type="button" className="btn btn-primary" onClick={enable}>
            Enable this version
          </button>
        ) : undefined
      }
    >
      {skill.description && <p>{skill.description}</p>}
      <Facts
        rows={[
          ["Version", skill.version ?? "unknown"],
          ["Origin", skill.trust === "FIRST_PARTY" ? "Comes with Delego (FIRST_PARTY)" : "Imported by you (IMPORTED)"],
          ["Tools it requests", skill.tools.length ? skill.tools.map(toolAbility).join("; ") : "none"],
          ["Its model must", skill.requires.length ? skill.requires.map(capabilityText).join("; ") : "nothing in particular"],
          ["Limits it sets", limitsText(skill.limits)],
          ["Fingerprint (digest)", <span className="code">{`${skill.digest.slice(0, 16)}…`}</span>],
        ]}
      />
      {skill.problems.length > 0 && (
        <div role="note">
          <p className="warning-text">What its checks found:</p>
          <ul className="brief-list">
            {skill.problems.map((problem, i) => (
              <li key={i}>{problem}</li>
            ))}
          </ul>
        </div>
      )}
      <p className="small muted">A skill requests tools; it grants nothing. Each call is still decided by your rules and the policy.</p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </DelegoCard>
  );
}

export function SkillsList() {
  const listing = usePolled<{ skills: SkillView[] }>("skill_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const importSkill = () => {
    setBusy(true);
    setOutcome(null);
    call<{ skill: SkillView }>("skill_choose")
      .then((answer) => {
        const skill = answer.body.skill;
        setOutcome(
          skill.status === "VALIDATED"
            ? `Imported ${skill.skill_id ?? skill.name} ${skill.version ?? ""}: it passed its checks; enable it to use it.`
            : `Imported ${skill.name}, but it did not pass its checks; see what they found below.`,
        );
      })
      .catch((error: unknown) => setOutcome(`Not imported: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        listing.reload();
      });
  };
  return (
    <div className="stack">
      <div className="row">
        <button type="button" className="btn" onClick={importSkill} disabled={busy}>
          <Glyph icon={FolderOpen} />
          Import a skill from a folder…
        </button>
        <span className="small muted">You choose the folder in a Windows dialog.</span>
      </div>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {listing.problem && <p role="alert">{`The skills could not be read: ${listing.problem}`}</p>}
      {listing.value?.skills.map((skill) => (
        <SkillCard key={skill.digest} skill={skill} onChanged={listing.reload} />
      ))}
    </div>
  );
}
