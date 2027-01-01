// Up to when each chat with a card on a board has been read, kept on this device: later than that, its card says "New answer".
const KEY = "multizone.grid.seen";
let seen: Record<string, number> | null = null;
export const seenOf = (): Record<string, number> => { if (!seen) { try { seen = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {}; } catch { seen = {}; } } return seen!; };
export const saveSeen = () => { try { localStorage.setItem(KEY, JSON.stringify(seenOf())); } catch { /* private window */ } };

/** What moved on in a chat on screen has been read, whether or not its board is open: on a phone it never is. */
export function seeShown(chats: { id: string; updatedAt: number }[], shown: (chat: string) => boolean) {
  const at = seenOf();
  let more = false;
  for (const c of chats) if (at[c.id] < c.updatedAt && shown(c.id)) { at[c.id] = c.updatedAt; more = true; }
  if (more) saveSeen();
}
