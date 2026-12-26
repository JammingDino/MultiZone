/**
 * Chats deleted a moment ago with Undo still on offer (src-tauri/src/undelete.rs). The list no longer has them, but what was
 * typed there and not sent stays on this device until the time is over. Kept in storage too: closed meanwhile, the next
 * start lets go of it.
 */
const KEY = "ui.deletedChats";
const held = new Set<string>();
let over: (ids: Set<string>) => void = () => {};

const stored = (): string[] => { try { const v = JSON.parse(localStorage.getItem(KEY) ?? "[]"); return Array.isArray(v) ? v.filter((x) => typeof x === "string") : []; } catch { return []; } };
const store = (ids: string[]) => { try { if (ids.length) localStorage.setItem(KEY, JSON.stringify(ids)); else localStorage.removeItem(KEY); } catch { /* storage is off */ } };

export const undoOffered = (id: string) => held.has(id);

/** `ids` are hidden for `seconds`. Told by the window that deletes them, and by the server to every other. */
export function holdDeleted(ids: string[], seconds: number) {
  const fresh = ids.filter((id) => !held.has(id));
  if (!fresh.length) return;
  fresh.forEach((id) => held.add(id));
  store([...new Set([...stored(), ...fresh])]);
  setTimeout(() => letGo(fresh), seconds * 1000);
}

/** The time is over, or they came back (then the list has them, and nothing is dropped). */
export function letGo(ids: string[]) {
  const mine = ids.filter((id) => held.delete(id));
  if (!mine.length) return;
  store(stored().filter((id) => !mine.includes(id)));
  over(new Set(mine));
}

/** `drop` lets go of what this device keeps for those of the ids that no list has. Runs at once for what the last start left. */
export function onceOver(drop: (ids: Set<string>) => void) {
  over = drop;
  const left = stored().filter((id) => !held.has(id));
  if (left.length) { store([...held]); drop(new Set(left)); }
}
