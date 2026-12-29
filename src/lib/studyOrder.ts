/**
 * A sitting's cards or questions after the set changed elsewhere: ones made since (not in `known`) go to the end when
 * `add`, deleted ones drop out, and `pos` stays on the one the person was on. The same `order` when nothing changed.
 */
export function keepPlace(order: string[], pos: number, known: ReadonlySet<string>, ids: string[], add = true): { order: string[]; pos: number } {
  const live = new Set(ids);
  const kept = order.filter((id) => live.has(id));
  const made = add ? ids.filter((id) => !known.has(id)) : [];
  if (!made.length && kept.length === order.length) return { order, pos };
  const next = [...kept, ...made], at = next.indexOf(order[pos]!);
  return { order: next, pos: at >= 0 ? at : Math.max(0, Math.min(next.length - 1, order.slice(0, pos).filter((id) => live.has(id)).length)) };
}

/** A question's record before the sitting that starts now or is under way: an answer on screen isn't part of it. */
export function recordBefore(q: { attempts: number; wrong: number; lastChoice: number | null; answerIndex: number }, onScreen: boolean) {
  const now = onScreen && q.lastChoice !== null ? 1 : 0;
  return { attempts: q.attempts - now, wrong: q.wrong - (now && q.lastChoice !== q.answerIndex ? 1 : 0) };
}
