import { useState } from "react";
import { PackageCheck } from "lucide-react";
import { call, isRejection, type UpdateOutcome, type UpdateStarted, type UpdateState } from "./core";
import { usePolled } from "./poll";
import { Glyph } from "./ui";
import { describe, localTime } from "./words";

// M7 T7.8 (ADR-030, architecture.md §5.1): Settings → Engine says which version runs and how the
// last update ended, and installs an update from a file. The file is chosen in the Windows
// dialog, Delego checks it (signed with Delego's key, newer than the running version), and the
// Windows confirmation outside this window shows both versions; only that confirmation installs.
// Delego then makes a backup, closes, runs the installer and starts again by itself. The window
// never names a file (security.md §7).

/** Said beside "Install an update from a file…". */
export const UPDATE_NOTE =
  "Delego installs only a package signed with Delego's key and newer than this version. A backup is made first; work in progress pauses while Delego closes and continues after it starts again; approvals waiting for you stay waiting.";

/** How the last update ended, in words. */
export function lastUpdateWords(last: UpdateOutcome): string {
  const when = localTime(last.at_ms);
  const reason = last.reason ? `: ${last.reason}` : ".";
  switch (last.outcome) {
    case "INSTALLED":
      return `Updated from ${last.from_version} to ${last.to_version} (${when}).`;
    case "NOT_INSTALLED":
      return `The update to ${last.to_version} was not installed (${when})${reason}`;
    case "NOT_STARTED":
      return `The update to ${last.to_version} did not start (${when})${reason}`;
    case "RESTORED":
      // Independent review of T7.8: restored from a backup made during the update, the
      // workspace does not know how it ended; Core's reason says so.
      return `The update to ${last.to_version} (${when})${reason}`;
    default:
      return `The update to ${last.to_version} ended as ${last.outcome} (${when})${reason}`;
  }
}

/** What the window says once the person tried to install an update. */
export function installWords(outcome: { started: UpdateStarted } | { error: unknown }): string {
  if ("started" in outcome) {
    return `Installing Delego ${outcome.started.version}: Delego closes now and starts again by itself once it is installed.`;
  }
  const error = outcome.error;
  if (isRejection(error)) {
    switch (error.code) {
      case "not_chosen":
        return "No file was chosen; nothing was installed.";
      case "not_confirmed":
        return "Not installed: it was not confirmed in the Windows confirmation.";
      default:
        // Core's and the shell's reasons begin with what happened ("Not installed: …").
        return /^(not installed|no update was installed|nothing was installed)/i.test(error.message)
          ? error.message
          : `Not installed: ${error.message}`;
    }
  }
  return `Not installed: ${describe(error)}`;
}

export function UpdatesCard() {
  const state = usePolled<UpdateState>("update_get");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const install = () => {
    setBusy(true);
    setOutcome(null);
    call<UpdateStarted>("update_choose")
      .then((answer) => setOutcome(installWords({ started: answer.body })))
      .catch((error: unknown) => setOutcome(installWords({ error })))
      .finally(() => {
        setBusy(false);
        state.reload();
      });
  };
  const value = state.value;
  return (
    <section className="stack" aria-labelledby="updates-title">
      <h4 id="updates-title" className="block-title">
        Updates
      </h4>
      {value && <p>{`Delego ${value.running_version} is running.`}</p>}
      {value?.last && (
        <p className="small" role={value.last.outcome === "NOT_INSTALLED" || value.last.outcome === "NOT_STARTED" ? "alert" : undefined}>
          {lastUpdateWords(value.last)}
        </p>
      )}
      <div className="row">
        <button type="button" className="btn" onClick={install} disabled={busy}>
          <Glyph icon={PackageCheck} />
          Install an update from a file…
        </button>
      </div>
      <p className="small muted">{`It asks for a .delego-package file in a Windows dialog. ${UPDATE_NOTE}`}</p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {state.problem && <p role="alert">{`The version could not be read: ${state.problem}`}</p>}
    </section>
  );
}
