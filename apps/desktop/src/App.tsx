import { useCallback, useEffect, useState } from "react";
import { AgentPage, AgentsPlace } from "./Agents";
import { Permissions } from "./Approvals";
import { BackupsCard } from "./Backups";
import { AssignWork } from "./Assign";
import { call, type ApprovalView, type HealthStatus, type NoticeOpened, type WorkspaceRestored, type WorkspaceState } from "./core";
import { ConnectionsPlace } from "./Connections";
import { Home } from "./Home";
import { KeysCard } from "./Keys";
import { LibraryPlace } from "./Library";
import { LaterPlace } from "./Later";
import { RunView } from "./RunView";
import { Palette, Rail, placeLabel, type Place } from "./Shell";
import { PageHead } from "./ui";
import { WorkBoard } from "./Work";
import { WorkflowsPlace } from "./Workflows";
import { UpdatesCard } from "./Updates";
import { RetentionCard } from "./Retention";
import { DiagnosticsCard } from "./Diagnostics";
import { NotificationsCard, noticePlace } from "./Notifications";
import { Welcome, restoredWords } from "./Welcome";
import { describe } from "./words";
import "./App.css";

// M3: the window asks the shell for Core's health first (T3.2); the shell starts Core when it
// is not running, so the first answer can take a few seconds. Then the places of ux.md §3
// (T3.6a, T3.6b): the rail with the watchlist, the Control room, Work, Assign work, a task's
// page with its conversation, the agents, Permissions, and the places later tasks build.
// Nothing is kept between openings: every place reads Core. M7 T7.4: on a data folder with no
// workspace the window starts on Welcome, with no engine running, until the person starts a new
// workspace or restores a backup.
type Engine =
  | { state: "checking" }
  | { state: "welcome" }
  | { state: "connected"; version: string }
  | { state: "unreachable"; reason: string };

const WAITING_REFRESH_MS = 5000;

/** How many approvals wait for the person, for the rail's badge. */
function useWaiting(active: boolean): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!active) {
      return;
    }
    let live = true;
    const load = () =>
      call<{ approvals: ApprovalView[] }>("approval_list")
        .then((answer) => live && setCount(answer.body.approvals.length))
        .catch(() => {
          // The Control room and Permissions say why when the approvals cannot be read.
        });
    load();
    const timer = window.setInterval(load, WAITING_REFRESH_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [active]);
  return count;
}

/** M7 T7.12: a clicked Windows notification opens the window where it says. The shell answers
 * `notice_opened` when a notification is clicked; the first call, without `after`, only learns
 * how many clicks there were. */
function useNoticeOpened(active: boolean, go: (place: Place) => void) {
  useEffect(() => {
    if (!active) {
      return;
    }
    let live = true;
    let after: number | null = null;
    const next = () => {
      call<NoticeOpened>("notice_opened", { after })
        .then((answer) => {
          if (!live) {
            return;
          }
          if (after !== null && answer.body.open) {
            go(noticePlace(answer.body.open));
          }
          after = answer.body.count;
          next();
        })
        .catch(() => {
          if (live) {
            window.setTimeout(next, WAITING_REFRESH_MS);
          }
        });
    };
    next();
    return () => {
      live = false;
    };
  }, [active, go]);
}

function SettingsPlace({ version }: { version: string }) {
  return (
    <section className="page" aria-labelledby="settings-title">
      <PageHead id="settings-title" title="Settings" />
      <section className="card">
        <h3 className="block-title">Appearance</h3>
        <p>Light or dark, following Windows.</p>
      </section>
      <KeysCard />
      <section className="card">
        <h3 className="block-title">Engine</h3>
        <p>{`Delego engine ${version}. Closing this window does not stop any work; the engine keeps running.`}</p>
        <BackupsCard />
        <RetentionCard />
        <UpdatesCard />
        <DiagnosticsCard />
      </section>
      <section className="card">
        <h3 className="block-title">Watchlist</h3>
        <p>Pin a task or an agent from its page; the engine keeps the list, so it is there the next time you open Delego.</p>
      </section>
      <NotificationsCard />
    </section>
  );
}

