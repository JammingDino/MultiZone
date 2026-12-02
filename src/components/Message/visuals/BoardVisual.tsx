import { StickyNote, Users, TriangleAlert } from "lucide-react";
import { DiffView } from "@/components/common/DiffView";
import { parseUnified } from "@/lib/unifiedDiff";
import { Shaped } from "./Shaped";

/**
 * Family 10 — the team board (0.13.2).
 *
 * The team's shared view: who is working, which files each has edited, and the
 * notes — including the conflicts and rebases the edit tools post (0.23.3).
 *
 * Agents are tinted by name so the same agent is the same colour across edits
 * and notes, which is what makes a board readable at a glance rather than
 * something to be read line by line.
 */

const KIND_TONE: Record<string, string> = {
  decision: "text-violet-400",
  blocked: "text-[var(--color-danger)]",
  done: "text-emerald-400",
  conflict: "text-amber-400",
  rebased: "text-[var(--color-text-muted)]",
  note: "text-[var(--color-text-muted)]",
};

export function BoardVisual({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  if (name === "post_note") {
    const kind = str(args?.kind) || "note";
    return (
      <Frame icon={StickyNote} title="Posted to the board" count={kind}>
        <div className="px-2 py-1.5">
          <div className={`text-[11px] leading-relaxed ${KIND_TONE[kind] ?? ""}`}>
            {str(args?.text)}
          </div>
          <div className="mt-1 text-[10px] text-[var(--color-text-muted)]">
            {str(result.note)}
          </div>
        </div>
      </Frame>
    );
  }

  // team_status — the whole board.
  const agents = Array.isArray(result.agents) ? (result.agents as any[]) : [];
  const edits = Array.isArray(result.recent_edits) ? (result.recent_edits as any[]) : [];
  const board = Array.isArray(result.board) ? (result.board as any[]) : [];
  if (!agents.length && !edits.length && !board.length) {
    return <Shaped value={result} />;
  }

  return (
    <Frame
      icon={Users}
      title="Team"
      count={`${agents.length} agent${agents.length === 1 ? "" : "s"} · ${edits.length} file${
        edits.length === 1 ? "" : "s"
      } edited`}
    >
      {agents.length > 0 && (
        <div className="flex flex-wrap gap-1 border-b border-[var(--color-border)] px-2 py-1.5">
          {agents.map((a, i) => (
            <span
              key={i}
              className="rounded px-1.5 py-0.5 text-[10px]"
              style={tint(str(a.agent))}
              title={str(a.role)}
            >
              {str(a.agent)}
              {str(a.role) === "lead" ? " · lead" : ""}
            </span>
          ))}
        </div>
      )}

      {edits.length > 0 && (
        <div className="border-b border-[var(--color-border)] px-2 py-1.5">
          <Label>Recent edits</Label>
          {edits.map((e, i) => (
            <div key={i} className="flex items-baseline gap-2 py-0.5 text-[11px]">
              <span className="min-w-0 flex-1 truncate font-mono text-[var(--color-text)]" title={str(e.path)}>
                {str(e.path)}
              </span>
              <Agent name={str(e.agent)} />
              <span className="shrink-0 text-[10px] text-[var(--color-text-muted)]">
                {typeof e.minutes_ago === "number" ? `${e.minutes_ago}m` : ""}
              </span>
            </div>
          ))}
        </div>
      )}

      {board.length > 0 && (
        <div className="max-h-[220px] overflow-auto px-2 py-1.5">
          <Label>Board</Label>
          {board.map((n, i) => (
            <div key={i} className="py-0.5 text-[11px]">
              <span className="mr-1.5 text-[10px] text-[var(--color-text-muted)]">
                {typeof n.minutes_ago === "number" ? `${n.minutes_ago}m` : ""}
              </span>
              <Agent name={str(n.from)} />{" "}
              <span className={KIND_TONE[str(n.kind)] ?? "text-[var(--color-text)]"}>
                {str(n.text)}
              </span>
            </div>
          ))}
        </div>
      )}
    </Frame>
  );
}

/**
 * An edit or write refused because someone else changed the same lines since
 * the agent read the file (0.23.3): who it was, and their change as a diff.
 */
export function ConflictRefusal({ record }: { record: Record<string, unknown> }) {
  const path = str(record.path);
  const theirs = str(record.their_change) ? parseUnified(path, str(record.their_change)) : null;
  return (
    <Frame icon={TriangleAlert} title="Edit conflict" count={str(record.changed_by) ? `with ${str(record.changed_by)}` : "teamwork"}>
      <div className="flex items-start gap-1.5 px-2 py-1.5">
        <TriangleAlert size={11} className="mt-0.5 shrink-0 text-amber-400" />
        <div className="min-w-0 text-[11px] leading-relaxed text-[var(--color-text)]">{str(record.error)}</div>
      </div>
      {theirs && (
        <div className="px-2 pb-1.5">
          <Label>Their change</Label>
          <DiffView diff={theirs} maxHeight="max-h-[220px]" />
        </div>
      )}
      {str(record.next) && (
        <div className="border-t border-[var(--color-border)] px-2 py-1 text-[10px] text-[var(--color-text-muted)]">
          {str(record.next)}
        </div>
      )}
    </Frame>
  );
}

function Frame({
  icon: Icon,
  title,
  count,
  children,
}: {
  icon: React.ComponentType<{ size?: number; className?: string }>;
  title: string;
  count: string;
  children: React.ReactNode;
}) {
  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)] bg-[var(--color-bg)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5 text-[11px]">
        <Icon size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <span className="text-[var(--color-text)]">{title}</span>
        <span className="ml-auto text-[10px] text-[var(--color-text-muted)]">{count}</span>
      </div>
      <div className="max-h-[320px] overflow-auto">{children}</div>
    </div>
  );
}

function Label({ children }: { children: React.ReactNode }) {
  return (
    <div className="mb-0.5 text-[10px] uppercase tracking-wide text-[var(--color-text-muted)]">
      {children}
    </div>
  );
}

/** The same agent is the same colour everywhere on the board. */
function Agent({ name }: { name: string }) {
  if (!name) return null;
  return (
    <span className="rounded px-1 py-0.5 text-[10px]" style={tint(name)}>
      {name}
    </span>
  );
}

function tint(name: string): React.CSSProperties {
  let hash = 0;
  for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  const hue = hash % 360;
  return {
    background: `hsl(${hue} 70% 50% / 0.15)`,
    color: `hsl(${hue} 70% 65%)`,
  };
}

function str(v: unknown): string {
  return typeof v === "string" ? v : "";
}
