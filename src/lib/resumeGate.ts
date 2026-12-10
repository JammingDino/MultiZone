/**
 * Whether coming back to the window should re-read what it shows. Only after a real absence: the page being hidden for a
 * few seconds (a locked or backgrounded phone), not a tab switch or a window focus, each of which fired a full catch-up
 * (the chat list and the open chat, read again) on the desktop too. One catch-up at a time.
 */
export function createResumeGate(minAwayMs = 3000, now: () => number = Date.now) {
  let hiddenAt = 0;
  let busy = false;
  return {
    hidden() { if (!hiddenAt) hiddenAt = now(); },
    /** True when the page is back after long enough and no catch-up is already running. */
    visible(): boolean {
      const away = hiddenAt ? now() - hiddenAt : 0;
      hiddenAt = 0;
      return away >= minAwayMs && !busy;
    },
    /** Run `job` as the catch-up; a second `visible()` during it answers false. */
    async run(job: () => Promise<void>) { busy = true; try { await job(); } finally { busy = false; } },
  };
}
