/**
 * How long each waiting approval has left, shared from the queue's own reads (no second poll).
 *
 * A call denies itself when the time runs out, so the chat's card must say how long is left once the top bar stops saying it.
 * The bar's `refresh` records a deadline per approval key; a card reads only its own key.
 */
import { useSyncExternalStore } from "react";

/** Deadline in ms, or null when it waits until answered. A key not here: not known yet. */
const deadlines = new Map<string, number | null>();
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

/** The queue as just read: what is not in it any more is forgotten. */
export function recordDeadlines(queue: { key: string; expiresInSecs: number | null }[], now = Date.now()) {
  const keep = new Set(queue.map((i) => i.key));
  let changed = false;
  for (const k of [...deadlines.keys()]) if (!keep.has(k)) { deadlines.delete(k); changed = true; }
  for (const i of queue) {
    const d = i.expiresInSecs === null ? null : now + i.expiresInSecs * 1000;
    const had = deadlines.get(i.key);
    // A moving deadline only matters when it jumps (a re-asked call); read-to-read jitter is not a change.
    if (!deadlines.has(i.key) || (had === null) !== (d === null) || (had != null && d != null && Math.abs(had - d) > 1500)) { deadlines.set(i.key, d); changed = true; }
  }
  if (changed) emit();
}

export function formatRemaining(secs: number | null): string {
  if (secs === null) return "waiting for you";
  if (secs <= 0) return "expiring";
  if (secs < 60) return `${secs}s left`;
  return `${Math.floor(secs / 60)}m ${secs % 60}s left`;
}

/** What a card says about the wait: "" until known, "It waits until you answer." with no limit, else the time left. */
export function waitText(deadline: number | null | undefined, now: number): string {
  if (deadline === undefined) return "";
  if (deadline === null) return "It waits until you answer.";
  return formatRemaining(Math.max(0, Math.round((deadline - now) / 1000)));
}

const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };

/** The deadline for one approval key; re-renders only on a real change. */
export function useDeadline(key: string): number | null | undefined {
  return useSyncExternalStore(subscribe, () => deadlines.get(key));
}
