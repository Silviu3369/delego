import { useCallback, useEffect, useState } from "react";
import { call, isRejection, type HealthStatus } from "./core";
import { Runs } from "./Runs";
import "./App.css";

// M3 T3.2: the window asks the shell for Core's health through the first command. The shell
// starts Core when it is not running, so the first answer can take a few seconds. T3.3: once
// connected, the runs, rebuilt from Core. The screens arrive with T3.6.
type Engine =
  | { state: "checking" }
  | { state: "connected"; version: string }
  | { state: "unreachable"; reason: string };

function describe(error: unknown): string {
  if (isRejection(error)) {
    return error.message;
  }
  return typeof error === "string" ? error : "unknown error";
}

function App() {
  const [engine, setEngine] = useState<Engine>({ state: "checking" });

  const check = useCallback(() => {
    setEngine({ state: "checking" });
    call<HealthStatus>("health")
      .then((answer) => setEngine({ state: "connected", version: answer.body.version }))
      .catch((error: unknown) => setEngine({ state: "unreachable", reason: describe(error) }));
  }, []);

  useEffect(check, [check]);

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
      {engine.state === "connected" && <Runs />}
    </main>
  );
}

export default App;
