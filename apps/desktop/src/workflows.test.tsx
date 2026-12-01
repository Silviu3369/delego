// Sixteenth independent review (1 Dec 2026): a routine's firings and status say what Core
// recorded, never a cause Delego does not know. A missed firing shows its reason; a held
// routine's pill says it needs review (its reason is in "Why it stopped").
import { describe, expect, it } from "vitest";
import { firingNote, outcomeWords, statusWords } from "./Workflows";

describe("a routine's words", () => {
  it("shows why a firing was missed, in Core's words", () => {
    expect(
      outcomeWords({ outcome: "MISSED", reason: "it could not be decided while it was due: the inbox: denied" }).words,
    ).toBe("Missed: it could not be decided while it was due: the inbox: denied");
    expect(outcomeWords({ outcome: "MISSED", reason: null }).words).toBe("Missed: not decided in time");
    expect(outcomeWords({ outcome: "ON_TIME", reason: null }).words).toBe("Ran on time");
    expect(outcomeWords({ outcome: "REFUSED", reason: "the inbox: denied" }).words).toBe("Refused: the inbox: denied");
  });

  it("shows why a run's retry was given up, and nothing else as a note", () => {
    const reason = "its retry was given up: not made within an hour of its time";
    expect(firingNote({ outcome: "ON_TIME", reason })).toBe(reason);
    expect(firingNote({ outcome: "LATE", reason })).toBe(reason);
    expect(firingNote({ outcome: "ON_TIME", reason: null })).toBeNull();
    expect(firingNote({ outcome: "OVERLAP", reason: "the routine's previous task was still running" })).toBeNull();
    expect(outcomeWords({ outcome: "LATE", reason: null }).words).toBe("Run once, after its time");
  });

  it("never says why a routine stopped in place of Core", () => {
    expect(statusWords("NEEDS_REVIEW")).toEqual({ words: "Stopped: it needs your review", tone: "warn" });
  });
});
