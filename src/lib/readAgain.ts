/**
 * Lists the page keeps, read again until they come. While the stream is up no reconnect reads them, so one that failed stayed
 * as it was. With the computer out of reach (`offline`) nothing is asked: the reconnect reads them all.
 */
export function createReads(offline: () => boolean, tries = 8) {
  const latest = new Map<string, object>();
  /** Settles when the first try has. `ask` fails by rejecting or answering `false`; a later read of the same `key` takes over. */
  return function read(key: string, ask: () => Promise<unknown>): Promise<void> {
    const mine = {};
    latest.set(key, mine);
    let n = 0;
    const failed = () => {
      // shortcut: about two minutes of trying, as an older computer may not have the list at all; then the next reconnect reads it.
      if (n < tries) setTimeout(() => { if (latest.get(key) === mine && !offline()) void go(); }, Math.min(30_000, 1000 * 2 ** n++));
    };
    const go = () => ask().then((came) => { if (came === false) failed(); }, failed);
    return go();
  };
}
