import type { UsageTrends } from "./types";

const DAY_MS = 86_400_000;

/** The local `YYYY-MM-DD` of `ms`, as the server keys its days. */
export const dayKey = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** Noon of the day the server says it is, or here: a phone abroad has another date than the computer whose days these are. */
export const noonOf = (today?: string) => (today ? new Date(`${today}T12:00`).getTime() : Date.now());

/** The last `n` days, oldest first. Counted from noon: 24 hours back from just after midnight skips the day the clocks went forward. */
export const lastDays = (n: number, now = Date.now()) => Array.from({ length: n }, (_, i) => dayKey(new Date(now).setHours(12) - (n - 1 - i) * DAY_MS));

/**
 * The weekly reading (in %) carried forward at the daily average (BT 6), at
 * the end of each day from today to the reset (as the weekly chart reads its
 * days), so the last point is the projected week.
 */
export function projection(t: Pick<UsageTrends[string], "weekly" | "dailyAvgPct">, now = Date.now()): { day: string; pct: number }[] {
  if (!t.weekly || t.dailyAvgPct === null) return [];
  const used = t.weekly.used * 100;
  const reset = t.weekly.resetsAt * 1000;
  // Today starts at the reading; its end-of-day point replaces it below unless the reset comes first.
  const out = [{ day: dayKey(now), pct: Math.round(used * 10) / 10 }];
  const today = new Date(now);
  for (let i = 1; ; i++) {
    const end = Math.min(new Date(today.getFullYear(), today.getMonth(), today.getDate() + i).getTime(), reset);
    if (end <= now) return out;
    const day = dayKey(end - 1);
    const pct = Math.round((used + (t.dailyAvgPct * (end - now)) / DAY_MS) * 10) / 10;
    if (day === out[out.length - 1].day) out[out.length - 1].pct = pct;
    else out.push({ day, pct });
    if (end >= reset) return out;
  }
}
