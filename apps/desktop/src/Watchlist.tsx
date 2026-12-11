import { Bot, FileText, ListTodo, PinOff } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { agentById, agentState } from "./presets";
import { call, type RunSummary, type WatchedItem } from "./core";
import { usePolled } from "./poll";
import type { Place } from "./Shell";
import { Glyph } from "./ui";
import { describe, stateWords } from "./words";

// M3 T3.6b (ux.md §3): the watchlist. Any object can be pinned and stays visible in the rail
// with its live state, instead of a widget editor. Core stores it (watchlist.get, .set), a
// display preference that grants nothing; this window keeps only a copy of Core's answer.

let known: WatchedItem[] | null = null;
let problem: string | null = null;
const listeners = new Set<() => void>();

function publish(items: WatchedItem[] | null, error: string | null) {
  known = items;
  problem = error;
  for (const listener of listeners) {
    listener();
  }
}

function load() {
  call<{ items: WatchedItem[] }>("watchlist_get")
    .then((answer) => publish(answer.body.items, null))
    .catch((error: unknown) => publish(known, describe(error)));
}

const same = (a: WatchedItem, b: WatchedItem) => a.kind === b.kind && a.id === b.id;

export function useWatchlist() {
  const [, setVersion] = useState(0);
  useEffect(() => {
    const listener = () => setVersion((n) => n + 1);
    listeners.add(listener);
    if (known === null) {
      load();
    }
    return () => {
      listeners.delete(listener);
    };
  }, []);
  const toggle = useCallback((item: WatchedItem) => {
    const current = known ?? [];
    const next = current.some((other) => same(other, item)) ? current.filter((other) => !same(other, item)) : [...current, item];
    call<{ items: WatchedItem[] }>("watchlist_set", { items: next })
      .then((answer) => publish(answer.body.items, null))
      .catch((error: unknown) => publish(known, `Not pinned: ${describe(error)}`));
  }, []);
  return {
    items: known ?? [],
    problem,
    /** Core's list was never read: its first read failed. */
    unread: known === null && problem !== null,
    has: (item: WatchedItem) => (known ?? []).some((other) => same(other, item)),
    toggle,
  };
}

/** The rail's watchlist: each pinned object with its live state; Core is read every few seconds. */
export function WatchlistRail({ go }: { go: (place: Place) => void }) {
  const watch = useWatchlist();
  const listed = usePolled<{ runs: RunSummary[] }>("run_list");
  const runs = listed.value?.runs ?? [];
  // A first read that found no Core (a data folder with no workspace yet, M7 T7.4) is made again
  // once Core answers the poll, after a new workspace or a restore; until M7 T7.15 the rail kept
  // saying Core was not reachable until the window was started again.
  const answered = listed.value;
  useEffect(() => {
    if (watch.unread && answered !== null) {
      load();
    }
  }, [watch.unread, answered]);
  return (
    <section className="watchlist" aria-labelledby="watch-title">
      <p id="watch-title" className="nav-label">
        Watchlist
      </p>
      {watch.problem && <p className="small">{watch.problem}</p>}
      {watch.items.length === 0 && <p className="small muted watch-empty">Pin a task or an agent to keep it here.</p>}
      <ul className="watch-items">
        {watch.items.map((item) => {
          let label = `${item.kind} ${item.id}`;
          let state = "";
          let open: Place | null = null;
          let icon = FileText;
          if (item.kind === "run") {
            const run = runs.find((r) => r.run_id === item.id);
            label = run ? run.goal : `Task ${item.id.slice(0, 8)}…`;
            state = run ? stateWords(run.status, run.waiting_reason).words : "not among the listed tasks";
            open = { name: "run", runId: item.id };
            icon = ListTodo;
          } else if (item.kind === "agent") {
            const agent = agentById(item.id);
            label = agent ? agent.name : item.id;
            state = agent ? agentState(agent, runs).words : "unknown agent";
            open = { name: "agent", agentId: item.id };
            icon = Bot;
          }
          return (
            <li key={`${item.kind}:${item.id}`} className="watch-item">
              <button type="button" className="watch-open" onClick={() => open && go(open)} disabled={!open}>
                <Glyph icon={icon} size={15} />
                <span className="grow">
                  <span className="watch-label">{label}</span>
                  {state && <span className="watch-state">{state}</span>}
                </span>
              </button>
              <button type="button" className="watch-unpin" onClick={() => watch.toggle(item)} aria-label={`Unpin ${label}`}>
                <Glyph icon={PinOff} size={13} />
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
