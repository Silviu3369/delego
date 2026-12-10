// M7 T7.12: Settings → Notifications offers pop up, quietly and off, closing to the tray and
// starting with Windows; says what a notification says and never says; shows the tray icon's
// text and why Windows refused the last notification; and a clicked notification opens the
// window where it says.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NotificationsCard, QUIT_TEXT, REPLACED_TEXT, WHAT_THEY_SAY, modeText, noticePlace, refusedText } from "./Notifications";
import type { NotificationsState } from "./core";

const calls = vi.hoisted(() => ({ answers: new Map<string, unknown>(), sent: [] as [string, unknown][] }));

vi.mock("./core", async (original) => ({
  ...(await original<typeof import("./core")>()),
  call: vi.fn((command: string, args?: unknown) => {
    calls.sent.push([command, args]);
    return Promise.resolve({ kind: command, body: calls.answers.get(command) });
  }),
}));

afterEach(() => {
  cleanup();
  calls.sent.length = 0;
  calls.answers.clear();
});

function state(override: Partial<NotificationsState> = {}): NotificationsState {
  return {
    notifications: "POPUP",
    close_to_tray: true,
    start_with_windows: false,
    tray: "Delego: 1 item waits for you",
    refused: null,
    ...override,
  };
}

describe("notifications' words", () => {
  it("name each setting, say what a notification never says, and open where it says", () => {
    expect(modeText("POPUP")).toBe("Pop up");
    expect(modeText("QUIETLY")).toBe("Quietly: the tray icon's count only");
    expect(modeText("OFF")).toBe("Off");
    expect(WHAT_THEY_SAY).toContain("Never what an agent wrote");
    expect(QUIT_TEXT).toContain("routines still run");
    expect(refusedText("Element not found")).toMatch(/^Windows did not show the last notification: Element not found\. /);
    expect(noticePlace({ place: "permissions" })).toEqual({ name: "permissions" });
    expect(noticePlace({ place: "run", run_id: "run-1" })).toEqual({ name: "run", runId: "run-1" });
    expect(noticePlace({ place: "workflows" })).toEqual({ name: "workflows" });
  });
});

describe("Settings → Notifications", () => {
  it("shows the settings and the tray icon's text, and changes one setting at a time", async () => {
    calls.answers.set("notifications_get", state());
    calls.answers.set("notifications_set", state({ notifications: "QUIETLY" }));
    render(<NotificationsCard />);
    expect(await screen.findByText("In the tray now: Delego: 1 item waits for you")).toBeTruthy();
    expect((screen.getByRole("radio", { name: "Pop up" }) as HTMLInputElement).checked).toBe(true);
    expect((screen.getByRole("checkbox", { name: /Keep Delego in the tray/ }) as HTMLInputElement).checked).toBe(true);
    expect((screen.getByRole("checkbox", { name: /Start Delego in the tray when Windows starts/ }) as HTMLInputElement).checked).toBe(false);
    expect(screen.getByText(WHAT_THEY_SAY)).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "Quietly: the tray icon's count only" }));
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saved."));
    expect(calls.sent).toContainEqual(["notifications_set", { notifications: "QUIETLY", close_to_tray: true, start_with_windows: false }]);
    calls.answers.set("notifications_set", state({ notifications: "QUIETLY", start_with_windows: true }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Start Delego in the tray when Windows starts/ }));
    await waitFor(() =>
      expect(calls.sent).toContainEqual(["notifications_set", { notifications: "QUIETLY", close_to_tray: true, start_with_windows: true }]),
    );
  });

  it("says when starting with Windows on this folder replaced another folder's", async () => {
    calls.answers.set("notifications_get", state());
    calls.answers.set("notifications_set", state({ start_with_windows: true, replaced_another: true }));
    render(<NotificationsCard />);
    fireEvent.click(await screen.findByRole("checkbox", { name: /Start Delego in the tray when Windows starts/ }));
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe(REPLACED_TEXT));
  });

  it("says why Windows refused a notification and when starting with Windows cannot be read", async () => {
    calls.answers.set("notifications_get", state({ refused: "Element not found", start_with_windows: null }));
    render(<NotificationsCard />);
    expect((await screen.findByRole("alert")).textContent).toBe(refusedText("Element not found"));
    expect(screen.getByText("Whether Delego starts with Windows cannot be read now.")).toBeTruthy();
    expect((screen.getByRole("checkbox", { name: /Start Delego in the tray when Windows starts/ }) as HTMLInputElement).disabled).toBe(true);
  });
});
