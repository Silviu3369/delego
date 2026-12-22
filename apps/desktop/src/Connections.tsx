import { Cpu, KeyRound, Plus, ShieldCheck } from "lucide-react";
import { useState, type FormEvent } from "react";
import { call, type AccountView, type ConnectorView, type ModelView, type ProviderView, type ToolView } from "./core";
import { usePolled } from "./poll";
import { Sources } from "./Sources";
import { ToolServers } from "./ToolServers";
import { Facts, Glyph, PageHead, Pill } from "./ui";
import {
  capabilityText,
  dataClassText,
  describe,
  effectText,
  levelText,
  levelTone,
  localTime,
  localitiesText,
  toolAbility,
} from "./words";

// M3 T3.7 (ux.md §4.6, §5): Connections. Models: where each class of your data may go, the
// providers, and each model's qualification per capability, with a paused qualification and how
// to continue it. Tools: the catalogue of this build's tools, read-only. Tool servers (M5 T5.12,
// ToolServers.tsx): remote MCP servers and the review of each tool. Accounts (M4 T4.2): what
// a connector acts on, its one destination and its token's name. Sources (M9 T9.9, Sources.tsx):
// the folders Delego reads with an account and keeps in step. Everything shown is Core's
// answer; every change goes through a shell command that Core checks; a key or a token is typed
// only in the shell's Windows prompt.

export type ConnectionsTab = "models" | "tools" | "servers" | "accounts" | "sources";

const CLASSES = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];
const LOCALITIES = ["LOCAL", "LAN", "REMOTE"];

