import { Plus, Server, ShieldCheck, Wrench } from "lucide-react";
import { useState, type FormEvent } from "react";
import { call, type ServerToolView, type ToolServerView } from "./core";
import { usePolled } from "./poll";
import { Facts, Glyph, Pill, Untrusted, type Tone } from "./ui";
import { describe, effectText, localTime, localitiesText } from "./words";

// M5 T5.12 (ux.md §5.6): Connections → Tool servers. The person adds a remote MCP server; Delego
// lists its tools, and an agent may use a tool only after the person reviewed it, choosing what
// it does in Delego's terms (never taken from the server's hints), and only through a skill that
// requests it. What a server says about itself and its tools is text Delego cannot vouch for.
// Adding a server and approving a tool are completed in the shell's native confirmation; the
// shell shows the tool as Core lists it, for the digest it was listed with.

/** How much of a server's description a tool's row shows before "Show all of it". */
const DESCRIPTION_SHOWN = 240;

const CLASS_CHOICES: [string, string][] = [
  ["R1", "Reads only (R1)"],
  ["R2", "Writes inside Delego (R2)"],
  ["R3", "Acts outside Delego (R3)"],
];

/** A tool's review status, in plain words. */
export function toolStatus(status: string): { words: string; tone: Tone } {
  switch (status) {
    case "APPROVED":
      return { words: "Approved", tone: "ok" };
    case "REFUSED":
      return { words: "Refused", tone: "plain" };
    case "CHANGED":
      return { words: "Changed since your review: blocked until you look again", tone: "auth" };
    case "GONE":
      return { words: "No longer listed by the server", tone: "plain" };
    default:
      return { words: "Not reviewed: agents cannot use it", tone: "auth" };
  }
}

/** The tools of a server that changed since the person approved them (ux.md §5.6, point 4). */
export function changedTools(server: ToolServerView): ServerToolView[] {
  return server.tools.filter((tool) => tool.status === "CHANGED");
}

function plural(n: number, one: string): string {
  return n === 1 ? `1 ${one}` : `${n} ${one}s`;
}

/** What still waits for the person's review on a server. */
function waitingLine(server: ToolServerView): string {
  const waiting = server.tools.filter((tool) => tool.status === "UNREVIEWED" || tool.status === "CHANGED").length;
  if (waiting === 0) {
    return "nothing waits for your review";
  }
  return `${waiting} waiting for your review; agents cannot use ${waiting === 1 ? "it" : "them"} until then`;
}

/** The arguments of a tool, by name and type, from the schema the server gave. */
function argumentsOf(schema: unknown): string {
  const shape = (schema && typeof schema === "object" ? schema : {}) as { properties?: unknown; required?: unknown };
  const properties = shape.properties && typeof shape.properties === "object" ? (shape.properties as Record<string, { type?: unknown }>) : {};
  const required = new Set(Array.isArray(shape.required) ? shape.required : []);
  const names = Object.entries(properties).map(([name, p]) => `${name}${required.has(name) ? "" : "?"}: ${typeof p?.type === "string" ? p.type : "any"}`);
  return names.length ? names.join(", ") : "none";
}

const HINTS: Record<string, string> = {
  readOnlyHint: "reads only",
  destructiveHint: "destructive",
  idempotentHint: "idempotent",
  openWorldHint: "reaches outside",
};

/** The server's own hints about a tool: shown, never applied as authority. */
function hintsText(annotations: unknown): string {
  if (!annotations || typeof annotations !== "object") {
    return "none";
  }
  const parts = Object.entries(annotations as Record<string, unknown>)
    .filter(([key, value]) => key in HINTS && typeof value === "boolean")
    .map(([key, value]) => `${HINTS[key]}: ${value ? "yes" : "no"}`);
  return parts.length ? parts.join(", ") : "none";
}

