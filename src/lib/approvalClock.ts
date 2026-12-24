/**
 * How long each waiting approval has left, shared from the queue's own reads (no second poll).
 *
 * A call denies itself when the time runs out, so the chat's card must say how long is left once the top bar stops saying it.
 * The bar's `refresh` records a deadline per approval key; a card reads only its own key.
 */
import { useRef, useSyncExternalStore } from "react";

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

/** The soonest deadline among approval keys (one a line). */
export function soonest(keys: string, of: ReadonlyMap<string, number | null> = deadlines): number | null | undefined {
  const all = keys.split("\n").map((k) => of.get(k)), timed = all.filter((d): d is number => typeof d === "number");
  return timed.length ? Math.min(...timed) : all.includes(null) ? null : undefined;
}

/** How long approval `key` has left, in words; "" with no limit, or none known yet. */
export function leftOf(key: string): string {
  const at = soonest(key);
  return typeof at === "number" ? waitText(at, Date.now()) : "";
}

/** The deadline for one approval key, or the soonest of several; re-renders only on a real change. */
export function useDeadline(keys: string): number | null | undefined {
  return useSyncExternalStore(subscribe, () => soonest(keys));
}

let answered = -Infinity;
/** True for a moment after request `id` appears or another is answered, when a press is not yet meant for it. False: the press counts as an answer. */
export function useJustShown(id: string | number): () => boolean {
  const since = useRef({ id, at: performance.now() });
  if (since.current.id !== id) since.current = { id, at: performance.now() };
  return () => {
    const now = performance.now();
    if (now - Math.max(since.current.at, answered) < 400) return true;
    answered = now;
    return false;
  };
}
