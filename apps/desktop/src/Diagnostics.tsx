import { useCallback, useEffect, useState } from "react";
import { DatabaseZap, FileDown, RefreshCw } from "lucide-react";
import { call, isRejection, type DatabaseChecked, type DiagnosticsSaved, type DiagnosticsState, type ErrorKind } from "./core";
import { Facts, Glyph } from "./ui";
import { describe, localTime, plural, sizeText } from "./words";
import { ruleText } from "./Retention";
import { backupKindText } from "./Backups";

// M7 T7.11 (architecture.md §21): Settings → Engine → Diagnostics. What runs and since when, the
// database's schema and size with "Check the database" on request, stored files found missing or
// changed, backups and the last retention sweep, the logs' size, and the warnings and errors of
// the last 7 days by kind. "Save diagnostics…" writes all of it to one file through the Windows
// save dialog. Facts and error kinds only: never a log line, key, token, document, task content
// or folder path (security.md §7). Read when the card opens and on "Refresh", not every few
// seconds: reading the logs takes its time.

/** Said above the facts. */
export const DIAGNOSTICS_NOTE =
  "For whoever helps when something goes wrong. The file holds what this card shows and how many warnings and errors of each kind were logged in the last 7 days; never a log line, key, token, document, task content or folder path.";

/** The worker, in words. */
export function workerText(state: DiagnosticsState): string {
  const worker = state.worker;
  if (!worker.connected) {
    return worker.starts === 0 ? "The worker has not started." : "The worker is not connected; Delego starts it again.";
  }
  const since = worker.since_ms ? ` since ${localTime(worker.since_ms)}` : "";
  const version = worker.version ? `, version ${worker.version}` : "";
  const restarts = worker.starts > 1 ? ` It was started ${plural(worker.starts, "time", "times")} since the engine started.` : "";
  return `The worker runs${since}${version}.${restarts}`;
}

/** The database, in words. */
export function databaseText(state: DiagnosticsState): string {
  const database = state.database;
  const wal = database.wal_bytes > 0 ? `, and ${sizeText(database.wal_bytes)} not yet written into it` : "";
  const schema = database.schema_version === undefined ? "Its schema version could not be read" : `Schema version ${database.schema_version}`;
  return `${schema}, ${sizeText(database.bytes)}${wal}.`;
}

/** The last "Check the database", in words. */
export function checkText(checked: DatabaseChecked): string {
  if (checked.ok) {
    return `Checked ${localTime(checked.at_ms)}: no problem found.`;
  }
  return `Checked ${localTime(checked.at_ms)}: ${plural(checked.problems.length, "problem", "problems")} found. Restore the newest backup that verifies (Backups, above), or keep the diagnostics file for whoever helps.`;
}

/** The stored files, in words. */
export function contentStoreText(state: DiagnosticsState): string {
  const damaged = state.content_store.damaged;
  if (damaged.length === 0) {
    return `Every stored document and output was found when the engine started (${localTime(state.content_store.checked_at_ms)}).`;
  }
  return `${plural(damaged.length, "stored file is", "stored files are")} missing or changed since it was written. A task that needs one stops and says so; restoring a backup brings it back.`;
}

/** The backups and the last sweep, in words. */
export function backupsText(state: DiagnosticsState): string {
  const backups = state.backups;
  if (!backups) {
    return "The backups could not be read.";
  }
  const failed = backups.last_failure_at_ms ? ` The last daily backup failed at ${localTime(backups.last_failure_at_ms)}.` : "";
  if (backups.count === 0 || !backups.newest_at_ms) {
    return `No backup yet.${failed}`;
  }
  const checked = backups.newest_verified === undefined ? "not checked yet" : backups.newest_verified ? "it verifies" : "it does not verify";
  const kind = backups.newest_kind ? ` (${backupKindText(backups.newest_kind).toLowerCase()})` : "";
  return `${plural(backups.count, "backup", "backups")}; the newest made ${localTime(backups.newest_at_ms)}${kind}, ${checked}.${failed}`;
}

/** Retention, in words. */
export function retentionText(state: DiagnosticsState): string {
  const retention = state.retention;
  if (!retention) {
    return "Retention could not be read.";
  }
  const sweep = retention.last_sweep;
  const rule = retention.run_content === "NEVER" ? "A task's content is kept." : `A task's content is deleted ${ruleText(retention.run_content).toLowerCase()} after it ends.`;
  return sweep ? `${rule} Last checked ${localTime(sweep.at_ms)}.` : `${rule} Not checked yet.`;
}

