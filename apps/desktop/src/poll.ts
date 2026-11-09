import { useCallback, useEffect, useState } from "react";
import { call, type Command } from "./core";
import { describe } from "./words";

// Reads one of Core's lists now and every few seconds (M3 T3.6, T3.6b). Nothing is kept between
// openings: every place reads Core.

export const REFRESH_MS = 5000;

export function usePolled<T>(command: Command, args: Record<string, unknown> = {}) {
  const [value, setValue] = useState<T | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [reads, setReads] = useState(0);
  const reload = useCallback(() => setReads((n) => n + 1), []);
  const key = JSON.stringify(args);
  useEffect(() => {
    let active = true;
    const load = () =>
      call<T>(command, JSON.parse(key) as Record<string, unknown>)
        .then((answer) => {
          if (active) {
            setValue(answer.body);
            setProblem(null);
          }
        })
        .catch((error: unknown) => {
          if (active) {
            setProblem(describe(error));
          }
        });
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [command, key, reads]);
  return { value, problem, reload };
}