function ToolRow({ server, tool, onChanged }: { server: ToolServerView; tool: ServerToolView; onChanged: (outcome: string) => void }) {
  const [reviewing, setReviewing] = useState(false);
  // The strictest class until the person chooses: a tool not reviewed acts outside Delego.
  const [cls, setCls] = useState("R3");
  const [told, setTold] = useState("");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  // Found live: a real server's long descriptions pushed the next tools far down the page, and
  // the wrong tool was reviewed first. A long one is shown cut, with the whole of it a click away.
  const [whole, setWhole] = useState(false);
  const long = [...tool.description].length > DESCRIPTION_SHOWN;
  const status = toolStatus(tool.status);
  // Unless the person writes it, Core tells the model the server's text on one line, and only
  // if it fits a tool's description (1024 characters); found live, a real server's did not.
  const serverText = tool.description.split(/\s+/).filter(Boolean).join(" ");
  const mustWrite = [...serverText].length > 1024 || serverText.length === 0;
  const decide = (decision: "approve" | "refuse") => {
    setBusy(true);
    setOutcome(null);
    const args: Record<string, unknown> = { server_id: server.server_id, tool: tool.name, decision };
    if (decision === "approve") {
      args.digest = tool.digest;
      args.class = cls;
      if (told.trim()) {
        args.description = told.trim();
      }
    }
    call("tool_review", args)
      .then(() => {
        setReviewing(false);
        onChanged(
          decision === "approve"
            ? `Approved ${tool.name}: ${effectText(cls)}. An agent may use it through a skill that requests ${tool.tool_id}.`
            : `Refused ${tool.name}: agents cannot use it.`,
        );
      })
      .catch((error: unknown) => setOutcome(`Not ${decision === "approve" ? "approved" : "refused"}: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  return (
    // A section, not a list item: in a list item the WebView does not expose inline text, such
    // as the status pill, to UI Automation (what a screen reader and the window tests read).
    <section className="tool-review" aria-label={`Tool ${tool.name}`}>
      <div className="model-head">
        <h4 className="grow">{tool.name}</h4>
        <Pill tone={status.tone}>{status.words}</Pill>
        {tool.status !== "GONE" && (
          <button type="button" className="btn btn-quiet" onClick={() => setReviewing((open) => !open)} aria-expanded={reviewing} aria-label={`Review ${tool.name}`}>
            Review…
          </button>
        )}
      </div>
      <Untrusted source={`What ${server.name} says it does`}>
        {!tool.description ? "(no description)" : long && !whole ? `${[...tool.description].slice(0, DESCRIPTION_SHOWN).join("")}…` : tool.description}
      </Untrusted>
      {long && (
        <button type="button" className="link" onClick={() => setWhole((shown) => !shown)} aria-expanded={whole} aria-label={`${whole ? "Show less of" : "Show all of"} what ${tool.name} says it does`}>
          {whole ? "Show less" : "Show all of it"}
        </button>
      )}
      <p className="small muted">{`Its id for skills: ${tool.tool_id} · arguments: ${argumentsOf(tool.input_schema)} · hints from the server, not applied: ${hintsText(tool.annotations)}`}</p>
      {tool.status === "APPROVED" && tool.reviewed_description && (
        <p className="small">{`${effectText(tool.class)} · the model is told: "${tool.reviewed_description}"`}</p>
      )}
      {reviewing && (
        <div className="stack review-form" role="group" aria-label={`Review the tool ${tool.name}`}>
          <div className="small grant-pick" role="radiogroup" aria-label="What it does, in Delego's terms">
            <span>What it does, in Delego's terms:</span>
            {CLASS_CHOICES.map(([value, label]) => (
              <label key={value}>
                <input type="radio" name={`class-${tool.tool_id}`} checked={cls === value} disabled={busy} onChange={() => setCls(value)} /> {label}
              </label>
            ))}
          </div>
          <p className="small">{`Off this computer: yes, every call sends its arguments to ${server.url}.`}</p>
          <label className="field">
            <span>{mustWrite ? "What the model is told (needed: the server's text is too long or empty)" : "What the model is told (empty: the server's text above, on one line)"}</span>
            <input value={told} onChange={(event) => setTold(event.target.value)} maxLength={1024} disabled={busy} />
          </label>
          <div className="row form-foot">
            <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => decide("refuse")} aria-label={`Refuse ${tool.name}`}>
              Refuse the tool
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={busy || (mustWrite && !told.trim())}
              onClick={() => decide("approve")}
              aria-label={`Approve ${tool.name}…`}
            >
              Approve…
            </button>
          </div>
          <p className="small muted">Approving opens a Windows confirmation outside this window; only that confirmation approves. The class is yours to choose: the server's hints are not applied.</p>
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

function ServerCard({ server, onChanged }: { server: ToolServerView; onChanged: (outcome: string) => void }) {
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const changed = changedTools(server).length;
  const unreviewed = server.tools.filter((tool) => tool.status === "UNREVIEWED").length;
  const checkAgain = () => {
    setBusy(true);
    setOutcome(null);
    call<{ server: ToolServerView }>("tool_server_refresh", { server_id: server.server_id })
      .then((answer) => onChanged(`Checked ${answer.body.server.name} again: ${plural(answer.body.server.tools.length, "tool")} listed, ${waitingLine(answer.body.server)}.`))
      .catch((error: unknown) => setOutcome(`Not checked: ${describe(error)}`))
      .finally(() => setBusy(false));
  };
  const remove = () => {
    setOutcome(null);
    call<{ name: string }>("tool_server_remove", { server_id: server.server_id })
      .then((answer) => onChanged(`Removed ${answer.body.name}: agents can no longer call its tools.`))
      .catch((error: unknown) => setOutcome(`Not removed: ${describe(error)}`));
  };
  return (
    <section className="card" aria-label={`Tool server ${server.name}`}>
      <div className="model-head">
        <span className="agent-icon" aria-hidden="true">
          <Glyph icon={Server} size={18} />
        </span>
        <h3 className="grow provider-name">{server.name}</h3>
        {changed > 0 && <Pill tone="auth">{`${plural(changed, "change")} waiting for review`}</Pill>}
        {unreviewed > 0 && <Pill tone="plain">{`${unreviewed} not reviewed`}</Pill>}
        <button type="button" className="btn btn-quiet" disabled={busy} onClick={checkAgain} aria-label={`Check ${server.name} again`}>
          Check again
        </button>
        <button type="button" className="btn btn-quiet" onClick={() => setRemoving(true)} aria-expanded={removing}>
          Remove…
        </button>
      </div>
      <Facts
        rows={[
          ["Address", <span className="code">{server.url}</span>],
          ["Where it runs", localitiesText([server.locality])],
          ["It calls itself", `${server.label} (its own words, not verified)`],
          ["Protocol", server.protocol_version],
          ["Added", localTime(server.added_at_ms)],
          ["Last checked", server.checked_at_ms ? localTime(server.checked_at_ms) : "not yet"],
        ]}
      />
      {server.tools.length > 0 ? (
        <div className="tool-list">
          {server.tools.map((tool) => (
            <ToolRow key={`${tool.tool_id}-${tool.digest}`} server={server} tool={tool} onChanged={onChanged} />
          ))}
        </div>
      ) : (
        <p className="muted">It lists no tool.</p>
      )}
      {removing && (
        <div className="stack" role="group" aria-label={`Remove the tool server ${server.name}`}>
          <p className="small">Delego stops using this server: agents can no longer call its tools. Adding it again means reviewing its tools again.</p>
          <div className="row">
            <button type="button" className="btn btn-quiet" onClick={() => setRemoving(false)}>
              Keep it
            </button>
            <button type="button" className="btn" onClick={remove}>
              Remove the server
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

function AddToolServer({ onAdded }: { onAdded: (outcome: string) => void }) {
  const [open, setOpen] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [form, setForm] = useState({ name: "", url: "" });
  const set = (name: keyof typeof form) => (event: { target: { value: string } }) => setForm((f) => ({ ...f, [name]: event.target.value }));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setProblem(null);
    call<{ server: ToolServerView }>("tool_server_add", { name: form.name.trim(), url: form.url.trim() })
      .then((answer) => {
        const server = answer.body.server;
        setOpen(false);
        setForm({ name: "", url: "" });
        onAdded(`Added ${server.name}: ${plural(server.tools.length, "tool")} listed, ${waitingLine(server)}.`);
      })
      .catch((error: unknown) => setProblem(`Not added: ${describe(error)}`));
  };
  if (!open) {
    return (
      <button type="button" className="btn" onClick={() => setOpen(true)}>
        <Glyph icon={Plus} />
        Add a tool server
      </button>
    );
  }
  return (
    <form className="card" onSubmit={submit} aria-label="Add a tool server">
      <h3 className="block-title">Add a tool server</h3>
      <div className="assign-cols">
        <label className="field">
          <span>Name (an id you choose)</span>
          <input value={form.name} onChange={set("name")} required maxLength={16} />
        </label>
        <label className="field">
          <span>Address (https://…)</span>
          <input value={form.url} onChange={set("url")} required maxLength={2048} />
        </label>
      </div>
      <p className="small muted">The name is lowercase letters, digits and -, at most 16; it becomes part of each tool's id. Delego connects to the address once to list its tools; adding it opens a Windows confirmation outside this window. A server's owner may have terms of use: read them before you add it.</p>
      <div className="row form-foot">
        <button type="button" className="btn btn-quiet" onClick={() => setOpen(false)}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary">
          Add the server
        </button>
      </div>
      {problem && <p role="alert">{problem}</p>}
    </form>
  );
}

/** Tool servers (M5 T5.12, ux.md §5.6): remote servers, each tool reviewed before an agent may use it. */
export function ToolServers() {
  const listing = usePolled<{ servers: ToolServerView[] }>("tool_server_list");
  const [outcome, setOutcome] = useState<string | null>(null);
  const changed = (text: string) => {
    setOutcome(text);
    listing.reload();
  };
  const servers = listing.value?.servers ?? [];
  return (
    <div className="stack">
      <p className="muted">
        <Glyph icon={ShieldCheck} size={14} /> A tool server offers tools to agents over MCP. You add it and Delego lists its tools; an agent may use a tool only after you review it, and only through a skill that requests it. Every call is still decided by your rules.
      </p>
      {listing.problem && <p role="alert">{`The tool servers could not be read: ${listing.problem}`}</p>}
      {servers.map((server) => (
        <ServerCard key={server.server_id} server={server} onChanged={changed} />
      ))}
      {listing.value && servers.length === 0 && <p className="muted">No tool server yet.</p>}
      {outcome && (
        <p className="small" role="status">
          {outcome}
        </p>
      )}
      <AddToolServer onAdded={changed} />
      <div className="later-box">
        <p>
          <Glyph icon={Wrench} size={14} /> Local tool servers, programs on this computer, are not available yet: they would run with your own rights, and how Delego contains them is not decided yet (ADR-028).
        </p>
      </div>
    </div>
  );
}
