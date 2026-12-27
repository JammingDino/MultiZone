import type { RestoreReport } from "./types.ts";

/** "3 restored, 1 conflict": files by what became of them. A rewind reports a file once per turn that changed it, newest
 * first: it counts once, as left by the oldest step that did anything, unless one left it as found. */
export function restoreSummary(reports: RestoreReport[]): string {
  const became = new Map<string, string>();
  for (const f of reports.flatMap((r) => r.files)) {
    const was = became.get(f.path);
    if (was === undefined || (f.outcome !== "unchanged" && was !== "conflict" && was !== "skipped")) became.set(f.path, f.outcome);
  }
  if (became.size === 0) return "Nothing to change.";
  const counts = new Map<string, number>();
  for (const outcome of became.values()) counts.set(outcome, (counts.get(outcome) ?? 0) + 1);
  return [...counts].map(([outcome, n]) => `${n} ${outcome}`).join(", ");
}
