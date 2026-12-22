import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

// M3 T3.6a (ADR-032, ux.md §2, §6): the shared pieces every screen is built from. The four
// voices stay visually distinct: the person's words, model text (labelled, never with
// controls), Delego's cards drawn from Core's records (the only place with actions that change
// state), and untrusted text (quoted, never obeyed).

/** An icon, always hidden from assistive technology: the text next to it carries the meaning. */
export function Glyph({ icon: Icon, size = 16 }: { icon: LucideIcon; size?: number }) {
  return <Icon size={size} strokeWidth={1.75} aria-hidden="true" focusable="false" />;
}

export type Tone = "plain" | "live" | "auth" | "warn" | "bad" | "ok";

/** A short state label; colour is never the only signal, the words carry it. */
export function Pill({ tone, children }: { tone: Tone; children: ReactNode }) {
  return <span className={`pill pill-${tone}`}>{children}</span>;
}

/** A place or feature on the roadmap, not built yet (ux.md §7: nothing simulated looks real). */
export function Planned({ when }: { when: string }) {
  return <span className="planned">{`Planned · ${when}`}</span>;
}

/** Delego's voice: a card drawn from Core's record. Only these carry actions. */
export function DelegoCard({
  label,
  icon,
  tone = "plain",
  aside,
  actions,
  children,
}: {
  label: string;
  icon: LucideIcon;
  tone?: Tone;
  aside?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <section className={`dcard dcard-${tone}`} aria-label={label}>
      <header className="dcard-head">
        <span className="dcard-by">
          <Glyph icon={icon} size={14} />
          Delego
        </span>
        <span className="dcard-label">{label}</span>
        {aside && <span className="dcard-aside">{aside}</span>}
      </header>
      {children && <div className="dcard-body">{children}</div>}
      {actions && <footer className="dcard-act">{actions}</footer>}
    </section>
  );
}

/** Text a model wrote: shown as text, labelled, never given controls. */
export function ModelText({ children }: { children: ReactNode }) {
  return (
    <div className="model-text">
      <span className="written">written by the model</span>
      {children}
    </div>
  );
}

/** Text Delego cannot vouch for (inbox, tool output): quoted, never followed. */
export function Untrusted({ source, children }: { source: string; children: ReactNode }) {
  return (
    <blockquote className="untrusted">
      <span className="untrusted-k">{`${source} · not verified`}</span>
      {children}
    </blockquote>
  );
}

/** The same marking in a table's cell, in Delego's words only (M9 T9.9). A quote in a cell is left
 * out of the cell's accessible name, so a screen reader would not say it: this is no quote. */
export function UntrustedMark({ source, children }: { source: string; children: string }) {
  return (
    <span className="untrusted">
      <span className="untrusted-k">{`${source} · not verified`}</span>
      <span>{children}</span>
    </span>
  );
}

/** Label and value pairs. */
export function Facts({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="facts">
      {rows.map(([label, value]) => (
        <div key={label} className="fact">
          <dt>{label}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** A limit and how much of it is used; the numbers are always written out. */
export function Meter({ label, used, limit }: { label: string; used: number; limit: number | undefined }) {
  const share = limit && limit > 0 ? Math.min(100, Math.round((used / limit) * 100)) : 0;
  return (
    <div className="meter-row">
      <div className="meter-top">
        <span>{`${label}: ${used.toLocaleString()} of ${limit === undefined ? "?" : limit.toLocaleString()}`}</span>
      </div>
      <div className="meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={limit ?? 0} aria-valuenow={used}>
        <span style={{ width: `${share}%` }} />
      </div>
    </div>
  );
}

/** The heading of a place: what it is, and the actions that belong to it. */
export function PageHead({
  id,
  title,
  lead,
  children,
}: {
  id?: string;
  title: string;
  lead?: string;
  children?: ReactNode;
}) {
  return (
    <header className="page-head">
      <div>
        <h2 id={id} className="page-title">
          {title}
        </h2>
        {lead && <p className="lead">{lead}</p>}
      </div>
      {children && <div className="page-actions">{children}</div>}
    </header>
  );
}
