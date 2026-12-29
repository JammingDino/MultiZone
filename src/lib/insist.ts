const KEY = "mz.reloadedForPart";
const real = {
  reached: () => fetch("/", { cache: "no-store", signal: AbortSignal.timeout?.(8000) }).then((r) => r.ok, () => false),
  wait: () => new Promise<void>((done) => setTimeout(done, 2000)),
  /** Loads the page again, unless that was just done for this. */
  again: () => {
    if (Date.now() - Number(sessionStorage.getItem(KEY) ?? 0) < 60_000) return false;
    sessionStorage.setItem(KEY, String(Date.now()));
    location.reload();
    return true;
  },
};

let away = false;
const told = new Set<() => void>();
const setAway = (now: boolean) => { if (away !== now) { away = now; told.forEach((f) => f()); } };
/** Is a file being waited for because nothing answers where the page came from? */
export const unanswered = () => away;
export const onAway = (f: () => void) => { told.add(f); return () => { told.delete(f); }; };

/**
 * Fetch a screen's own file, and don't give up over a bad link: a failed one took the whole app off the page for good, as
 * React keeps the failure. Out of reach, it waits. In reach and still not there, the page is loaded again (drafts are kept
 * on the device): the computer was updated since, or the browser remembers the failure, as Chromium does.
 * For a page that came over a network; the app's own window has its files at hand.
 */
export async function insist<T>(load: () => Promise<T>, on = real): Promise<T> {
  for (;;) {
    try {
      const it = await load();
      setAway(false);
      return it;
    } catch (e) {
      const there = await on.reached();
      setAway(!there);
      if (!there) { await on.wait(); continue; }
      try { return await load(); } catch { /* there, but not this file */ }
      if (!on.again()) throw e;
      return new Promise(() => {}); // the page is going
    }
  }
}
