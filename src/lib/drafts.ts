import { getUi, setUi } from "./uiState.ts";

/**
 * What was typed and not sent, per chat ("home" is the new-chat screen). It lived in the box alone: a restart, an
 * update, a reload or closing the tab lost it. Kept in this window's storage a moment after the last key.
 * shortcut: the words only, not attached files (they can be many MB); keep those in the database if they are missed.
 */
const PREFIX = "draft.";
const HOLD_MS = 400;
const waiting = new Map<string, ReturnType<typeof setTimeout>>();

export function draftOf(id: string): string {
  const v = getUi(PREFIX + id);
  return typeof v === "string" ? v : "";
}

export function keepDraft(id: string, text: string) {
  clearTimeout(waiting.get(id));
  waiting.delete(id);
  if (text === draftOf(id)) return;
  const write = () => { waiting.delete(id); setUi(PREFIX + id, text || undefined); };
  // Sent or cleared: gone at once, so a restart never offers a message again that went out.
  if (!text) write();
  else waiting.set(id, setTimeout(write, HOLD_MS));
}

/** Drop the drafts of chats that are gone or under a lock: what is typed there is not left readable. */
export function pruneDrafts(keeps: (chatId: string) => boolean) {
  const ids = new Set(waiting.keys());
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (k?.startsWith(`ui.${PREFIX}`)) ids.add(k.slice(3 + PREFIX.length));
  }
  for (const id of ids) if (id !== "home" && !keeps(id)) keepDraft(id, "");
}
