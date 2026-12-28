import { useCallback, useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { whenSeen } from "../../lib/appActivity";
import * as api from "../../lib/tauri";
import { useToday } from "../../lib/today";
import { weekLines, type WeekSummary } from "../../lib/goals";

const ARROW = "rounded p-1.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)] hover:bg-[var(--color-panel-hover)] disabled:opacity-30 coarse:flex coarse:h-11 coarse:w-11 coarse:items-center coarse:justify-center";

/** "This week" for all goals, or for one goal: numbers only, arrows to earlier weeks. */
export function GoalWeek({ goal }: { goal?: string }) {
  const [week, setWeek] = useState<string | undefined>();
  const [s, setS] = useState<WeekSummary | null>(null);
  const today = useToday(); // a new week begins
  const load = useCallback(() => { api.goalsWeek(week, goal).then(setS, () => {}); }, [week, goal]);
  useEffect(() => {
    load();
    const off = api.onGoalsChanged(whenSeen(load));
    return () => { void off.then((f) => f()); };
  }, [load, today]);
  if (!s) return null;
  const when = s.next === null && !week ? "This week" : `Week of ${new Date(s.from).toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
  const empty = s.finished + s.failed === 0;
  return (
    <section aria-label="This week" data-testid="goal-week" className="rounded-lg border border-[var(--color-border)] py-2 pl-3 pr-2">
      <div className="flex items-center gap-0.5">
        <h2 className="flex-1 text-sm font-medium">{when}</h2>
        <button type="button" className={ARROW} aria-label="Earlier week" onClick={() => setWeek(s.prev)}><ChevronLeft size={16} /></button>
        <button type="button" className={ARROW} aria-label="Later week" disabled={!s.next} onClick={() => setWeek(s.next ?? undefined)}><ChevronRight size={16} /></button>
      </div>
      {empty && !s.open && !s.cardsWaiting
        ? <p className="pb-1 pr-1 text-xs text-[var(--color-text-muted)]">Nothing finished {s.next === null && !week ? "yet this week" : "this week"}.</p>
        : <ul className="space-y-0.5 pb-1 pr-1 text-xs text-[var(--color-text-muted)]">{weekLines(goal ? { ...s, cardsWaiting: 0 } : s).map((l) => <li key={l}>{l}</li>)}</ul>}
    </section>
  );
}
