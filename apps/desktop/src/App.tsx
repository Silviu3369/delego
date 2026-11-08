import { useCallback, useEffect, useState } from "react";
import { call, type HealthStatus } from "./core";
import { Approvals } from "./Approvals";
import { Home } from "./Home";
import { RunView } from "./RunView";
import { describe } from "./words";
import "./App.css";

// M3: the window asks the shell for Core's health first (T3.2); the shell starts Core when it
// is not running, so the first answer can take a few seconds. Then the screens of T3.6: Home,
// a run, the approvals. Nothing is kept between openings: every screen reads Core.
type Engine =
  | { state: "checking" }
  | { state: "connected"; version: string }
  | { state: "unreachable"; reason: string };

type Screen = { name: "home" } | { name: "approvals" } | { name: "run"; runId: string };

function App() {
  const [engine, setEngine] = useState<Engine>({ state: "checking" });
  const [screen, setScreen] = useState<Screen>({ name: "home" });

  const check = useCallback(() => {
    setEngine({ state: "checking" });
    call<HealthStatus>("health")
      .then((answer) => setEngine({ state: "connected", version: answer.body.version }))
      .catch((error: unknown) => setEngine({ state: "unreachable", reason: describe(error) }));
  }, []);

  useEffect(check, [check]);

  const openRun = (runId: string) => setScreen({ name: "run", runId });
  const goHome = () => setScreen({ name: "home" });

  return (
    <main className="app">
      <header className="status">
        <h1>Delego</h1>
        <p role="status" aria-live="polite">
          {engine.state === "checking" && "Connecting to the engine…"}
          {engine.state === "connected" && `Engine connected, version ${engine.version}`}
          {engine.state === "unreachable" && `Engine not connected: ${engine.reason}`}
        </p>
        {engine.state === "unreachable" && (
          <button type="button" onClick={check}>
            Try again
          </button>
        )}
      </header>
      {engine.state === "connected" && (
        <>
          <nav aria-label="Screens">
            <button type="button" aria-current={screen.name === "home" ? "page" : undefined} onClick={goHome}>
              Home
            </button>
            <button
              type="button"
              aria-current={screen.name === "approvals" ? "page" : undefined}
              onClick={() => setScreen({ name: "approvals" })}
            >
              Approvals
            </button>
          </nav>
          {screen.name === "home" && (
            <Home
              version={engine.version}
              onOpenRun={openRun}
              onOpenApprovals={() => setScreen({ name: "approvals" })}
            />
          )}
          {screen.name === "approvals" && <Approvals onOpenRun={openRun} />}
          {screen.name === "run" && <RunView runId={screen.runId} onBack={goHome} />}
        </>
      )}
    </main>
  );
}

export default App;
