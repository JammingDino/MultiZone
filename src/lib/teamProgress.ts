import type { ResearchRun } from "./types";

type Part = Pick<ResearchRun, "status" | "searches" | "fetches" | "maxSearches" | "maxFetches">;

/** How far a team's parts have got, 0–1: a finished part counts whole, a live one by the share of its budget spent. */
export function teamProgress(parts: Part[]): number {
  if (parts.length === 0) return 0;
  const each = parts.map((p) => {
    if (p.status !== "queued" && p.status !== "running") return 1;
    const max = p.maxSearches + p.maxFetches;
    return max > 0 ? Math.min(1, (p.searches + p.fetches) / max) : 0;
  });
  return each.reduce((a, b) => a + b, 0) / parts.length;
}
