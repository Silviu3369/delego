import { FileCheck2 } from "lucide-react";
import { useState } from "react";
import { call, isRejection, type RunExported } from "./core";
import { DelegoCard } from "./ui";
import { describe } from "./words";

// M7 T7.10 (architecture.md §15.1, ux.md §4.3): "Export proof…" on a finished task's page. The
// shell asks for a folder in the Windows dialog and Core writes a new folder inside it: the
// task's events, the content still kept, its outputs and a manifest with the chain's head, which
// anyone can check with delego-verify.exe or by hand (docs/bundle.md). Before the person chooses
// the folder, the card says that the proof holds the task's content in clear, at its data class.
// The window sees the proof's folder by its own name only, as the shell gives it.

/** Said before the person chooses the folder. */
export function proofNote(dataClass: string | null | undefined): string {
  const holds = dataClass
    ? `It holds them in clear, at the task's data class ${dataClass}: anyone who can open that folder can read them.`
    : "It holds them in clear: anyone who can open that folder can read them.";
  return `Writes this task's record into a new folder inside a folder you choose in a Windows dialog: its events, the content still kept, its outputs and a manifest. ${holds} Delego never removes it. Anyone can check it with delego-verify.exe, installed beside Delego, without Delego.`;
}

function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** What was written, once Core checked the proof whole. */
export function exportedWords(exported: RunExported): string {
  const parts = exported.streams.map((stream) => {
    const whose = stream.stream === "PLAN" ? "its plan run" : "the task";
    const absent = [
      ...(stream.payloads_deleted > 0 ? [`${stream.payloads_deleted} deleted under retention`] : []),
      ...(stream.payloads_left_out > 0 ? [`${stream.payloads_left_out} other steps' notes left out`] : []),
    ];
    return `${whose}: ${count(stream.events, "event", "events")}, ${count(stream.payloads, "content kept", "contents kept")}${absent.length > 0 ? ` (${absent.join(", ")})` : ""}`;
  });
  return `Written as ${exported.folder} in the folder you chose, at data class ${exported.data_class}. ${cap(parts.join("; "))}; ${count(exported.artifacts, "output", "outputs")}. It verifies.`;
}

function cap(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function ProofCard({ runId, dataClass }: { runId: string; dataClass: string | null | undefined }) {
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<{ text: string; ok: boolean } | null>(null);
  const exportProof = () => {
    setBusy(true);
    setOutcome(null);
    call<RunExported>("run_export_choose", { run_id: runId })
      .then((answer) => setOutcome({ text: exportedWords(answer.body), ok: true }))
      .catch((error: unknown) =>
        setOutcome({
          text: isRejection(error) && error.code === "not_chosen" ? "No folder was chosen; no proof was written." : `No proof was written: ${describe(error)}`,
          ok: false,
        }),
      )
      .finally(() => setBusy(false));
  };
  return (
    <DelegoCard
      label="Proof"
      icon={FileCheck2}
      tone={outcome?.ok ? "ok" : "plain"}
      actions={
        <button type="button" className="btn" onClick={exportProof} disabled={busy}>
          Export proof…
        </button>
      }
    >
      <p className="small muted">{proofNote(dataClass)}</p>
      {outcome && (
        <p className="small" role={outcome.ok ? "status" : "alert"}>
          {outcome.text}
        </p>
      )}
    </DelegoCard>
  );
}
