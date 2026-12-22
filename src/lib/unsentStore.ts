import { heldId, type Held } from "./outbox.ts";
import { claimWords } from "./wordsOwner.ts";

/**
 * Messages waiting to be sent ("Will send when connected"), on this device: they were in memory only, so a reload or a
 * phone closing the app lost what the card promised to send. One key per chat, so another tab's are left alone, and a tab
 * hears of the ones sent or dropped in another. Not kept for a locked chat: that would leave it readable.
 */
const PREFIX = "ui.unsent.";
/** One whose chat was deleted elsewhere can't be told from another computer's, and has no card to drop it with. */
const KEEP_MS = 30 * 24 * 3600_000;
/**
 * `filesGone`: kept without the files as they were staged, for want of room. What is sent still has them. `elsewhere`: only
 * its id and time, for one a tab holds but can't keep here (no room, a lock): not there at all means it was sent or dropped.
 */
type Kept = Held & { attachments?: unknown[]; filesGone?: boolean; elsewhere?: true };

const parse = <T extends Kept>(raw: string | null): T[] => { try { const v = JSON.parse(raw ?? "[]"); return Array.isArray(v) ? v : []; } catch { return []; } };
/** A message holds its files twice, as sent and as staged (for Edit instead): what is sent is kept first. */
const slim = <T extends Kept>(m: T): T => (m.attachments?.length ? { ...m, attachments: undefined, filesGone: true } : m);
const stub = (m: Kept): Kept => ({ at: m.at, opts: { clientId: heldId(m) }, elsewhere: true });

/** The kept keys, longest value first. */
function kept(): string[] {
  const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!).filter((k) => k.startsWith(PREFIX));
  return keys.sort((a, b) => localStorage.getItem(b)!.length - localStorage.getItem(a)!.length);
}

export function readUnsent<T extends Kept>(now = Date.now()): Record<string, T[]> {
  const out: Record<string, T[]> = {};
  try {
    for (const k of kept()) {
      const all = parse<T>(localStorage.getItem(k)).filter((m) => now - m.at < KEEP_MS);
      if (!all.length) localStorage.removeItem(k);
      const here = all.filter((m) => !m.elsewhere);
      if (here.length) out[k.slice(PREFIX.length)] = here;
    }
  } catch { /* storage is off */ }
  return out;
}

/**
 * Keep what this tab holds for a chat, beside what another tab does; `gone` was sent or dropped. `open`: false for a chat
 * under a lock, whose words may not stay here. With little room left the smaller ones stay.
 * shortcut: past the storage's few MB (big pictures) they stay in memory only; use the database if that is missed.
 */
export function keepUnsent<T extends Kept>(chatId: string, mine: T[], gone: string[], open: boolean) {
  const key = PREFIX + chatId;
  const put = (k: string, all: Kept[]) => { const v = JSON.stringify(all); try { if (localStorage.getItem(k) !== v) localStorage.setItem(k, v); return true; } catch { return false; } };
  try {
    const had = parse<Kept>(localStorage.getItem(key));
    if (mine.some((m) => !had.some((x) => heldId(x) === heldId(m)))) claimWords(`held:${chatId}`, undefined, had.length > 0);
    const others = had.filter((m) => !gone.includes(heldId(m)) && !mine.some((x) => heldId(x) === heldId(m)));
    let all = [...others, ...(mine as Kept[])].sort((a, b) => a.at - b.at);
    if (!all.length) return localStorage.removeItem(key);
    if (!open) return void put(key, all.map(stub));
    if (put(key, all) || put(key, (all = all.map(slim)))) return;
    const size = JSON.stringify(all).length;
    for (const big of kept()) {
      for (const less of [slim, stub]) {
        if (big === key || localStorage.getItem(big)!.length <= size) break;
        put(big, parse<Kept>(localStorage.getItem(big)).map(less));
        if (put(key, all)) return;
      }
    }
    // Its own biggest go first.
    for (const big of [...all].sort((a, b) => JSON.stringify(b).length - JSON.stringify(a).length)) {
      all = all.map((m) => (m === big ? stub(m) : m));
      if (put(key, all)) return;
    }
  } catch { /* storage is off */ }
}

type Changed<T> = (chatId: string, held: T[], gone: string[]) => void;
const watchers = new Set<Changed<never>>();

/** Another tab holds messages for a chat, or has sent or dropped some. */
export function watchUnsent<T extends Kept>(changed: Changed<T>): () => void {
  const on = (e: StorageEvent) => {
    if (!e.key?.startsWith(PREFIX)) return;
    const now = parse<T>(e.newValue), ids = now.map(heldId);
    changed(e.key.slice(PREFIX.length), now.filter((m) => !m.elsewhere), parse<T>(e.oldValue).map(heldId).filter((id) => !ids.includes(id)));
  };
  addEventListener("storage", on);
  watchers.add(changed);
  return () => { removeEventListener("storage", on); watchers.delete(changed); };
}

/** Signed out: nothing stays, here or in this window. `only`: just these chats'. */
export function clearUnsent(only?: (chatId: string) => boolean) {
  for (const k of kept()) {
    if (only && !only(k.slice(PREFIX.length))) continue;
    const gone = parse(localStorage.getItem(k)).map(heldId);
    localStorage.removeItem(k);
    watchers.forEach((w) => w(k.slice(PREFIX.length), [], gone));
  }
}
