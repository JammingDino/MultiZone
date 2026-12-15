type Indexed = { map: Map<string, { item: unknown; at: number }> };
const cache = new WeakMap<readonly unknown[], Indexed>();

function index<T extends { id: string }>(list: readonly T[]) {
  let i = cache.get(list);
  if (!i) cache.set(list, (i = { map: new Map(list.map((item, at) => [item.id, { item, at }])) }));
  return i.map as Map<string, { item: T; at: number }>;
}

/**
 * `list.find((x) => x.id === id)` without the walk. Every message on screen asks for its chat on every store change:
 * with 10,000 chats that was 10,000 comparisons per message per streamed token. The store's arrays are replaced, never
 * mutated, so one map per array is enough.
 */
export function byId<T extends { id: string }>(list: readonly T[] | undefined, id: string | null | undefined): T | undefined {
  return list && id ? index(list).get(id)?.item : undefined;
}

/** `list.findIndex((x) => x.id === id)`, likewise. */
export function indexOfId(list: readonly { id: string }[] | undefined, id: string | null | undefined): number {
  return (list && id ? index(list).get(id)?.at : undefined) ?? -1;
}

/**
 * `next`, with every row that says the same as before kept as the old object, and the old list itself when nothing
 * changed: a re-read that finds nothing new then redraws nothing. Rows are flat (strings, numbers, booleans).
 */
export function reuseRows<T extends { id: string }>(prev: T[] | undefined, next: T[]): T[] {
  if (!prev?.length) return next;
  let same = prev.length === next.length;
  const out = next.map((row, i) => {
    const old = prev[i]?.id === row.id ? prev[i] : byId(prev, row.id);
    if (!old || !sameRow(old, row)) { same = false; return row; }
    if (old !== prev[i]) same = false;
    return old;
  });
  return same ? prev : out;
}

function sameRow<T extends object>(a: T, b: T): boolean {
  const keys = Object.keys(b) as (keyof T)[];
  return keys.length === Object.keys(a).length && keys.every((k) => Object.is(a[k], b[k]));
}

/** The value under `id` in `map` replaced by `next`, or the same map when it already says that. For small nested reads (checkpoints, tags), where `reuseRows` can't compare. */
export function putIfNew<T>(map: Record<string, T>, id: string, next: T): Record<string, T> {
  return id in map && JSON.stringify(map[id]) === JSON.stringify(next) ? map : { ...map, [id]: next };
}