/** The logs, in words. */
export function logsText(state: DiagnosticsState): string {
  const logs = state.logs;
  const kinds = logs.errors.length;
  const total = logs.errors.reduce((sum, kind) => sum + kind.count, 0);
  const counted =
    kinds === 0 ? "No warning or error in the last 7 days." : `${plural(total, "warning or error", "warnings and errors")} in the last 7 days, of ${plural(kinds, "kind", "kinds")}.`;
  const part = logs.whole ? "" : " Only the newest part of the logs was read.";
  return `${plural(logs.files, "file", "files")}, ${sizeText(logs.bytes)}, in the logs folder. ${counted}${part}`;
}

/** Who logged a kind of error, in words. */
export function roleText(role: string): string {
  return { core: "Engine", worker: "Worker", ctl: "Command line", restore: "Restore" }[role] ?? "Other";
}

/** What a kind of error is, in words: Delego's own message, or only where it came from. */
export function kindText(kind: ErrorKind): string {
  if (kind.message) {
    return kind.message;
  }
  return kind.source === "delego" ? "A message Delego does not list" : `From ${kind.source}`;
}

export function DiagnosticsCard() {
  const [state, setState] = useState<DiagnosticsState | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const load = useCallback(() => {
    call<DiagnosticsState>("diagnostics_get")
      .then((answer) => {
        setState(answer.body);
        setProblem(null);
      })
      .catch((error: unknown) => setProblem(describe(error)));
  }, []);
  useEffect(load, [load]);
  const check = () => {
    setBusy(true);
    setOutcome(null);
    call<DatabaseChecked>("database_check")
      .then(() => load())
      .catch((error: unknown) => setOutcome(`The database was not checked: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const save = () => {
    setBusy(true);
    setOutcome(null);
    call<DiagnosticsSaved>("diagnostics_save")
      .then((answer) => setOutcome(`Saved as ${answer.body.name}.`))
      .catch((error: unknown) =>
        setOutcome(isRejection(error) && error.code === "not_chosen" ? "No file was chosen; nothing was saved." : `Not saved: ${describe(error)}`),
      )
      .finally(() => setBusy(false));
  };
  const last = state?.database.last_check;
  const errors = state?.logs.errors ?? [];
  return (
    <section className="stack" aria-labelledby="diagnostics-title">
      <h4 id="diagnostics-title" className="block-title">
        Diagnostics
      </h4>
      <p className="small muted">{DIAGNOSTICS_NOTE}</p>
      {problem && <p role="alert">{`The diagnostics could not be read: ${problem}`}</p>}
      {state && (
        <Facts
          rows={[
            ["Engine", `Version ${state.core.version}, running since ${localTime(state.core.started_at_ms)}.`],
            ["Worker", workerText(state)],
            [
              "Database",
              <>
                {databaseText(state)}
                {last && (
                  <span className="block" role={last.ok ? undefined : "alert"}>
                    {checkText(last)}
                  </span>
                )}
              </>,
            ],
            ["Stored files", contentStoreText(state)],
            ["Backups", backupsText(state)],
            ["Retention", retentionText(state)],
            ["Logs", logsText(state)],
          ]}
        />
      )}
      {errors.length > 0 && (
        <table className="tbl" aria-label="Warnings and errors in the last 7 days">
          <thead>
            <tr>
              <th scope="col">What</th>
              <th scope="col">Where</th>
              <th scope="col">How many</th>
              <th scope="col">Last</th>
            </tr>
          </thead>
          <tbody>
            {errors.slice(0, 10).map((kind) => (
              <tr key={`${kind.role}|${kind.level}|${kind.source}|${kind.message ?? ""}`}>
                <td>
                  {kindText(kind)}
                  <span className="small muted block">{kind.level === "ERROR" ? "Error" : "Warning"}</span>
                </td>
                <td>{roleText(kind.role)}</td>
                <td>{kind.count}</td>
                <td>{localTime(kind.last_at_ms)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="row">
        <button type="button" className="btn" onClick={check} disabled={busy}>
          <Glyph icon={DatabaseZap} />
          Check the database
        </button>
        <button type="button" className="btn" onClick={save} disabled={busy}>
          <Glyph icon={FileDown} />
          Save diagnostics…
        </button>
        <button type="button" className="btn" onClick={load} disabled={busy}>
          <Glyph icon={RefreshCw} />
          Refresh
        </button>
      </div>
      <p className="small muted">"Check the database" reads all of it, which can take a while on a large one; your work goes on meanwhile.</p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}
