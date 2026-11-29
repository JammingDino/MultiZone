// A settings row is stored whole, so changing one field is: read the row as it is
// stored now, apply the change, store the result. Two rules keep that safe:
// - only the change goes over the stored row, never this page's copy of it. A page
//   that missed an update (a browser tab left open while the app restarted, a
//   change made from the phone or the API) would otherwise write its stale copy
//   back over the newer settings;
// - one write at a time, so two quick changes from one page both land.
let queue: Promise<unknown> = Promise.resolve();

export function patchRow<T>(
  read: () => Promise<T>,
  change: (stored: T) => T,
  write: (next: T) => Promise<void>,
): Promise<T> {
  const run = queue.then(async () => {
    const next = change(await read());
    await write(next);
    return next;
  });
  queue = run.catch(() => {});
  return run;
}
