/**
 * The store keeps a dozen-plus maps keyed by chat id (`messagesByChat`,
 * `streamingByChat`, ...). A deleted chat's entries used to stay in all of them
 * for the life of the window, its whole message list included. This finds every
 * `*ByChat` map by name, so a map added later is covered without a list here.
 *
 * Takes the ids that were deleted, not the ids still alive: a chat list fetched
 * just before a new chat was created must not wipe that chat's fresh state.
 *
 * Returns only the maps that lost an entry, so an unchanged state stays
 * unchanged and nothing re-renders.
 */
export function pruneChatMaps(state: object, deleted: Set<string>, only?: readonly string[]): Record<string, Record<string, unknown>> {
  if (deleted.size === 0) return {};
  const changed: Record<string, Record<string, unknown>> = {};
  for (const [key, map] of Object.entries(state)) {
    if (!key.endsWith("ByChat") || (only && !only.includes(key)) || !map || typeof map !== "object" || Array.isArray(map)) continue;
    const gone = Object.keys(map).filter((id) => deleted.has(id));
    if (gone.length === 0) continue;
    const next = { ...(map as Record<string, unknown>) };
    for (const id of gone) delete next[id];
    changed[key] = next;
  }
  return changed;
}

/** What a chat reads again whenever it is opened (`loadMessages`), so it can be let go while no tab shows the chat. */
export const REREAD_ON_OPEN = ["messagesByChat", "checkpointsByChat", "turnChangesByChat", "reviewsByChat", "rewindByChat"] as const;
/** Chats read last that keep their messages though no tab shows them: going back to one of these draws it at once. */
export const KEEP_READ = 12;
/** What those may hold together, in bytes; the last few stay whatever they hold. */
export const KEEP_READ_BYTES = 150e6;
export const KEEP_READ_ALWAYS = 3;

const weighed = new WeakMap<object, number>();
/** About the memory a value read for a chat holds: its strings (two bytes a letter once one is beyond Latin-1), and a little per field. */
function weigh(v: unknown): number {
  if (typeof v === "string") return /[^\x00-\xff]/.test(v) ? v.length * 2 : v.length;
  if (!v || typeof v !== "object") return 0;
  let bytes = weighed.get(v);
  if (bytes === undefined) {
    bytes = 0;
    for (const x of Object.values(v)) bytes += 8 + weigh(x);
    weighed.set(v, bytes);
  }
  return bytes;
}

/** Of the chats read last (newest first), those that may stay: the last few, then as many as fit in `limit`. */
export function keepWithin(s: Record<(typeof REREAD_ON_OPEN)[number], Record<string, unknown>>, recent: readonly string[], limit = KEEP_READ_BYTES): string[] {
  let held = 0;
  return recent.filter((id, i) => {
    const size = REREAD_ON_OPEN.reduce((sum, key) => sum + weigh(s[key][id]), 0);
    if (i >= KEEP_READ_ALWAYS && held + size > limit) return false;
    held += size;
    return true;
  });
}

/**
 * Chats whose messages can be let go: read before, not open in any tab, not among the `recent` ones, and with nothing
 * live (an answer, a question or an approval) that its messages are needed for. Every chat opened in a long session
 * otherwise stayed in memory, tool output and all, until the window closed.
 */
export function chatsToForget(
  s: { messagesByChat: object; streamingByChat: Record<string, unknown>; perspectiveStreamsByChat: Record<string, object>; pendingApprovalByChat: Record<string, unknown[]>; questionsByChat: Record<string, unknown[]> },
  openTabs: readonly string[], recent: readonly string[],
): Set<string> {
  const keep = new Set([...recent, ...openTabs.map((t) => (t.startsWith("chat:") || t.startsWith("plan:") ? t.slice(5) : ""))]);
  return new Set(Object.keys(s.messagesByChat).filter((id) => !keep.has(id) && !s.streamingByChat[id]
    && !Object.keys(s.perspectiveStreamsByChat[id] ?? {}).length && !s.pendingApprovalByChat[id]?.length && !s.questionsByChat[id]?.length));
}

