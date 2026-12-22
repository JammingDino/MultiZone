/**
 * What was typed and not sent, per chat ("home" is the new-chat screen). It lived in the box alone: a restart, an
 * update, a reload or closing the tab lost it. Kept in this device's storage a moment after the last key, and read from
 * there each time: another window or tab may have typed on, or sent it, since.
 * shortcut: the words only, not attached files (they can be many MB); keep those in the database if they are missed.
 */
import { claimWords } from "./wordsOwner.ts";

const PREFIX = "ui.draft.";
const HOLD_MS = 400;
/** The words, or what makes them: a big file's are only put together when they are stored. */
type Words = string | (() => string);
const said = (t: Words) => (typeof t === "function" ? t() : t);
const waiting = new Map<string, { text: Words; timer: ReturnType<typeof setTimeout> }>();
/** What could not be stored (storage full or off): this window still has it. */
const unstored = new Map<string, string>();

const words = (raw: string | null) => {
  try { const v = JSON.parse(raw ?? '""'); return typeof v === "string" ? v : ""; } catch { return ""; }
};

export function draftOf(id: string): string {
  const here = waiting.get(id)?.text ?? unstored.get(id);
  if (here !== undefined) return said(here);
  try { return words(localStorage.getItem(PREFIX + id)); } catch { return ""; }
}

function store(id: string, what: Words) {
  const text = said(what);
  waiting.delete(id);
  unstored.delete(id);
  try {
    if (text) localStorage.setItem(PREFIX + id, JSON.stringify(text));
    else localStorage.removeItem(PREFIX + id);
  } catch { if (text) unstored.set(id, text); }
}

export function keepDraft(id: string, text: Words) {
  const w = waiting.get(id);
  // Later keys don't restart the clock: someone who types without a pause is stored too.
  if (text && w) { w.text = text; return; }
  clearTimeout(w?.timer);
  waiting.delete(id);
  if (typeof text === "string" && text === draftOf(id)) return;
  if (text) claimWords(id, !w && !draftOf(id));
  // Sent or cleared: gone at once, so a restart never offers a message again that went out.
  if (!text) store(id, text);
  else { const now: { text: Words; timer: ReturnType<typeof setTimeout> } = { text, timer: setTimeout(() => store(id, now.text), HOLD_MS) }; waiting.set(id, now); }
}

// A reload or a close gives no later turn to the timers.
globalThis.addEventListener?.("pagehide", () => {
  for (const [id, w] of [...waiting]) { clearTimeout(w.timer); store(id, w.text); }
});

/** A message that was refused goes back to its chat, never over newer words. */
export function returnDraft(id: string, text: string) {
  if (!draftOf(id).trim()) keepDraft(id, text);
}

/**
 * Another window or tab changed this draft, from `was` to `now`. A box that still holds `was` takes `now`: the same words
 * are in both, and once sent from one they are gone from the other. A box with words of its own keeps them.
 */
export function watchDraft(id: string, changed: (was: string, now: string) => void): () => void {
  const on = (e: StorageEvent) => { if (e.key === PREFIX + id) changed(words(e.oldValue), words(e.newValue)); };
  addEventListener("storage", on);
  return () => removeEventListener("storage", on);
}

/** Signed out: no draft stays on this device, a file's unsaved edit included. */
export function clearDrafts() {
  pruneDrafts(() => true);
  keepDraft("home", "");
}

/** Drop the drafts of chats that are gone or under a lock: what is typed there is not left readable. */
export function pruneDrafts(drop: (chatId: string) => boolean) {
  const ids = new Set([...waiting.keys(), ...unstored.keys()]);
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (k?.startsWith(PREFIX)) ids.add(k.slice(PREFIX.length));
  }
  for (const id of ids) if (id !== "home" && drop(id)) keepDraft(id, "");
}
