import {
  Bot,
  Cable,
  Gauge,
  Library,
  OctagonPause,
  Plus,
  ScrollText,
  Search,
  Settings,
  ShieldCheck,
  SquareKanban,
  Workflow,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { AGENTS, useYourAgents } from "./presets";
import { call, type RunSummary } from "./core";
import { Glyph } from "./ui";
import { WatchlistRail } from "./Watchlist";
import { TERMINAL, describe } from "./words";

// M3 T3.6a (ADR-032, ux.md §3): the rail. Operate, Build, Knowledge, Govern; search and
// commands; stop all work; settings; the engine. Places that later tasks build are listed with
// the task that builds them, never filled with invented data.

export type Place =
  | { name: "control" }
  | { name: "work" }
  | { name: "workflows" }
  | { name: "agents" }
  | { name: "connections"; tab?: "models" | "tools" | "servers" | "accounts" }
  | { name: "library" }
  | { name: "permissions" }
  | { name: "activity" }
  | { name: "settings" }
  | { name: "run"; runId: string }
  | { name: "agent"; agentId: string }
  | { name: "assign"; agentId?: string; goal?: string };

type NavItem = { place: Place["name"]; label: string; icon: LucideIcon };

export const NAV: { group: string; items: NavItem[] }[] = [
  {
    group: "Operate",
    items: [
      { place: "control", label: "Control room", icon: Gauge },
      { place: "work", label: "Work", icon: SquareKanban },
      { place: "workflows", label: "Workflows", icon: Workflow },
    ],
  },
  {
    group: "Build",
    items: [
      { place: "agents", label: "Agents", icon: Bot },
      { place: "connections", label: "Connections", icon: Cable },
    ],
  },
  { group: "Knowledge", items: [{ place: "library", label: "Library", icon: Library }] },
  {
    group: "Govern",
    items: [
      { place: "permissions", label: "Permissions", icon: ShieldCheck },
      { place: "activity", label: "Activity", icon: ScrollText },
    ],
  },
];

const LABELS: Record<Place["name"], string> = {
  control: "Control room",
  work: "Work",
  workflows: "Workflows",
  agents: "Agents",
  connections: "Connections",
  library: "Library",
  permissions: "Permissions",
  activity: "Activity",
  settings: "Settings",
  run: "Task",
  agent: "Agent",
  assign: "Assign work",
};

export function placeLabel(place: Place): string {
  return LABELS[place.name];
}

/** Which rail entry a place belongs to (a task belongs to Work, an agent to Agents). */
function railOf(place: Place): Place["name"] {
  if (place.name === "run" || place.name === "assign") {
    return "work";
  }
  return place.name === "agent" ? "agents" : place.name;
}

export function Rail({
  place,
  go,
  engineLine,
  waiting,
  onSearch,
}: {
  place: Place;
  go: (place: Place) => void;
  engineLine: string;
  waiting: number;
  onSearch: () => void;
}) {
  const current = railOf(place);
  return (
    <aside className="rail" aria-label="Places">
      <div className="rail-top">
        <h1 className="brand">
          <span className="brand-mark" aria-hidden="true" />
          Delego
        </h1>
        <p className="ws">Personal workspace</p>
        <button type="button" className="assign" onClick={() => go({ name: "assign" })} aria-keyshortcuts="Control+N">
          <Glyph icon={Plus} />
          Assign work
          <kbd>Ctrl N</kbd>
        </button>
        <button type="button" className="search" onClick={onSearch} aria-keyshortcuts="Control+K" aria-label="Search and commands">
          <Glyph icon={Search} size={15} />
          <span>Search</span>
          <kbd>Ctrl K</kbd>
        </button>
      </div>
      <nav className="rail-nav" aria-label="Main">
        {NAV.map(({ group, items }) => (
          <div key={group} className="nav-group">
            <p className="nav-label">{group}</p>
            {items.map((item) => (
              <button
                key={item.place}
                type="button"
                className="nav"
                aria-current={current === item.place ? "page" : undefined}
                onClick={() => go({ name: item.place } as Place)}
              >
                <Glyph icon={item.icon} size={17} />
                <span>{item.label}</span>
                {item.place === "permissions" && waiting > 0 && (
                  <span className="badge" aria-label={`${waiting} waiting for your answer`}>
                    {waiting}
                  </span>
                )}
              </button>
            ))}
          </div>
        ))}
      </nav>
      <WatchlistRail go={go} />
      <div className="rail-foot">
        <StopAll />
        <button
          type="button"
          className="nav"
          aria-current={place.name === "settings" ? "page" : undefined}
          onClick={() => go({ name: "settings" })}
        >
          <Glyph icon={Settings} size={17} />
          <span>Settings</span>
        </button>
        <p className="engine-line" role="status" aria-live="polite">
          {engineLine}
        </p>
      </div>
    </aside>
  );
}

/**
 * The global stop (ux.md §2.7): every live run is cancelled through `run.cancel`, the same command
 * as a single run's Cancel; nothing new in Core. Each run stops before its next step.
 */
function StopAll() {
  const [open, setOpen] = useState(false);
  const [live, setLive] = useState<RunSummary[]>([]);
  const [outcome, setOutcome] = useState<string | null>(null);

  const ask = () => {
    setOutcome(null);
    call<{ runs: RunSummary[] }>("run_list")
      .then((answer) => {
        setLive(answer.body.runs.filter((run) => !TERMINAL.includes(run.status) && !run.cancel_requested));
        setOpen(true);
      })
      .catch((error: unknown) => setOutcome(`Could not read the runs: ${describe(error)}`));
  };

  const stop = () => {
    Promise.allSettled(live.map((run) => call("run_cancel", { run_id: run.run_id }))).then((results) => {
      const failed = results.filter((r) => r.status === "rejected").length;
      setOutcome(
        failed === 0
          ? `Cancel requested for ${live.length} ${live.length === 1 ? "run" : "runs"}.`
          : `Cancel requested for ${live.length - failed}; ${failed} could not be cancelled.`,
      );
      setOpen(false);
    });
  };

  return (
    <div className="stop-all">
      <button type="button" className="nav stop" onClick={ask} aria-expanded={open}>
        <Glyph icon={OctagonPause} size={17} />
        <span>Stop all work</span>
      </button>
      {open && (
        <div className="popover" role="dialog" aria-label="Stop all work">
          {live.length === 0 ? (
            <p>Nothing is running.</p>
          ) : (
            <p>{`Stop ${live.length} ${live.length === 1 ? "run" : "runs"} now? Each stops before its next step; nothing already done is undone.`}</p>
          )}
          <div className="row">
            <button type="button" className="btn" onClick={() => setOpen(false)}>
              {live.length === 0 ? "Close" : "Keep working"}
            </button>
            {live.length > 0 && (
              <button type="button" className="btn btn-stop" onClick={stop}>
                Stop all
              </button>
            )}
          </div>
        </div>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </div>
  );
}

type Command = { label: string; hint: string; run: () => void };

/** Search and commands (Ctrl K): every place and the recent runs. */
export function Palette({ go, onClose }: { go: (place: Place) => void; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [runs, setRuns] = useState<RunSummary[]>([]);
  const yours = useYourAgents().agents;
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    call<{ runs: RunSummary[] }>("run_list")
      .then((answer) => setRuns(answer.body.runs))
      .catch(() => setRuns([]));
  }, []);

  const commands = useMemo(() => {
    const all: Command[] = [
      ...NAV.flatMap(({ group, items }) =>
        items.map((item) => ({ label: `Go to ${item.label}`, hint: group, run: () => go({ name: item.place } as Place) })),
      ),
      { label: "Go to Settings", hint: "Settings", run: () => go({ name: "settings" }) },
      ...[...AGENTS.filter((agent) => !agent.planned), ...yours].flatMap((agent) => [
        { label: `Assign work to ${agent.name}`, hint: "Assign work", run: () => go({ name: "assign", agentId: agent.id }) },
        { label: `Open ${agent.name}`, hint: "Agent", run: () => go({ name: "agent", agentId: agent.id }) },
      ]),
      ...runs.map((run) => ({ label: run.goal, hint: `Task ${run.run_id}`, run: () => go({ name: "run", runId: run.run_id }) })),
    ];
    const words = query.trim().toLowerCase();
    return words ? all.filter((c) => `${c.label} ${c.hint}`.toLowerCase().includes(words)) : all;
  }, [query, runs, go, yours]);

  const pick = (command: Command | undefined) => {
    if (command) {
      onClose();
      command.run();
    }
  };

  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="palette" role="dialog" aria-modal="true" aria-label="Search and commands">
        <input
          ref={input}
          value={query}
          placeholder="Go to a place, a task or an agent; assign work"
          aria-label="Search and commands"
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setIndex((i) => Math.min(commands.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setIndex((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter") {
              pick(commands[index]);
            } else if (e.key === "Escape") {
              onClose();
            }
          }}
        />
        <ul role="listbox" aria-label="Results">
          {commands.slice(0, 12).map((command, n) => (
            <li key={`${command.label}-${command.hint}`} role="option" aria-selected={n === index}>
              <button type="button" onClick={() => pick(command)} onMouseEnter={() => setIndex(n)}>
                <span className="palette-label">{command.label}</span>
                <span className="palette-hint">{command.hint}</span>
              </button>
            </li>
          ))}
          {commands.length === 0 && <li className="muted">Nothing matches.</li>}
        </ul>
      </div>
    </div>
  );
}
