/**
 * Messages waiting to be sent ("Will send when connected"), on this device: they were in memory only, so a reload or a
 * phone closing the app lost what the card promised to send. One key per chat, so another tab's are left alone, and a tab
 * hears of the ones sent or dropped in another. Not kept for a locked chat: that would leave it readable.
 */
const PREFIX = "ui.unsent.";
/** One whose chat was deleted elsewhere can't be told from another computer's, and has no card to drop it with. */
const KEEP_MS = 30 * 24 * 3600_000;
/** Stands for a message a tab holds but can't keep here (no room, a lock). No key at all means it was sent or dropped. */
const HELD = "0";

/** `filesGone`: kept without the files as they were staged, for want of room. What is sent still has them. */
type Kept = { at: number; attachments?: unknown[]; filesGone?: boolean };
/** Can this chat's words be on the device? "unknown": the list of chats isn't here yet, so its lock isn't known. */
export type Keepable = "open" | "locked" | "unknown";

const parse = <T>(raw: string | null) => { try { return raw && raw !== HELD ? (JSON.parse(raw) as T) : null; } catch { return null; } };

/** A message holds its files twice, as sent and as staged (for Edit instead): what is sent is kept first. */
const slim = <T extends Kept>(m: T): T => (m.attachments?.length ? { ...m, attachments: undefined, filesGone: true } : m);

/** The kept keys, longest value first. */
function kept(): string[] {
  const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!).filter((k) => k.startsWith(PREFIX));
  return keys.sort((a, b) => localStorage.getItem(b)!.length - localStorage.getItem(a)!.length);
}

export function readUnsent<T extends Kept>(now = Date.now()): Record<string, T> {
  const out: Record<string, T> = {};
  try {
    for (const k of kept()) {
      const m = parse<T>(localStorage.getItem(k));
      if (m && now - m.at < KEEP_MS) out[k.slice(PREFIX.length)] = m;
      else if (m) localStorage.removeItem(k);
    }
  } catch { /* storage is off */ }
  return out;
}

/**
 * Keep a chat's message as it is now, or none once it was sent or dropped. With little room left the smaller ones stay.
 * shortcut: past the storage's few MB (big pictures) they stay in memory only; use the database if that is missed.
 */
export function keepUnsent<T extends Kept>(chatId: string, item: T | undefined, chat: Keepable) {
  const key = PREFIX + chatId;
  const put = (k: string, v: string) => { try { if (localStorage.getItem(k) !== v) localStorage.setItem(k, v); return true; } catch { return false; } };
  try {
    if (!item) return localStorage.removeItem(key);
    if (chat === "unknown") return; // one kept before stays; a new one waits for the list of chats
    if (chat === "locked") { if (localStorage.getItem(key) !== null) put(key, HELD); return; }
    if (put(key, JSON.stringify(item))) return;
    const least = JSON.stringify(slim(item));
    if (put(key, least)) return;
    for (const big of kept()) {
      const its = localStorage.getItem(big)!, m = parse<Kept>(its);
      if (big === key || !m || its.length <= least.length) continue;
      put(big, JSON.stringify(slim(m)));
      if (put(key, least)) return;
      if (localStorage.getItem(big)!.length <= least.length) continue;
      put(big, HELD);
      if (put(key, least)) return;
    }
    put(key, HELD); // never an older one, to be sent instead
  } catch { /* storage is off */ }
}

type Changed = (chatId: string, item: unknown | null) => void;
const watchers = new Set<Changed>();

/** Another tab kept a message for a chat, or (null) sent or dropped the one there was. */
export function watchUnsent<T extends Kept>(changed: (chatId: string, item: T | null) => void): () => void {
  const on = (e: StorageEvent) => {
    if (!e.key?.startsWith(PREFIX) || e.newValue === HELD) return;
    const item = parse<T>(e.newValue);
    if (item || e.newValue === null) changed(e.key.slice(PREFIX.length), item);
  };
  addEventListener("storage", on);
  watchers.add(changed as Changed);
  return () => { removeEventListener("storage", on); watchers.delete(changed as Changed); };
}

/** Signed out: nothing stays, here or in this window. */
export function clearUnsent() {
  for (const k of kept()) {
    localStorage.removeItem(k);
    watchers.forEach((w) => w(k.slice(PREFIX.length), null));
  }
}