/**
 * The stream reducer copies every per-chat map it might touch, on every token.
 * This hands back the old map wherever the copy ended up with the same entries,
 * so a selector that reads a whole map (the sidebar's approvals, a pane's
 * messages) doesn't re-render the sidebar, pane and composer on every token.
 */
export function keepUnchangedMaps<P extends object>(state: object, patch: P): P {
  const out = { ...patch } as Record<string, unknown>;
  for (const [key, next] of Object.entries(patch)) {
    const prev = (state as Record<string, unknown>)[key];
    if (!prev || !next || typeof prev !== "object" || typeof next !== "object" || prev === next) continue;
    const keys = Object.keys(next);
    if (keys.length !== Object.keys(prev).length) continue;
    if (keys.every((k) => k in prev && (prev as Record<string, unknown>)[k] === (next as Record<string, unknown>)[k])) out[key] = prev;
  }
  return out as P;
}

type Queued = { chatId: string; zoneId: string | null; tool: string; arguments: string; diff: unknown; requestedAt: number };
type Held = { index: number; name: string; arguments: string; diff: unknown; zoneId?: string; requestedAt?: number };

/** The `index` of a card taken from the queue rather than from a stream event. */
export const FROM_QUEUE = -1;

/**
 * An approval asked before this window loaded never reached it as a stream
 * event, so its chat had no card, only the top bar's line about it (a phone
 * woken to a waiting call, a reload). This keeps the store in step with the
 * approvals queue: a card for every queued call the chat doesn't hold, and
 * those queue cards dropped once the queue no longer has them (answered
 * elsewhere, expired). Cards from stream events are left to their events, unless
 * the queue has a later call in their place, or they were held already when the
 * list was asked for (`before`) and are not on it: a computer that restarted sends no event for them. The queue's primary has a null
 * zoneId where the store's has none. Returns null when nothing changes.
 */
export function adoptQueuedApprovals<T extends Held>(byChat: Record<string, T[]>, queue: Queued[], before: Record<string, T[]> = {}): Record<string, T[]> | null {
  const queued = (chatId: string, zoneId?: string) => queue.some((a) => a.chatId === chatId && (a.zoneId ?? undefined) === zoneId);
  let next: Record<string, T[]> | null = null;
  for (const [chatId, list] of Object.entries(byChat)) {
    const kept = list.filter((p) => (p.index !== FROM_QUEUE && !before[chatId]?.includes(p)) || queued(chatId, p.zoneId));
    if (kept.length !== list.length) (next ??= { ...byChat })[chatId] = kept;
  }
  for (const a of queue) {
    const zoneId = a.zoneId ?? undefined;
    const held = (next ?? byChat)[a.chatId] ?? [];
    if (held.some((p) => p.zoneId === zoneId && (p.requestedAt ?? 0) >= a.requestedAt)) continue;
    next ??= { ...byChat };
    next[a.chatId] = [...held.filter((p) => p.zoneId !== zoneId), { index: FROM_QUEUE, name: a.tool, arguments: a.arguments, diff: a.diff, zoneId, requestedAt: a.requestedAt } as T];
  }
  return next;
}

/** Whether a sub-agent of chat `lead`, or one of theirs, waits for a yes: the lead stands still until it has it. A branch is not one. */
export function helperAsks(chats: ReadonlyArray<{ id: string; parentChatId?: string | null; initiatedByZoneId?: string | null }>, approvals: Record<string, unknown[]>, lead: string): boolean {
  const waits = Object.keys(approvals).filter((id) => approvals[id]?.length);
  if (!waits.length) return false;
  const of = new Map(chats.map((c) => [c.id, c]));
  return waits.some((id) => {
    for (let c = of.get(id), n = 0; c?.initiatedByZoneId && c.parentChatId && n < 20; c = of.get(c.parentChatId), n++)
      if (c.parentChatId === lead) return true;
    return false;
  });
}
