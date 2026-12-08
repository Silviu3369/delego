import { useState } from "react";
import { KeyRound } from "lucide-react";
import { call, type CredentialListing, type CredentialView } from "./core";
import { usePolled } from "./poll";
import { DelegoCard, Glyph, Pill, type Tone } from "./ui";
import { describe } from "./words";

// M7 T7.4 (architecture.md §11.4): keys and tokens are never in a backup, so after a restore on
// another computer none is stored. Settings → Keys and tokens lists, in one place, every model
// provider's key and every account's token by name, whether it is stored on this computer, and
// lets the person enter a missing one in the shell's Windows prompt; the Control room says when
// one is missing. Entering a provider's key lets the tasks waiting for it go on (Silviu, 8 Dec
// 2026), as an account's token does (ADR-033). The window never sees a value.

/** A key's or token's state on this computer, in words and a tone. */
export function keyStatusWords(status: CredentialView["status"]): { words: string; tone: Tone } {
  switch (status) {
    case "STORED":
      return { words: "Stored on this computer", tone: "ok" };
    case "MISSING":
      return { words: "Missing on this computer", tone: "warn" };
    default:
      return { words: "Windows Credential Manager could not be read", tone: "bad" };
  }
}

/** What a key or token is for, in words. */
export function keyForWords(credential: CredentialView): string {
  return credential.kind === "PROVIDER" ? `The key of the model provider ${credential.name}` : `The token of the account ${credential.name}`;
}

/** The keys and tokens not stored on this computer. */
export function missingKeys(credentials: CredentialView[]): CredentialView[] {
  return credentials.filter((credential) => credential.status !== "STORED");
}

/** What the window says once a key or token was stored. */
export function storedWords(credential: CredentialView, resumed: number): string {
  const what = credential.kind === "PROVIDER" ? "Key" : "Token";
  const stored = `${what} stored in Windows Credential Manager as ${credential.credential_ref}. Delego never shows it.`;
  if (resumed === 0) {
    return stored;
  }
  const tasks = resumed === 1 ? "1 task" : `${resumed} tasks`;
  const go = resumed === 1 ? "goes" : "go";
  const after = credential.kind === "ACCOUNT" ? "; each asks for your approval again before it acts" : "";
  return `${stored} ${tasks} waiting for it ${go} on${after}.`;
}

/** The Control room's card when a key or token is missing (M7 T7.4). */
export function MissingKeysCard({ missing, onOpenSettings }: { missing: CredentialView[]; onOpenSettings: () => void }) {
  const names = missing.map((credential) => credential.name).join(", ");
  return (
    <DelegoCard label="Keys and tokens missing" icon={KeyRound} tone="auth"
      actions={
        <button type="button" className="btn" onClick={onOpenSettings}>
          Enter them in Settings
        </button>
      }
    >
      <p>{`${missing.length === 1 ? "A key or token is" : `${missing.length} keys and tokens are`} not stored on this computer (${names}): the tasks that need ${missing.length === 1 ? "it" : "them"} wait until you enter ${missing.length === 1 ? "it" : "them"} again. A backup never holds keys.`}</p>
    </DelegoCard>
  );
}

/** Settings → Keys and tokens. */
export function KeysCard() {
  const listing = usePolled<CredentialListing>("credential_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const enter = (credential: CredentialView) => {
    setBusy(true);
    setOutcome(null);
    const asked =
      credential.kind === "PROVIDER"
        ? call<{ resumed_runs?: number }>("key_enter", { provider_id: credential.id })
        : call<{ resumed_runs?: number }>("token_enter", { account_id: credential.id });
    asked
      .then((answer) => setOutcome(storedWords(credential, answer.body.resumed_runs ?? 0)))
      .catch((error: unknown) => setOutcome(`Not stored: ${describe(error)}`))
      .finally(() => {
        setBusy(false);
        listing.reload();
      });
  };
  const credentials = listing.value?.credentials ?? [];
  return (
    <section className="card" aria-labelledby="keys-title">
      <h3 id="keys-title" className="block-title">
        Keys and tokens
      </h3>
      <p className="small muted">
        Every model provider's key and every account's token Delego uses, by name. They are kept in Windows Credential Manager, never in Delego's data folder or a backup: after a restore on
        another computer, enter them again here. You type each one in a Windows prompt; Delego never shows it.
      </p>
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {listing.problem && <p role="alert">{`The keys and tokens could not be read: ${listing.problem}`}</p>}
      {listing.value && credentials.length === 0 && <p className="muted">No provider or account uses a key yet.</p>}
      {credentials.length > 0 && (
        <table className="tbl">
          <thead>
            <tr>
              <th scope="col">For</th>
              <th scope="col">Stored as</th>
              <th scope="col">Here</th>
              <th scope="col">Enter</th>
            </tr>
          </thead>
          <tbody>
            {credentials.map((credential) => {
              const state = keyStatusWords(credential.status);
              const what = credential.kind === "PROVIDER" ? "key" : "token";
              return (
                <tr key={`${credential.kind}-${credential.id}`}>
                  <td>{keyForWords(credential)}</td>
                  <td className="small">{credential.credential_ref}</td>
                  <td>
                    <Pill tone={state.tone}>{state.words}</Pill>
                  </td>
                  <td>
                    <button type="button" className="btn btn-quiet" onClick={() => enter(credential)} disabled={busy} aria-label={`Enter the ${what} for ${credential.name}`}>
                      <Glyph icon={KeyRound} />
                      {credential.status === "STORED" ? `Replace the ${what}…` : `Enter the ${what}…`}
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}
