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
