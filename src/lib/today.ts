import { useEffect, useState } from "react";
import { appActivity, onAppActivity } from "@/lib/appActivity";
import { usePoll } from "@/lib/usePoll";

/** The day, and how far the clock is from UTC: another one after midnight, and after a journey. */
const dayNow = () => { const d = new Date(); return `${d.toDateString()} ${d.getTimezoneOffset()}`; };
let day = dayNow(), timer: number | undefined;
const watching = new Set<() => void>();
const look = () => {
  if (appActivity().hidden || day === dayNow()) return;
  day = dayNow();
  for (const f of [...watching]) f();
};
onAppActivity(look);

/** Calls `f` within a minute of the day turning over (or the time zone), or when a hidden window comes back to a new one. */
export function onNewDay(f: () => void): () => void {
  watching.add(f);
  timer ??= window.setInterval(look, 60_000);
  return () => {
    watching.delete(f);
    if (!watching.size) { window.clearInterval(timer); timer = undefined; }
  };
}

/** Now, as far as "Today" and "tomorrow 09:00" go: it changes, and draws again, when the day does. */
export function useToday(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => onNewDay(() => setNow(Date.now())), []);
  return now;
}

/** Draws again each minute, so "just now" gets older on a page where nothing else happens. */
export function useMinute(on = true) {
  const tick = useState(0)[1];
  usePoll(() => tick((n) => n + 1), 60_000, on);
}
