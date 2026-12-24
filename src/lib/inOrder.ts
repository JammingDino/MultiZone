type Change<T> = Partial<T> | ((now: T) => Partial<T>);

/**
 * Saves sent one at a time, in the order they were asked for: sent together, an older one could arrive last and win.
 * While one is out, a newer one for the same fields takes the place of the one waiting, so typing sends only its last words.
 */
export function inOrder<T extends object>(send: (change: Change<T>) => Promise<void>): (change: Change<T>) => Promise<void> {
  let last: Promise<unknown> = Promise.resolve();
  let waiting: { change: Change<T>; saved: Promise<void> } | null = null;
  const fields = (c: Change<T>) => (typeof c === "function" ? null : Object.keys(c).sort().join());
  return (change) => {
    if (waiting && fields(change) !== null && fields(change) === fields(waiting.change)) {
      waiting.change = change;
      return waiting.saved;
    }
    const mine: { change: Change<T>; saved: Promise<void> } = { change, saved: last.then(() => { if (waiting === mine) waiting = null; return send(mine.change); }) };
    waiting = mine;
    last = mine.saved.catch(() => {});
    return mine.saved;
  };
}