/** Where each data class may go for inference (security.md §9); SECRET never. */
function DataRules() {
  const policy = usePolled<{ policy: Record<string, string[]> }>("data_policy_get");
  const [problem, setProblem] = useState<string | null>(null);
  const toggle = (dataClass: string, locality: string, on: boolean) => {
    const now = policy.value?.policy[dataClass] ?? [];
    const localities = on ? [...new Set([...now, locality])] : now.filter((l) => l !== locality);
    setProblem(null);
    call("data_policy_set", { data_class: dataClass, localities })
      .then(policy.reload)
      .catch((error: unknown) => setProblem(`Not changed: ${describe(error)}`));
  };
  return (
    <section className="card" aria-labelledby="rules-title">
      <h3 id="rules-title" className="block-title">
        <Glyph icon={ShieldCheck} size={14} />
        Where your data may go
      </h3>
      <p className="small muted">For each class, the places a model may run to receive text of that class. A model call goes only where both this rule and the provider's address allow.</p>
      {policy.problem && <p role="alert">{`The data rules could not be read: ${policy.problem}`}</p>}
      <table className="tbl">
        <thead>
          <tr>
            <th scope="col">Data</th>
            {LOCALITIES.map((l) => (
              <th key={l} scope="col">
                {localitiesText([l])}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {CLASSES.map((cls) => (
            <tr key={cls}>
              <td>{dataClassText(cls).split(":")[0]}</td>
              {LOCALITIES.map((l) => (
                <td key={l}>
                  <input
                    type="checkbox"
                    checked={(policy.value?.policy[cls] ?? []).includes(l)}
                    disabled={policy.value === null}
                    onChange={(e) => toggle(cls, l, e.target.checked)}
                    aria-label={`${cls} data may go ${localitiesText([l])}`}
                  />
                </td>
              ))}
            </tr>
          ))}
          <tr>
            <td>Secret (SECRET)</td>
            <td colSpan={3} className="muted">
              Never, to any model.
            </td>
          </tr>
        </tbody>
      </table>
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

function Capabilities({ model }: { model: ModelView }) {
  const capabilities = model.qualification?.capabilities ?? null;
  if (!capabilities) {
    return <p className="small muted">Not qualified yet: a run that needs a capability will not be given this model.</p>;
  }
  return (
    <ul className="caps">
      {Object.entries(capabilities).map(([name, result]) => (
        <li key={name}>
          <span className="grow">{capabilityText(name)}</span>
          <Pill tone={levelTone(result.level)}>{`${levelText(result.level)} · ${result.passed} of ${result.runs}`}</Pill>
        </li>
      ))}
    </ul>
  );
}

function ModelRow({ provider, model, onChanged }: { provider: string; model: ModelView; onChanged: () => void }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [pauseMs, setPauseMs] = useState(0);
  const run = (what: string, command: "provider_test" | "model_qualify" | "model_enable", done: (body: Record<string, unknown>) => string) => {
    setBusy(what);
    setOutcome(null);
    const args: Record<string, unknown> = { provider_id: provider, model_id: model.model_id };
    if (command === "model_qualify" && pauseMs > 0) {
      args.pause_ms = pauseMs;
    }
    call<Record<string, unknown>>(command, args)
      .then((answer) => setOutcome(done(answer.body)))
      .catch((error: unknown) => setOutcome(`${what}: ${describe(error)}`))
      .finally(() => {
        setBusy(null);
        onChanged();
      });
  };
  const paused = model.paused;
  return (
    <article className="model-row" aria-label={`Model ${model.model_id}`}>
      <div className="model-head">
        <h4 className="grow">{model.model_id}</h4>
        <Pill tone={model.enabled ? "ok" : "plain"}>{model.enabled ? "Enabled" : "Not enabled"}</Pill>
      </div>
      <p className="small muted">{`Profile version ${model.profile_version} (runs pin it) · adapter ${model.adapter_version}${model.qualification?.model_identity ? ` · answers as ${model.qualification.model_identity}` : ""}`}</p>
      <Capabilities model={model} />
      {paused && (
        <p className="small warning-text">
          {`Qualification paused after ${paused.calls_done} of ${paused.calls_planned} calls (a provider limit, such as a daily quota). Continue it until ${localTime(paused.continue_until_ms)}; after that it starts again.`}
        </p>
      )}
      <div className="row">
        {!model.enabled && (
          <button type="button" className="btn" disabled={busy !== null} onClick={() => run("Enable", "model_enable", () => "Enabled.")}>
            Enable
          </button>
        )}
        <button
          type="button"
          className="btn btn-quiet"
          disabled={busy !== null}
          onClick={() =>
            run("Test", "provider_test", (body) =>
              body.ok
                ? `Answered${body.reported_model ? ` as ${String(body.reported_model)}` : ""}${body.locality ? `, ${localitiesText([String(body.locality)])}` : ""}: "${String(body.answer ?? "")}"`
                : `Failed: ${String(body.error ?? "unknown error")}`,
            )
          }
        >
          Test with one call
        </button>
        <button
          type="button"
          className="btn btn-quiet"
          disabled={busy !== null}
          onClick={() =>
            run("Qualify", "model_qualify", (body) => `Qualified: profile version ${String(body.profile_version)}.`)
          }
        >
          {paused ? "Continue the qualification" : "Qualify"}
        </button>
        <label className="small muted pause-pick">
          Pause between calls
          <select value={pauseMs} onChange={(e) => setPauseMs(Number(e.target.value))} disabled={busy !== null}>
            <option value={0}>none</option>
            <option value={5000}>5 s</option>
            <option value={15000}>15 s (a provider with a per-minute limit)</option>
          </select>
        </label>
      </div>
      {busy === "Qualify" && (
        <p className="small muted" role="status">
          Qualifying: up to 90 calls to this provider, which it may bill. This can take several minutes; you can keep working.
        </p>
      )}
      {busy && busy !== "Qualify" && (
        <p className="small muted" role="status">
          {`${busy}…`}
        </p>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </article>
  );
}

function ProviderCard({ provider, onChanged, onRemoved }: { provider: ProviderView; onChanged: () => void; onRemoved: (outcome: string) => void }) {
  const [offered, setOffered] = useState<string[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // M5 T5.20: removing is for good; the record keeps the provider for the history.
  const [removing, setRemoving] = useState(false);
  const remove = () => {
    setProblem(null);
    call<{ provider_id: string; key_deleted: boolean; key_problem: string | null }>("provider_remove", { provider_id: provider.provider_id })
      .then((answer) => {
        const { provider_id, key_deleted, key_problem } = answer.body;
        const key = key_deleted
          ? " Its key was deleted from this computer."
          : key_problem
            ? ` Its key could not be deleted from this computer (${key_problem}); delete ${provider.credential_ref} in Windows Credential Manager.`
            : "";
        onRemoved(`Removed ${provider_id}: Delego can no longer use it, and its name cannot be used again.${key}`);
      })
      .catch((error: unknown) => setProblem(`Not removed: ${describe(error)}`));
  };
  const list = () => {
    setProblem(null);
    call<{ models: string[]; error: string | null }>("provider_models", { provider_id: provider.provider_id })
      .then((answer) => (answer.body.error ? setProblem(answer.body.error) : setOffered(answer.body.models)))
      .catch((error: unknown) => setProblem(describe(error)));
  };
  const setEnabled = (enabled: boolean) => {
    call("provider_set_enabled", { provider_id: provider.provider_id, enabled })
      .then(onChanged)
      .catch((error: unknown) => setProblem(describe(error)));
  };
  const [keyOutcome, setKeyOutcome] = useState<string | null>(null);
  const enterKey = () => {
    setKeyOutcome(null);
    call<{ credential_ref: string; resumed_runs?: number }>("key_enter", { provider_id: provider.provider_id })
      .then((answer) => {
        // M7 T7.4: tasks that waited for this provider's key go on.
        const resumed = answer.body.resumed_runs ?? 0;
        const going = resumed === 0 ? "" : ` ${resumed === 1 ? "1 task" : `${resumed} tasks`} waiting for it ${resumed === 1 ? "goes" : "go"} on.`;
        setKeyOutcome(`Key stored in Windows Credential Manager as ${answer.body.credential_ref}. Delego never shows it.${going}`);
      })
      .catch((error: unknown) => setKeyOutcome(`Not stored: ${describe(error)}`));
  };
  const enable = (model: string) => {
    call("model_enable", { provider_id: provider.provider_id, model_id: model })
      .then(onChanged)
      .catch((error: unknown) => setProblem(describe(error)));
  };
  const known = new Set(provider.models.map((m) => m.model_id));
  return (
    <section className="card" aria-label={`Provider ${provider.provider_id}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={Cpu} size={18} />
        </span>
        <h3 className="grow provider-name">{provider.provider_id}</h3>
        <Pill tone={provider.enabled ? "ok" : "plain"}>{provider.enabled ? "Enabled" : "Disabled"}</Pill>
        <button type="button" className="btn btn-quiet" onClick={() => setEnabled(!provider.enabled)}>
          {provider.enabled ? "Disable" : "Enable"}
        </button>
        <button type="button" className="btn btn-quiet" onClick={() => setRemoving(true)} aria-expanded={removing}>
          Remove…
        </button>
      </div>
      {removing && (
        <div className="stack" role="group" aria-label={`Remove the provider ${provider.provider_id}`}>
          <p className="small">
            Delego stops using this provider for good, disables its models and deletes its key from this computer. Its name cannot be used again, and the record keeps it, so you can still see where past tasks sent their data.
          </p>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => setRemoving(false)}>
              Keep it
            </button>
            <button type="button" className="btn" onClick={remove}>
              Remove the provider
            </button>
          </div>
        </div>
      )}
      <Facts
        rows={[
          ["Address", <span className="code">{provider.base_url}</span>],
          ["Format", provider.protocol],
          ["Where it runs", provider.locality ? localitiesText([provider.locality]) : "not declared: decided from its address when it is called"],
          ["Key", provider.credential_ref ? `${provider.credential_ref}, in Windows Credential Manager (never shown)` : `none (${provider.auth})`],
        ]}
      />
      {provider.credential_ref && (
        <div className="row">
          <button type="button" className="btn" onClick={enterKey}>
            Enter the key…
          </button>
          <span className="small muted">You type it in a Windows prompt; it goes straight to Windows Credential Manager and never passes through this window.</span>
        </div>
      )}
      {keyOutcome && (
        <p className="small" role="status">
          {keyOutcome}
        </p>
      )}
      <div className="stack">
        {provider.models.map((model) => (
          <ModelRow key={model.model_id} provider={provider.provider_id} model={model} onChanged={onChanged} />
        ))}
        {provider.models.length === 0 && <p className="muted small">No model enabled from this provider yet.</p>}
      </div>
      <div className="row">
        <button type="button" className="btn btn-quiet" onClick={list}>
          Models this provider offers
        </button>
      </div>
      {offered && (
        <ul className="rows">
          {offered.map((model) => (
            <li key={model} className="row-item">
              <span className="grow code">{model}</span>
              {known.has(model) ? (
                <span className="small muted">added</span>
              ) : (
                <button type="button" className="btn btn-quiet" onClick={() => enable(model)}>
                  Enable
                </button>
              )}
            </li>
          ))}
          {offered.length === 0 && <li className="row-item muted">The provider listed no model.</li>}
        </ul>
      )}
      {problem && <p role="alert">{problem}</p>}
    </section>
  );
}

function AddProvider({ protocols, onAdded }: { protocols: string[]; onAdded: () => void }) {
  const [open, setOpen] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [form, setForm] = useState({ provider_id: "", protocol: "", base_url: "", auth: "bearer", credential_ref: "", locality: "" });
  const set = (name: keyof typeof form) => (event: { target: { value: string } }) => setForm((f) => ({ ...f, [name]: event.target.value }));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setProblem(null);
    const args: Record<string, unknown> = {
      provider_id: form.provider_id.trim(),
      protocol: form.protocol || protocols[0],
      base_url: form.base_url.trim(),
      auth: form.auth,
    };
    if (form.credential_ref.trim()) {
      args.credential_ref = form.credential_ref.trim();
    }
    if (form.locality) {
      args.locality = form.locality;
    }
    call("provider_add", args)
      .then(() => {
        setOpen(false);
        onAdded();
      })
      .catch((error: unknown) => setProblem(`Not added: ${describe(error)}`));
  };
  if (!open) {
    return (
      <button type="button" className="btn" onClick={() => setOpen(true)}>
        <Glyph icon={Plus} />
        Add a provider
      </button>
    );
  }
  return (
    <form className="card" onSubmit={submit} aria-label="Add a provider">
      <h3 className="block-title">Add a provider</h3>
      <div className="assign-cols">
        <label className="field">
          <span>Name (an id you choose)</span>
          <input value={form.provider_id} onChange={set("provider_id")} required maxLength={64} />
        </label>
        <label className="field">
          <span>Format (protocol family)</span>
          <select value={form.protocol || protocols[0]} onChange={set("protocol")}>
            {protocols.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Address (base URL)</span>
          <input value={form.base_url} onChange={set("base_url")} required maxLength={2048} placeholder="https://…/v1" />
        </label>
        <label className="field">
          <span>Key sent as</span>
          <select value={form.auth} onChange={set("auth")}>
            <option value="bearer">bearer</option>
            <option value="x-api-key">x-api-key</option>
            <option value="none">no key</option>
          </select>
        </label>
        <label className="field">
          <span>Key's name in Credential Manager</span>
          <input value={form.credential_ref} onChange={set("credential_ref")} maxLength={256} placeholder="delego/provider/<name>" />
        </label>
        <label className="field">
          <span>Where it runs (optional)</span>
          <select value={form.locality} onChange={set("locality")}>
            <option value="">decide from its address</option>
            {LOCALITIES.map((l) => (
              <option key={l} value={l}>
                {localitiesText([l])}
              </option>
            ))}
          </select>
        </label>
      </div>
      <p className="small muted">The key itself is never typed in this window: after adding the provider, use "Enter the key…" on its card, which opens a Windows prompt.</p>
      <div className="row form-foot">
        <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary">
          Add the provider
        </button>
      </div>
      {problem && <p role="alert">{problem}</p>}
    </form>
  );
}

function Models() {
  const listing = usePolled<{ providers: ProviderView[]; protocols: string[] }>("provider_list");
  const [removed, setRemoved] = useState<string | null>(null);
  return (
    <div className="stack">
      <DataRules />
      {listing.problem && <p role="alert">{`The providers could not be read: ${listing.problem}`}</p>}
      {removed && <p role="status">{removed}</p>}
      {listing.value?.providers.map((provider) => (
        <ProviderCard
          key={provider.provider_id}
          provider={provider}
          onChanged={listing.reload}
          onRemoved={(outcome) => {
            setRemoved(outcome);
            listing.reload();
          }}
        />
      ))}
      {listing.value && listing.value.providers.length === 0 && <p className="muted">No provider yet.</p>}
      {listing.value && <AddProvider protocols={listing.value.protocols} onAdded={listing.reload} />}
    </div>
  );
}

/** The arguments of a tool, by name and type, from its schema. */
function argumentsText(tool: ToolView): string {
  const properties = tool.schema?.properties ?? {};
  const required = new Set(tool.schema?.required ?? []);
  const names = Object.entries(properties).map(([name, p]) => `${name}${required.has(name) ? "" : "?"}: ${p.type ?? "any"}`);
  return names.length ? names.join(", ") : "none";
}

export function ToolsCatalogue({ only }: { only?: string | null }) {
  const listing = usePolled<{ tools: ToolView[] }>("tool_list");
  const tools = (listing.value?.tools ?? []).filter((tool) => !only || tool.requested_by.includes(only));
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  // M5 T5.13: disabling narrows at once; enabling again opens the native confirmation.
  const change = (tool: ToolView) => {
    setBusy(true);
    setOutcome(null);
    const command = tool.disabled ? "tool_enable" : "tool_disable";
    call(command, { tool_id: tool.tool_id })
      .then(() => {
        setOutcome(tool.disabled ? `Enabled: tasks may call ${tool.tool_id} again.` : `Disabled: no task calls ${tool.tool_id} from now on.`);
        listing.reload();
      })
      .catch((error: unknown) => setOutcome(`Not changed: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    <div className="stack">
      {listing.problem && <p role="alert">{`The tools could not be read: ${listing.problem}`}</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      <table className="tbl">
        <thead>
          <tr>
            <th scope="col">Tool</th>
            <th scope="col">What it may do</th>
            <th scope="col">Off this computer</th>
            <th scope="col">Origin</th>
            <th scope="col">Requested by</th>
            <th scope="col">Use: calls · allowed · asked · refused</th>
            <th scope="col">In use</th>
          </tr>
        </thead>
        <tbody>
          {tools.map((tool) => (
            <tr key={tool.tool_id}>
              <td>
                {toolAbility(tool.tool_id)}
                <span className="small block">{`The model is told: "${tool.description}"`}</span>
                <span className="small muted block">{`version ${tool.version} · arguments: ${argumentsText(tool)}`}</span>
              </td>
              <td>{effectText(tool.class)}</td>
              <td>{tool.egress ? "Yes: the request leaves" : "No"}</td>
              <td>{tool.origin === "built-in" ? "Built in" : tool.origin === "tool server" ? "Tool server (reviewed)" : "Development build only"}</td>
              <td>{tool.requested_by.length ? tool.requested_by.join(", ") : "no skill"}</td>
              <td>{`${tool.calls} · ${tool.allowed} · ${tool.asked} · ${tool.refused}`}</td>
              <td>
                {tool.disabled && <span className="small block">Disabled: no call runs</span>}
                <button
                  type="button"
                  className={tool.disabled ? "btn" : "btn btn-quiet"}
                  disabled={busy}
                  onClick={() => change(tool)}
                  aria-label={tool.disabled ? `Enable ${tool.tool_id}…` : `Disable ${tool.tool_id}`}
                >
                  {tool.disabled ? "Enable…" : "Disable"}
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {listing.value && tools.length === 0 && <p className="muted">No tool.</p>}
      <p className="small muted">A tool is offered to an agent only through a skill that requests it, and every call is decided again by the policy. A disabled tool runs for no call, in any task, until you enable it again; enabling opens a Windows confirmation outside this window.</p>
    </div>
  );
}

/** One account: its connector, its one destination, its token's name; enter its token or remove it. */
function AccountCard({ account, onRemoved }: { account: AccountView; onRemoved: (outcome: string) => void }) {
  const [outcome, setOutcome] = useState<string | null>(null);
  const [removing, setRemoving] = useState(false);
  const enterToken = () => {
    setOutcome(null);
    call<{ credential_ref: string; resumed_runs?: number }>("token_enter", { account_id: account.account_id })
      .then((answer) => {
        const stored = `Token stored in Windows Credential Manager as ${answer.body.credential_ref}. Delego never shows it.`;
        const resumed = answer.body.resumed_runs ?? 0;
        // ADR-033: tasks that waited for this account go on, each asking again before it acts.
        const going = resumed === 0 ? "" : ` ${resumed === 1 ? "1 task" : `${resumed} tasks`} waiting for this account ${resumed === 1 ? "goes" : "go"} on; each asks for your approval again before it acts.`;
        setOutcome(stored + going);
      })
      .catch((error: unknown) => setOutcome(`Not stored: ${describe(error)}`));
  };
  const remove = () => {
    setOutcome(null);
    call<{ name: string; token_deleted: boolean; token_problem: string | null }>("account_remove", { account_id: account.account_id })
      .then((answer) => {
        const { name, token_deleted, token_problem } = answer.body;
        const token = token_deleted
          ? "its token was deleted from this computer"
          : token_problem
            ? `its token could not be deleted from this computer (${token_problem}); delete ${account.credential_ref} in Windows Credential Manager`
            : "no token of it was stored on this computer";
        onRemoved(`Removed ${name}: Delego no longer uses it, and ${token}. At the service the token stays valid until it expires or you revoke it there.`);
      })
      .catch((error: unknown) => setOutcome(`Not removed: ${describe(error)}`));
  };
  return (
    <section className="card" aria-label={`Account ${account.name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={KeyRound} size={18} />
        </span>
        <h3 className="grow provider-name">{account.name}</h3>
        <button type="button" className="btn btn-quiet" onClick={() => setRemoving(true)} aria-expanded={removing}>
          Remove…
        </button>
      </div>
      <Facts
        rows={[
          ["Connector", account.connector_label],
          ["Destination", <span className="code">{account.destination}</span>],
          ["Token", `${account.credential_ref}, in Windows Credential Manager (never shown)`],
          ["Added", localTime(account.added_at_ms)],
        ]}
      />
      <div className="row">
        <button type="button" className="btn" onClick={enterToken}>
          Enter the token…
        </button>
        <span className="small muted">You paste it in a Windows prompt; it goes straight to Windows Credential Manager and never passes through this window.</span>
      </div>
      {removing && (
        <div className="stack" role="group" aria-label={`Remove the account ${account.name}`}>
          <p className="small">Delego stops using this account and deletes its token from this computer. At the service the token stays valid until it expires or you revoke it there.</p>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => setRemoving(false)}>
              Keep it
            </button>
            <button type="button" className="btn" onClick={remove}>
              Remove the account
            </button>
          </div>
        </div>
      )}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}

function AddAccount({ connectors, onAdded }: { connectors: ConnectorView[]; onAdded: (outcome: string) => void }) {
  const [open, setOpen] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [form, setForm] = useState({ name: "", connector: "", destination: "" });
  const set = (name: keyof typeof form) => (event: { target: { value: string } }) => setForm((f) => ({ ...f, [name]: event.target.value }));
  const chosen = connectors.find((c) => c.connector === form.connector) ?? connectors[0];
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setProblem(null);
    call<{ account: AccountView }>("account_add", { name: form.name.trim(), connector: chosen.connector, destination: form.destination.trim() })
      .then((answer) => {
        setOpen(false);
        setForm({ name: "", connector: "", destination: "" });
        onAdded(`Added ${answer.body.account.name}. Next: "Enter the token…" on its card.`);
      })
      .catch((error: unknown) => setProblem(`Not added: ${describe(error)}`));
  };
  if (!open) {
    return (
      <button type="button" className="btn" onClick={() => setOpen(true)}>
        <Glyph icon={Plus} />
        Add an account
      </button>
    );
  }
  return (
    <form className="card" onSubmit={submit} aria-label="Add an account">
      <h3 className="block-title">Add an account</h3>
      <div className="assign-cols">
        <label className="field">
          <span>Name (an id you choose)</span>
          <input value={form.name} onChange={set("name")} required maxLength={64} />
        </label>
        <label className="field">
          <span>Connector</span>
          <select value={chosen.connector} onChange={set("connector")}>
            {connectors.map((c) => (
              <option key={c.connector} value={c.connector}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>{chosen.destination_label}</span>
          <input value={form.destination} onChange={set("destination")} required maxLength={256} />
        </label>
      </div>
      <p className="small muted">{`The account may write only there. Its token is stored as delego/account/${form.name.trim() || "<name>"}; you paste it afterwards with "Enter the token…", in a Windows prompt, never in this window.`}</p>
      <div className="row form-foot">
        <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary">
          Add the account
        </button>
      </div>
      {problem && <p role="alert">{problem}</p>}
    </form>
  );
}

/** Accounts (M4 T4.2, ux.md §4.6): what each connector acts on; every write still needs your approval. */
function Accounts() {
  const listing = usePolled<{ accounts: AccountView[]; connectors: ConnectorView[] }>("account_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const changed = (text: string) => {
    setOutcome(text);
    listing.reload();
  };
  const accounts = listing.value?.accounts ?? [];
  const connectors = listing.value?.connectors ?? [];
  return (
    <div className="stack">
      <p className="muted">
        <Glyph icon={ShieldCheck} size={14} /> An account is what a connector acts on: the one destination it may write to and a token you paste in a Windows prompt. Each write still asks for your approval in the native confirmation.
      </p>
      {listing.problem && <p role="alert">{listing.problem}</p>}
      {accounts.map((account) => (
        <AccountCard key={account.account_id} account={account} onRemoved={changed} />
      ))}
      {listing.value && accounts.length === 0 && <p className="muted">No account yet.</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      {connectors.length > 0 && <AddAccount connectors={connectors} onAdded={changed} />}
    </div>
  );
}

export function ConnectionsPlace({ initial }: { initial?: ConnectionsTab }) {
  const [tab, setTab] = useState<ConnectionsTab>(initial ?? "models");
  const tabs: [ConnectionsTab, string][] = [
    ["models", "Models"],
    ["tools", "Tools"],
    ["servers", "Tool servers"],
    ["accounts", "Accounts"],
    ["sources", "Sources"],
  ];
  return (
    <section className="page" aria-labelledby="connections-title">
      <PageHead id="connections-title" title="Connections" lead="The parts Delego works with: the models it may call, the tools agents may use, the tool servers that offer more of them, the accounts connectors act on, and the sources Delego keeps in step." />
      <div className="tabs" role="tablist" aria-label="Connections">
        {tabs.map(([name, label]) => (
          <button key={name} type="button" role="tab" aria-selected={tab === name} className="tab" onClick={() => setTab(name)}>
            {label}
          </button>
        ))}
      </div>
      {tab === "models" && <Models />}
      {tab === "tools" && <ToolsCatalogue />}
      {tab === "servers" && <ToolServers />}
      {tab === "accounts" && <Accounts />}
      {tab === "sources" && <Sources />}
    </section>
  );
}
