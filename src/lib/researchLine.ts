import type { ResearchRun } from "./types";

type Run = Pick<ResearchRun, "status" | "searches" | "fetches" | "maxSearches" | "maxFetches" | "stopReason">;

const live = (r: Run) => r.status === "queued" || r.status === "running";
const many = (n: number, one: string, other: string) => `${n} ${n === 1 ? one : other}`;

/** Why a run required to spend its budget answered early (`researchRequirement`, 4 Dec review). */
const VALVES: Record<string, string> = {
  dry: "searches stopped finding new pages",
  nudges: "it kept answering after 8 reminders",
  limit: "the turn ran out of steps",
};

/**
 * Live: "searches 3/8 · pages 2/6", the same line the run's tool results carry. Finished: what it used,
 * "used 2 searches · 5 pages" (3 Dec review): the budget is a cap, so 2/20 on a done run read as unfinished.
 * A run that answered again without spending (`stuck`) answered, not failed (5 Dec call): no "stopped at".
 */
export const budgetLine = (r: Run) => {
  const counts = `searches ${r.searches}/${r.maxSearches} · pages ${r.fetches}/${r.maxFetches}`;
  if (live(r)) return counts;
  if (r.stopReason?.startsWith("failed:")) return `could not start: ${r.stopReason.slice(7).trim()}`;
  if (r.stopReason === "stuck") return `answered without using the rest of its budget (${counts})`;
  const why = r.stopReason && VALVES[r.stopReason];
  return why ? `stopped at ${counts}: ${why}` : `used ${many(r.searches, "search", "searches")} · ${many(r.fetches, "page", "pages")}`;
};

/**
 * What a run with no search yet is waiting on, from events the chat already has: the provider queue note,
 * a request with no first token, then a plan not yet made. Null once it has searched or read anything.
 */
export function researchWait(
  r: Pick<ResearchRun, "status" | "searches" | "fetches" | "subQuestions" | "parts">,
  queuedProvider: string | undefined,
  awaitingFirstToken: boolean,
): string | null {
  if (r.status !== "running" || r.searches > 0 || r.fetches > 0 || r.parts?.length) return null;
  if (queuedProvider) return `Waiting for ${queuedProvider}…`;
  if (awaitingFirstToken) return "Waiting for the model…";
  return r.subQuestions.length === 0 ? "Planning searches…" : null;
}
