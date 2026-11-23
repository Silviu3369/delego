import { PageHead, Planned } from "./ui";

// M3 T3.6a, T3.6b, T3.7: places the rail lists before the task that builds them. Each says what it will hold
// and which task builds it (ux.md §4, §9); none shows invented data.

const LATER: Record<string, { title: string; lead: string; when: string; holds: string[] }> = {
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
