// Plan review wording and comparisons shared by the strip above the composer,
// the Plan panel and the transcript card (4 Dec evening review, BU).

/** The one approve label (BU 2): the strip and the panel used to say three
 *  different things for the same action. */
export function approveLabel(edited: boolean): string {
  return edited ? "Approve my version" : "Approve";
}

interface StepLike {
  id: string;
  step: string;
  intent?: string | null;
  detail?: string | null;
  acceptance?: string | null;
  files?: string[];
}
interface PlanLike {
  id: string;
  chatId: string;
  parentPlanId: string | null;
  status: string;
  createdAt: number;
}

/** The version a waiting plan revises: the chat's plan filed just before it,
 *  if that one was replaced or turned down (BU 3). */
export function previousVersion<P extends PlanLike>(tree: P[] | undefined, plan: P): P | null {
  const before = (tree ?? [])
    .filter((p) => p.chatId === plan.chatId && !p.parentPlanId && p.id !== plan.id && p.createdAt < plan.createdAt)
    .sort((a, b) => b.createdAt - a.createdAt)[0];
  return before && ["superseded", "rejected"].includes(before.status) ? before : null;
}

const norm = (t: string) => t.trim().toLowerCase().replace(/\s+/g, " ");
const body = (s: StepLike) =>
  JSON.stringify([norm(s.intent ?? ""), norm(s.detail ?? ""), norm(s.acceptance ?? ""), [...(s.files ?? [])].sort()]);

/** What a revision changed (BU 3): each new or changed step's mark by id, and
 *  the titles of the steps it dropped. A step is matched by its title; one
 *  reworded in place counts as changed. Null when nothing matches, since then
 *  it is a different plan rather than a revision. */
export function stepChanges(
  prev: StepLike[],
  next: StepLike[],
): { marks: Record<string, "new" | "changed">; removed: string[] } | null {
  const used = new Set<number>();
  const byTitle = next.map((s) => {
    const j = prev.findIndex((p, k) => !used.has(k) && norm(p.step) === norm(s.step));
    if (j >= 0) used.add(j);
    return j;
  });
  if (!byTitle.some((j) => j >= 0)) return null;
  const marks: Record<string, "new" | "changed"> = {};
  next.forEach((s, i) => {
    const j = byTitle[i];
    if (j >= 0) {
      if (body(prev[j]) !== body(s)) marks[s.id] = "changed";
    } else marks[s.id] = "new";
  });
  return { marks, removed: prev.filter((_, k) => !used.has(k)).map((p) => p.step) };
}
