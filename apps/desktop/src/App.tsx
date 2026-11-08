import { useCallback, useEffect, useState } from "react";
import { call, type ApprovalView, type HealthStatus } from "./core";
import { Permissions } from "./Approvals";
import { Home } from "./Home";
import { LaterPlace } from "./Later";
import { RunView } from "./RunView";
import { Palette, Rail, type Place } from "./Shell";
import { PageHead, Planned } from "./ui";
import { describe } from "./words";
import "./App.css";

// M3: the window asks the shell for Core's health first (T3.2); the shell starts Core when it
// is not running, so the first answer can take a few seconds. Then the places of ux.md §3
// (T3.6a): the rail, the Control room, a run's page, Permissions, and the places later tasks
// build. Nothing is kept between openings: every place reads Core.
type Engine =
  | { state: "checking" }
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

function SettingsPlace({ version }: { version: string }) {
  return (
    <section className="page" aria-labelledby="settings-title">
      <PageHead id="settings-title" title="Settings" />
      <section className="card">
        <h3 className="block-title">Appearance</h3>
        <p>Light or dark, following Windows.</p>
      </section>
      <section className="card">
        <h3 className="block-title">Engine</h3>
        <p>{`Delego engine ${version}. Closing this window does not stop any work; the engine keeps running.`}</p>
      </section>
      <section className="card">
        <h3 className="block-title">Notifications and the watchlist</h3>
        <p>
          Windows notifications and pinned objects get their settings when they are built. <Planned when="T3.6b" />
        </p>
      </section>
    </section>
  );
}

function App() {
  const [engine, setEngine] = useState<Engine>({ state: "checking" });
  const [place, setPlace] = useState<Place>({ name: "control" });
  const [searching, setSearching] = useState(false);
  const connected = engine.state === "connected";
  const waiting = useWaiting(connected);

  const check = useCallback(() => {
    setEngine({ state: "checking" });
    call<HealthStatus>("health")
      .then((answer) => setEngine({ state: "connected", version: answer.body.version }))
      .catch((error: unknown) => setEngine({ state: "unreachable", reason: describe(error) }));
  }, []);

  useEffect(check, [check]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setSearching((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const go = useCallback((next: Place) => setPlace(next), []);
  const openRun = (runId: string) => setPlace({ name: "run", runId });

  const engineLine =
    engine.state === "checking"
      ? "Connecting to the engine…"
      : engine.state === "connected"
        ? `Engine connected, version ${engine.version}`
        : `Engine not connected: ${engine.reason}`;

  return (
    <div className="app">
      <Rail place={place} go={go} engineLine={engineLine} waiting={waiting} onSearch={() => setSearching(true)} />
      <main className="main">
        {engine.state === "checking" && <p className="muted page">Connecting to the engine…</p>}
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
              <Home version={engine.version} onOpenRun={openRun} onOpenPermissions={() => go({ name: "permissions" })} />
            )}
            {place.name === "run" && <RunView key={place.runId} runId={place.runId} onBack={() => go({ name: "control" })} />}
            {place.name === "permissions" && <Permissions onOpenRun={openRun} />}
            {place.name === "settings" && <SettingsPlace version={engine.version} />}
            {["work", "workflows", "agents", "connections", "library", "activity"].includes(place.name) && <LaterPlace name={place.name} />}
          </>
        )}
      </main>
      {searching && connected && <Palette go={go} onClose={() => setSearching(false)} />}
    </div>
  );
}

export default App;
