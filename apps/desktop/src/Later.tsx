import { PageHead, Planned } from "./ui";

// M3 T3.6a, T3.6b: places the rail lists before the task that builds them. Each says what it will hold
// and which task builds it (ux.md §4, §9); none shows invented data.

const LATER: Record<string, { title: string; lead: string; when: string; holds: string[] }> = {
  workflows: {
    title: "Workflows",
    lead: "Agents chained by exact, checked artifacts and your approvals.",
    when: "M4–M5",
    holds: [
      "M4: hand a checked report from one agent to another, from the task page",
      "M5: workflow definitions and schedules; a workflow creates ordinary tasks",
    ],
  },
  connections: {
    title: "Connections",
    lead: "The parts Delego works with: models, tools, tool servers and accounts.",
    when: "T3.7, M4, M5",
    holds: [
      "T3.7: models with their qualification per capability, and the tool catalogue (effect, origin, review, usage)",
      "M4: accounts Delego may act on",
      "M5: MCP tool servers, remote first; local ones after ADR-028",
    ],
  },
  library: {
    title: "Library",
    lead: "What agents may read and what they gave back.",
    when: "T3.7",
    holds: [
      "Reports with their versions, producing run and evidence",
      "Documents added through the Windows file dialog, each with a class you choose",
      "Memory arrives with M5",
      "Until then, recent reports are in the Control room",
    ],
  },
  activity: {
    title: "Activity",
    lead: "Every decision across all work, as Core recorded it.",
    when: "a later task",
    holds: [
      "Needs a Core query over all streams; not scheduled yet",
      "Until then, each run's timeline is on its page, and `ctl events verify` checks a run's chain",
    ],
  },
};

export function LaterPlace({ name }: { name: string }) {
  const later = LATER[name];
  if (!later) {
    return null;
  }
  return (
    <section className="page" aria-labelledby="later-title">
      <PageHead id="later-title" title={later.title} lead={later.lead}>
        <Planned when={later.when} />
      </PageHead>
      <div className="later-box">
        <ul>
          {later.holds.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      </div>
    </section>
  );
}
