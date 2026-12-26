/**
 * What was typed and not sent, per chat ("home" is the new-chat screen). It lived in the box alone: a restart, an
 * update, a reload or closing the tab lost it. Kept in this device's storage a moment after the last key, and read from
 * there each time: another window or tab may have typed on, or sent it, since.
 * shortcut: the words only, not attached files (they can be many MB); keep those in the database if they are missed.
 */
import { claimWords, wordsOwner } from "./wordsOwner.ts";

const PREFIX = "ui.draft.";
const HOLD_MS = 400;
/** The words, or what makes them: a big file's are only put together when they are stored. */
type Words = string | (() => string);
const said = (t: Words) => (typeof t === "function" ? t() : t);
/** `by`: the computer in use when they were last typed. */
const waiting = new Map<string, { text: Words; by?: string; timer: ReturnType<typeof setTimeout> }>();
/** What could not be stored (storage full or off): this window still has it. */
const unstored = new Map<string, string>();
/** Typed in an open chat that has a lock: never stored, and let go of when it locks. */
const held = new Map<string, string>();

const words = (raw: string | null) => {
  try { const v = JSON.parse(raw ?? '""'); return typeof v === "string" ? v : ""; } catch { return ""; }
};

export function draftOf(id: string): string {
  const here = held.get(id) ?? waiting.get(id)?.text ?? unstored.get(id);
  if (here !== undefined) return said(here);
  try { return words(localStorage.getItem(PREFIX + id)); } catch { return ""; }
}

/** A draft is owned by the computer it was last really edited for. */
const claim = (id: string, by: string | undefined) => claimWords(`draft:${id}`, by);

function store(id: string, what: Words, by?: string) {
  const text = said(what);
  // A file's words are only known now: put back as they were is no edit.
  if (typeof what === "function" && text) try { if (localStorage.getItem(PREFIX + id) !== JSON.stringify(text)) claim(id, by); } catch { /* storage is off */ }
  waiting.delete(id);
  unstored.delete(id);
  try {
    if (text) localStorage.setItem(PREFIX + id, JSON.stringify(text));
    else localStorage.removeItem(PREFIX + id);
  } catch { if (text) unstored.set(id, text); }
}

/** As `keepDraft`, in this window's memory alone: a card that takes the box's place takes the box down with it. */
export function holdDraft(id: string, text: string) {
  keepDraft(id, "");
  if (text) held.set(id, text);
}

export function keepDraft(id: string, text: Words) {
  held.delete(id);
  const w = waiting.get(id);
  // Later keys don't restart the clock: someone who types without a pause is stored too.
  if (text && w) {
    if (text !== w.text) { w.text = text; w.by = wordsOwner(); if (typeof text === "string") claim(id, w.by); }
    return;
  }
  clearTimeout(w?.timer);
  waiting.delete(id);
  if (typeof text === "string" && text === draftOf(id)) return;
  if (typeof text === "string" && text) claim(id, wordsOwner());
  // Sent or cleared: gone at once, so a restart never offers a message again that went out.
  if (!text) store(id, text);
  else { const now: { text: Words; by?: string; timer: ReturnType<typeof setTimeout> } = { text, by: wordsOwner(), timer: setTimeout(() => store(id, now.text, now.by), HOLD_MS) }; waiting.set(id, now); }
}

// A reload or a close gives no later turn to the timers.
globalThis.addEventListener?.("pagehide", () => {
  for (const [id, w] of [...waiting]) { clearTimeout(w.timer); store(id, w.text, w.by); }
});

/** A message that was refused goes back to its chat, never over newer words. */
export function returnDraft(id: string, text: string, keep: (id: string, text: string) => void = keepDraft) {
  if (!draftOf(id).trim()) keep(id, text);
}

/** The boxes of this window that show a draft. */
const watching = new Set<{ id: string; changed: (was: string, now: string) => void }>();

/** Words that lost their place (the message being edited was replaced elsewhere) go to their chat's box, after what is written there. */
export function giveToBox(id: string, text: string, keep: (id: string, text: string) => void = keepDraft) {
  const was = draftOf(id), now = was.trim() ? `${was.trimEnd()}\n\n${text}` : text;
  keep(id, now);
  for (const w of [...watching]) if (w.id === id) w.changed(was, now);
}

/**
 * Another window or tab changed this draft, from `was` to `now`. A box that still holds `was` takes `now`: the same words
 * are in both, and once sent from one they are gone from the other. A box with words of its own keeps them.
 */
export function watchDraft(id: string, changed: (was: string, now: string) => void): () => void {
  const on = (e: StorageEvent) => { if (e.key === PREFIX + id) changed(words(e.oldValue), words(e.newValue)); };
  const here = { id, changed };
  watching.add(here);
  addEventListener("storage", on);
  return () => { watching.delete(here); removeEventListener("storage", on); };
}

/** Signed out: no draft stays on this device, a file's unsaved edit included. */
export function clearDrafts() {
  pruneDrafts(() => true);
  keepDraft("home", "");
}

/** Drop the drafts of chats that are gone or under a lock: what is typed there is not left readable. `shut`: those whose
 *  words this window lets go of too; a lock that is open has them in memory. */
export function pruneDrafts(drop: (chatId: string) => boolean, shut = drop) {
  const open = [...held].filter(([id]) => !shut(id));
  const ids = new Set([...waiting.keys(), ...unstored.keys()]);
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (k?.startsWith(PREFIX)) ids.add(k.slice(PREFIX.length));
  }
  for (const id of ids) if (id !== "home" && drop(id)) keepDraft(id, "");
  held.clear();
  for (const [id, text] of open) held.set(id, text);
}
