// Which compete run's card a chat shows (components/Chat/CompeteStrip.tsx).
import type { CompeteRun } from "./types.ts";

/** Open and applied runs, one seen to end, and one stopped or failed with candidates: that one was gone after a reload,
 * finished candidates' changes and all. `closed`: the user shut its card before the reload, which only an ended run remembers. */
export function competeShown(run: CompeteRun, heard: boolean, closed: boolean): boolean {
  if (run.status === "armed" || run.status === "running" || run.status === "ranked" || run.status === "applied" || heard) return true;
  return run.candidates.length > 0 && !closed;
}
