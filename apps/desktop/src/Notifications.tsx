import { useEffect, useState } from "react";
import { call, type NoticeOpen, type NotificationsState } from "./core";
import { usePolled } from "./poll";
import type { Place } from "./Shell";
import { describe } from "./words";

// M7 T7.12 (ux.md §4.9): Settings → Notifications. What a Windows notification does when an
// approval, a question or a plan's step starts waiting: pop up, quietly (the tray icon's count
// only) or off; whether closing this window leaves Delego in the tray; whether Windows starts it
// at sign-in. The shell keeps these itself (its settings file, the person's Run key) and builds
// every notification's words on its side, from Delego's own sentences and the names the person
// gave: a notification is outside this window and its rendering rules, so a model's text could
// pass for Delego's there.

const MODE_WORDS: Record<string, string> = {
  POPUP: "Pop up",
  QUIETLY: "Quietly: the tray icon's count only",
  OFF: "Off",
};

export const MODES = ["POPUP", "QUIETLY", "OFF"];

/** A notifications setting, in words. */
export function modeText(mode: string): string {
  return MODE_WORDS[mode] ?? mode;
}

/** What a notification says, and what it never says. */
export const WHAT_THEY_SAY =
  "A notification says what waits for you, an approval, a question or a plan's step, in Delego's own words, with only the names you gave: an account's, a tool server's, a plan's. Never what an agent wrote: open Delego to read that.";

/** What Quit in the tray icon's menu does (Silviu, 10 Dec 2026). */
export const QUIT_TEXT =
  "Quit, in the tray icon's menu, closes this window and the tray icon. The engine finishes its work, and routines still run.";

/** Why Windows showed no notification, in words. */
export function refusedText(reason: string): string {
  return `Windows did not show the last notification: ${reason}. Notifications need Delego installed from its installer, which puts it in the Start menu.`;
}

/** Said when turning on "Start with Windows" replaced another data folder's (M7 T7.12 review). */
export const REPLACED_TEXT =
  "Saved. Until now Windows started Delego on another data folder; from now on it starts Delego on this one.";

/** The place a clicked notification opens. */
export function noticePlace(open: NoticeOpen): Place {
  switch (open.place) {
    case "run":
      return { name: "run", runId: open.run_id };
    case "workflows":
      return { name: "workflows" };
    default:
      return { name: "permissions" };
  }
}

export function NotificationsCard() {
  const state = usePolled<NotificationsState>("notifications_get");
  const [latest, setLatest] = useState<NotificationsState | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  useEffect(() => {
    if (state.value) {
      setLatest(state.value);
    }
  }, [state.value]);
  const current = latest;
  const change = (next: Partial<{ notifications: string; close_to_tray: boolean; start_with_windows: boolean }>) => {
    if (!current) {
      return;
    }
    const wanted = {
      notifications: current.notifications,
      close_to_tray: current.close_to_tray,
      start_with_windows: current.start_with_windows ?? false,
      ...next,
    };
    setBusy(true);
    setOutcome(null);
    call<NotificationsState>("notifications_set", wanted)
      .then((answer) => {
        setLatest(answer.body);
        setOutcome(answer.body.replaced_another ? REPLACED_TEXT : "Saved.");
      })
      .catch((error: unknown) => setOutcome(`Not changed: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        state.reload();
      });
  };
  return (
    <section className="card stack" aria-labelledby="notifications-title">
      <h3 id="notifications-title" className="block-title">
        Notifications
      </h3>
      {state.problem && <p role="alert">{`Notifications could not be read: ${state.problem}`}</p>}
      {current && (
        <>
          <div className="small grant-pick" role="radiogroup" aria-label="When something waits for you">
            <span>When something waits for you:</span>
            {MODES.map((mode) => (
              <label key={mode}>
                <input
                  type="radio"
                  name="notifications-mode"
                  value={mode}
                  checked={current.notifications === mode}
                  disabled={busy}
                  onChange={() => change({ notifications: mode })}
                />{" "}
                {modeText(mode)}
              </label>
            ))}
          </div>
          <p className="small muted">{WHAT_THEY_SAY}</p>
          <label className="small">
            <input type="checkbox" checked={current.close_to_tray} disabled={busy} onChange={(event) => change({ close_to_tray: event.target.checked })} /> Keep
            Delego in the tray when this window is closed
          </label>
          <label className="small">
            <input
              type="checkbox"
              checked={current.start_with_windows === true}
              disabled={busy || current.start_with_windows === null}
              onChange={(event) => change({ start_with_windows: event.target.checked })}
            />{" "}
            Start Delego in the tray when Windows starts, so routines run after a restart
          </label>
          {current.start_with_windows === null && <p className="small warning">Whether Delego starts with Windows cannot be read now.</p>}
          <p className="small muted">{QUIT_TEXT}</p>
          <p className="small">{`In the tray now: ${current.tray}`}</p>
          {current.refused && (
            <p className="small warning" role="alert">
              {refusedText(current.refused)}
            </p>
          )}
        </>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}
