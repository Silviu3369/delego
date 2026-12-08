import { useState } from "react";
import { ArchiveRestore, Sparkles } from "lucide-react";
import { call, isRejection, type WorkspaceRestored, type WorkspaceState } from "./core";
import { Glyph, PageHead } from "./ui";
import { describe, localTime, plural, sizeText } from "./words";

// M7 T7.4 (architecture.md §11.4): the window's first start on a data folder with no workspace.
// No engine runs yet; the person starts a new workspace, or restores a backup into the empty
// folder. The backup's folder is chosen in the shell's Windows dialog, never typed here; the
// engine checks every file of it before it copies anything, and then starts as after a crash.

/** Said under "Restore from a backup…". */
export const RESTORE_NOTE =
  "Choose a backup's folder (named delego-backup-…). Delego checks every file of it against its manifest before it copies anything, and restores only into this empty data folder. The work it held goes on as after a restart. Keys and tokens are never in a backup: enter them again afterwards in Settings, Keys and tokens.";

/** What the window says once a backup was restored. */
export function restoredWords(restored: WorkspaceRestored): string {
  return `Restored the backup of ${localTime(restored.made_at_ms)}: ${plural(restored.files, "file", "files")}, ${sizeText(restored.bytes)}, ${plural(restored.streams, "history", "histories")} checked. The work it held goes on as after a restart. Enter the keys and tokens again in Settings, Keys and tokens.`;
}

/** Why a restore did not happen, in words. */
export function notRestoredWords(error: unknown): string {
  if (isRejection(error) && error.code === "not_chosen") {
    return "No backup was chosen; nothing was restored.";
  }
  return `Nothing was restored: ${describe(error)}`;
}

export function Welcome({ onStarted }: { onStarted: (restored: WorkspaceRestored | null) => void }) {
  const [busy, setBusy] = useState<null | "new" | "restore">(null);
  const [problem, setProblem] = useState<string | null>(null);
  const start = () => {
    setBusy("new");
    setProblem(null);
    call<WorkspaceState>("workspace_new")
      .then(() => onStarted(null))
      .catch((error: unknown) => setProblem(`The engine did not start: ${describe(error)}`))
      .finally(() => setBusy(null));
  };
  const restore = () => {
    setBusy("restore");
    setProblem(null);
    call<WorkspaceRestored>("restore_choose")
      .then((answer) => onStarted(answer.body))
      .catch((error: unknown) => setProblem(notRestoredWords(error)))
      .finally(() => setBusy(null));
  };
  return (
    <section className="page" aria-labelledby="welcome-title">
      <PageHead id="welcome-title" title="Welcome to Delego" lead="This data folder has no workspace yet." />
      <section className="card stack">
        <h3 className="block-title">Start a new workspace</h3>
        <p>Delego starts its engine and makes an empty workspace here. Then add a model provider in Connections and give your agents work.</p>
        <div className="row">
          <button type="button" className="btn btn-primary" onClick={start} disabled={busy !== null}>
            <Glyph icon={Sparkles} />
            {busy === "new" ? "Starting…" : "Start a new workspace"}
          </button>
        </div>
      </section>
      <section className="card stack">
        <h3 className="block-title">Restore from a backup</h3>
        <p className="small muted">{RESTORE_NOTE}</p>
        <div className="row">
          <button type="button" className="btn" onClick={restore} disabled={busy !== null}>
            <Glyph icon={ArchiveRestore} />
            {busy === "restore" ? "Restoring…" : "Restore from a backup…"}
          </button>
        </div>
      </section>
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}
