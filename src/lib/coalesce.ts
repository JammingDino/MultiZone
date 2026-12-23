/**
 * Calls made close together share one `read`. A call made while a read is out gets another after it, so what changed
 * in between is never lost: every caller's promise is for a read that started after the call.
 */
export function coalesce(read: () => Promise<void>, wait = 50): () => Promise<void> {
  let next: Promise<void> | null = null, last: Promise<unknown> = Promise.resolve();
  return () => (next ??= last.then(() => new Promise((r) => setTimeout(r, wait))).then(() => {
    next = null;
    const run = read();
    last = run.catch(() => {});
    return run;
  }));
}