function App() {
  const [engine, setEngine] = useState<Engine>({ state: "checking" });
  const [trail, setTrail] = useState<Place[]>([{ name: "control" }]);
  const [searching, setSearching] = useState(false);
  const place = trail[trail.length - 1];
  // A place opens at its top, wherever the previous one was scrolled to.
  useEffect(() => {
    document.querySelector(".main")?.scrollTo(0, 0);
  }, [place]);
  const previous = trail.length > 1 ? trail[trail.length - 2] : null;
  const connected = engine.state === "connected";
  const waiting = useWaiting(connected);

  const [restored, setRestored] = useState<WorkspaceRestored | null>(null);
  const check = useCallback(() => {
    setEngine({ state: "checking" });
    call<WorkspaceState>("workspace_get")
      .then((answer) => {
        if (answer.body.new) {
          setEngine({ state: "welcome" });
          return;
        }
        return call<HealthStatus>("health").then((health) => setEngine({ state: "connected", version: health.body.version }));
      })
      .catch((error: unknown) => setEngine({ state: "unreachable", reason: describe(error) }));
  }, []);

  useEffect(check, [check]);

  const started = (restoredNow: WorkspaceRestored | null) => {
    setRestored(restoredNow);
    check();
  };

  /** A place from the rail starts a new trail; one opened from a page goes on top of it. */
  const go = useCallback((next: Place) => setTrail([next]), []);
  useNoticeOpened(connected, go);
  const open = useCallback((next: Place) => setTrail((known) => [...known.slice(-9), next]), []);
  const back = useCallback(() => setTrail((known) => (known.length > 1 ? known.slice(0, -1) : [{ name: "control" }])), []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const key = event.key.toLowerCase();
      if ((event.ctrlKey || event.metaKey) && key === "k") {
        event.preventDefault();
        setSearching((now) => !now);
      } else if ((event.ctrlKey || event.metaKey) && key === "n") {
        event.preventDefault();
        open({ name: "assign" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open]);

  const openRun = (runId: string) => open({ name: "run", runId });
  const openAgent = (agentId: string) => open({ name: "agent", agentId });
  const assign = (agentId?: string, goal?: string) => open({ name: "assign", agentId, goal });
  const backLabel = previous ? `Back to ${placeLabel(previous)}` : "Back to the Control room";

  const engineLine =
    engine.state === "checking"
      ? "Connecting to the engine…"
      : engine.state === "welcome"
        ? "No workspace yet: the engine is not started"
        : engine.state === "connected"
        ? `Engine connected, version ${engine.version}`
        : `Engine not connected: ${engine.reason}`;

  return (
    <div className="app">
      <Rail place={place} go={go} engineLine={engineLine} waiting={waiting} onSearch={() => setSearching(true)} />
      <main className="main">
        {engine.state === "checking" && <p className="muted page">Connecting to the engine…</p>}
        {engine.state === "welcome" && <Welcome onStarted={started} />}
        {connected && restored && (
          <section className="page restored-note" aria-label="Restored from a backup">
            <p role="status">{restoredWords(restored)}</p>
            <div className="row">
              <button type="button" className="btn" onClick={() => open({ name: "settings" })}>
                Open Keys and tokens
              </button>
              <button type="button" className="btn btn-quiet" onClick={() => setRestored(null)}>
                Dismiss
              </button>
            </div>
          </section>
        )}
        {engine.state === "unreachable" && (
          <section className="page" aria-label="Engine not connected">
            <p role="alert">{`Engine not connected: ${engine.reason}`}</p>
            <button type="button" className="btn" onClick={check}>
              Try again
            </button>
          </section>
        )}
        {connected && (
          <>
            {place.name === "control" && (
              <Home
                version={engine.version}
                onOpenRun={openRun}
                onOpenAgent={openAgent}
                onAssign={assign}
                onOpenPermissions={() => open({ name: "permissions" })}
                onOpenToolServers={() => open({ name: "connections", tab: "servers" })}
                onOpenWorkflows={() => open({ name: "workflows" })}
                onOpenSettings={() => open({ name: "settings" })}
              />
            )}
            {place.name === "work" && <WorkBoard onOpenRun={openRun} onAssign={() => assign()} />}
            {place.name === "assign" && (
              <AssignWork
                key={`${place.agentId ?? ""}-${place.goal ?? ""}`}
                agentId={place.agentId}
                goal={place.goal}
                onOpenRun={(runId) => setTrail((known) => [...known.slice(0, -1), { name: "run", runId }])}
                onBack={back}
              />
            )}
            {place.name === "run" && <RunView key={place.runId} runId={place.runId} onBack={back} backLabel={backLabel} onOpenRun={openRun} />}
            {place.name === "agents" && <AgentsPlace onOpenAgent={openAgent} onAssign={(agentId) => assign(agentId)} onOpenRun={openRun} />}
            {place.name === "agent" && (
              <AgentPage key={place.agentId} agentId={place.agentId} onBack={back} onOpenRun={openRun} onTalk={(agentId, message) => assign(agentId, message)} />
            )}
            {place.name === "permissions" && <Permissions onOpenRun={openRun} />}
            {place.name === "settings" && <SettingsPlace version={engine.version} />}
            {place.name === "connections" && <ConnectionsPlace key={place.tab ?? "models"} initial={place.tab} />}
            {place.name === "library" && <LibraryPlace onOpenRun={openRun} />}
            {place.name === "workflows" && <WorkflowsPlace onOpenRun={openRun} onAssign={(agentId) => assign(agentId)} />}
            {place.name === "activity" && <LaterPlace name={place.name} />}
          </>
        )}
      </main>
      {searching && connected && <Palette go={open} onClose={() => setSearching(false)} />}
    </div>
  );
}

export default App;
