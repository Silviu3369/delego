// M7 T7.2 (found in W4 live): an approval's card names the account as the person named it, from
// Core's record of the subject's exact id, and each artifact by its path, version and SHA-256,
// as the native confirmation does.
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ApprovalRow, connectionWords } from "./Approvals";
import type { ApprovalView } from "./core";

afterEach(cleanup);

const ACCOUNT_ID = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4012";

function approval(override: Partial<ApprovalView> = {}): ApprovalView {
  return {
    approval_id: "a1",
    run_id: "r1",
    operation_id: "o1",
    expires_at_ms: Date.now() + 10 * 60_000,
    digest: "4f1c".repeat(16),
    reason: "SIDE_EFFECT",
    subject: {
      tool: "repository.publish",
      destination: "owner/reports",
      connection: ACCOUNT_ID,
      arguments: { artifact: "a1" },
      artifacts: [{ path_id: "reports/merged.json", version: 2, sha256: "9b2e".repeat(16) }],
    },
    ...override,
  };
}

describe("an approval's account", () => {
  it("is named as the person named it, from Core's record of the subject's exact id", () => {
    expect(connectionWords(approval({ connection_name: { kind: "ACCOUNT", name: "w2-test", removed: false } }))).toEqual(["On which account", "w2-test"]);
    expect(connectionWords(approval({ connection_name: { kind: "ACCOUNT", name: "w2-test", removed: true } }))).toEqual(["On which account", "w2-test (removed)"]);
    expect(connectionWords(approval({ connection_name: { kind: "TOOL_SERVER", name: "docs", removed: false } }))).toEqual(["On which tool server", "docs"]);
  });

  it("is the id itself when Core names nothing for it, and none when there is none", () => {
    expect(connectionWords(approval())).toEqual(["On which account", ACCOUNT_ID]);
    const none = approval({ subject: { tool: "fake.write_idempotent", destination: "ops@example.test", connection: null, artifacts: [] } });
    expect(connectionWords({ ...none, connection_name: { kind: "ACCOUNT", name: "stale", removed: false } })).toEqual(["On which account", "none"]);
  });

  it("is shown on the card with each artifact's path, version and SHA-256", () => {
    render(<ApprovalRow approval={approval({ connection_name: { kind: "ACCOUNT", name: "w2-test", removed: false } })} onDecided={() => {}} detailed />);
    const card = screen.getByRole("region", { name: "Delego asks you" });
    expect(card.textContent).toContain("On which account");
    expect(card.textContent).toContain("w2-test");
    expect(card.textContent).not.toContain(ACCOUNT_ID);
    expect(card.textContent).toContain("reports/merged.json, version 2, sha256 9b2e9b2e9b2e9b2e…");
  });
});

// M7 T7.8: an approval whose tool changed since it was asked for (after an update, say) is not
// dropped: the card says it needs a new approval and why, and offers only Deny.
describe("an approval whose tool changed", () => {
  it("says it needs a new approval and why, and cannot be approved", () => {
    const why =
      "`repository.publish` changed since this action was asked for (version 1 then, version 2 now). Approving it would not run it, so it needs a new approval: deny this one, then give the task again to do it with the tool as it is now.";
    render(<ApprovalRow approval={approval({ needs_new_approval: why })} onDecided={() => {}} />);
    expect(screen.getByRole("alert").textContent).toBe(why);
    expect((screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Deny" }) as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByRole("radiogroup")).toBeNull();
    expect(document.body.textContent).toContain("Deny closes it");
  });

  it("is approved as before when its tool is the same", () => {
    render(<ApprovalRow approval={approval()} onDecided={() => {}} />);
    expect(screen.queryByRole("alert")).toBeNull();
    expect((screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement).disabled).toBe(false);
  });
});
