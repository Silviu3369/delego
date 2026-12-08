import { useState } from "react";
import { DatabaseBackup, FolderOutput, ShieldCheck } from "lucide-react";
import { call, isRejection, type BackupListing, type BackupVerified, type BackupView } from "./core";
import { usePolled } from "./poll";
import { Glyph, Pill, type Tone } from "./ui";
import { describe, localTime, plural, sizeText } from "./words";

// M7 T7.3 (architecture.md §11.4): Settings → Engine shows the backups: when each was made,
// where, its size, and whether it verified against its manifest. "Back up now" makes one in
// Delego's data folder; "Back up to…" in a folder the person chooses in the Windows dialog,
// which holds the documents in clear. The window names a backup by its id and its folder by its
// own name; it never names a path (security.md §7).

const KIND_WORDS: Record<string, string> = {
  DAILY: "Daily",
  REQUESTED: "You asked for it",
  BEFORE_UPDATE: "Before an update",
  BEFORE_MIGRATION: "Before a migration",
};

/** Why a backup was made, in words. */
export function backupKindText(kind: string): string {
  return KIND_WORDS[kind] ?? kind;
}

/** Where a backup is, in words. M7 T7.4: after a restore, the backups made in the old data folder
 * are outside this one too. */
export function backupWhere(backup: BackupView): string {
  return backup.in_data_folder ? "In Delego's data folder" : "Outside Delego's data folder";
}

/** Whether a backup verified when it was last checked, in words and a tone. */
export function backupCheck(backup: BackupView): { words: string; tone: Tone } {
  if (backup.problems === undefined || backup.checked_at_ms === undefined) {
    return { words: "Not checked yet", tone: "plain" };
  }
  const when = localTime(backup.checked_at_ms);
  if (backup.problems.length === 0) {
    return { words: `Verifies (checked ${when})`, tone: "ok" };
  }
  return { words: `Does not verify (checked ${when}): ${backup.problems.join("; ")}`, tone: "bad" };
}

/** What the window says once a backup was made. */
export function madeWords(backup: BackupView): string {
  const where = backup.in_data_folder ? "in Delego's data folder" : "in the folder you chose";
  const check = backup.problems && backup.problems.length > 0 ? `It does not verify: ${backup.problems.join("; ")}.` : "It verifies.";
  return `Backed up ${where} as ${backup.folder}: ${plural(backup.files, "file", "files")}, ${sizeText(backup.bytes)}. ${check}`;
}

/** What the window says once a backup was checked. */
export function verifiedWords(verified: BackupVerified): string {
  return verified.ok
    ? `It verifies: ${plural(verified.files, "file", "files")}, ${sizeText(verified.bytes)}, as its manifest lists them.`
    : `It does not verify: ${verified.problems.join("; ")}.`;
}

/** Said beside "Back up to…" (T7.3: the window says it). */
export const CLEAR_TEXT_NOTE =
  "A backup outside Delego's data folder holds your documents and outputs in clear: anyone who can open that folder can read them. Delego never removes it.";

/** Said above the backups. */
export const BACKUPS_NOTE =
  "Every day Delego backs up its database and the documents and outputs it refers to, and keeps the last 7 in its data folder. Keys and tokens are never in a backup: after a restore you enter them again.";

export function BackupsCard() {
  const listing = usePolled<BackupListing>("backup_list");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const finish = () => {
    setBusy(false);
    listing.reload();
  };
  const make = (command: "backup_now" | "backup_choose") => {
    setBusy(true);
    setOutcome(null);
    call<{ backup: BackupView }>(command)
      .then((answer) => setOutcome(madeWords(answer.body.backup)))
      .catch((error: unknown) =>
        setOutcome(isRejection(error) && error.code === "not_chosen" ? "No folder was chosen; no backup was made." : `No backup was made: ${describe(error)}`),
      )
      .finally(finish);
  };
  const verify = (backup: BackupView) => {
    setBusy(true);
    setOutcome(null);
    call<BackupVerified>("backup_verify", { backup_id: backup.backup_id })
      .then((answer) => setOutcome(`The backup of ${localTime(backup.made_at_ms)}: ${verifiedWords(answer.body)}`))
      .catch((error: unknown) => setOutcome(`Not checked: ${describe(error)}`))
      .finally(finish);
  };
  const backups = listing.value?.backups ?? [];
  const failure = listing.value?.last_failure;
  return (
    <section className="stack" aria-labelledby="backups-title">
      <h4 id="backups-title" className="block-title">
        Backups
      </h4>
      <p className="small muted">{BACKUPS_NOTE}</p>
      {failure && (
        <p role="alert">{`The last daily backup failed at ${localTime(failure.at_ms)}: ${failure.reason}. Delego tries again within the hour.`}</p>
      )}
      <div className="row">
        <button type="button" className="btn btn-primary" onClick={() => make("backup_now")} disabled={busy}>
          <Glyph icon={DatabaseBackup} />
          Back up now
        </button>
        <button type="button" className="btn" onClick={() => make("backup_choose")} disabled={busy}>
          <Glyph icon={FolderOutput} />
          Back up to…
        </button>
      </div>
      <p className="small muted">{`"Back up to…" asks for a folder in a Windows dialog. ${CLEAR_TEXT_NOTE}`}</p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {listing.problem && <p role="alert">{`The backups could not be read: ${listing.problem}`}</p>}
      {listing.value && backups.length === 0 && <p className="muted">No backup yet.</p>}
      {backups.length > 0 && (
        <table className="tbl">
          <thead>
            <tr>
              <th scope="col">Made</th>
              <th scope="col">Where</th>
              <th scope="col">Size</th>
              <th scope="col">Checked</th>
              <th scope="col">Check again</th>
            </tr>
          </thead>
          <tbody>
            {backups.map((backup) => {
              const check = backupCheck(backup);
              return (
                <tr key={backup.backup_id}>
                  <td>
                    {localTime(backup.made_at_ms)}
                    <span className="small muted block">{backupKindText(backup.kind)}</span>
                  </td>
                  <td>
                    {backupWhere(backup)}
                    <span className="small muted block">{backup.folder}</span>
                  </td>
                  <td>
                    {sizeText(backup.bytes)}
                    <span className="small muted block">{plural(backup.files, "file", "files")}</span>
                  </td>
                  <td>
                    <Pill tone={check.tone}>{check.words}</Pill>
                  </td>
                  <td>
                    <button
                      type="button"
                      className="btn btn-quiet"
                      onClick={() => verify(backup)}
                      disabled={busy}
                      aria-label={`Verify the backup of ${localTime(backup.made_at_ms)}`}
                    >
                      <Glyph icon={ShieldCheck} />
                      Verify
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}
