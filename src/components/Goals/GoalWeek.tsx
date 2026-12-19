import { useCallback, useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import * as api from "../../lib/tauri";
import { weekLines, type WeekSummary } from "../../lib/goals";

const ARROW = "rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-30 coarse:p-2";

/** "This week" for all goals, or for one goal: numbers only, arrows to earlier weeks. */
export function GoalWeek({ goal }: { goal?: string }) {
  const [week, setWeek] = useState<string | undefined>();
  const [s, setS] = useState<WeekSummary | null>(null);
  const load = useCallback(() => { api.goalsWeek(week, goal).then(setS, () => setS(null)); }, [week, goal]);
  useEffect(() => {
    load();
    const off = api.onGoalsChanged(load);
    return () => { void off.then((f) => f()); };
  }, [load]);
  if (!s) return null;
  const when = s.next === null && !week ? "This week" : `Week of ${new Date(s.from).toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
  const empty = s.finished + s.failed === 0;
  return (
    <section aria-label="This week" data-testid="goal-week" className="rounded-lg border border-[var(--color-border)] px-3 py-2">
      <div className="flex items-center gap-1">
        <button type="button" className={ARROW} aria-label="Earlier week" onClick={() => setWeek(s.prev)}><ChevronLeft size={14} /></button>
        <h2 className="flex-1 text-xs font-medium">{when}</h2>
        <button type="button" className={ARROW} aria-label="Later week" disabled={!s.next} onClick={() => setWeek(s.next ?? undefined)}><ChevronRight size={14} /></button>
      </div>
      {empty && !s.open && !s.cardsWaiting
        ? <p className="px-1 pb-1 text-xs text-[var(--color-text-muted)]">Nothing finished {s.next === null && !week ? "yet this week" : "this week"}.</p>
        : <ul className="space-y-0.5 px-1 pb-1 text-xs text-[var(--color-text-muted)]">{weekLines(s).map((l) => <li key={l}>{l}</li>)}</ul>}
    </section>
  );
}
