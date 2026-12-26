/**
 * Files attached and not sent yet, per box (a chat's id, "home", or "edit:<chat>:<message>"). They lived in the box
 * itself, which goes while an approval or a question stands in its place and when a phone shows another tab: the files
 * went with it, and so did a PDF still being read. In memory only: a reload lets go of them.
 */
import type { PendingAttachment } from "./attachFiles.ts";

const NONE: PendingAttachment[] = [];
const staged = new Map<string, PendingAttachment[]>();
const watchers = new Set<() => void>();

export const stagedOf = (box: string): PendingAttachment[] => staged.get(box) ?? NONE;

export function stage(box: string, next: PendingAttachment[] | ((was: PendingAttachment[]) => PendingAttachment[])) {
  const was = stagedOf(box);
  const now = typeof next === "function" ? next(was) : next;
  if (now === was) return;
  if (now.length) staged.set(box, now);
  else staged.delete(box);
  watchers.forEach((w) => w());
}

/** The words of edits not saved yet, by box: in a long chat a turn scrolled far away is taken down, and a phone takes the
 *  whole chat down. */
export const edits = new Map<string, { words: string; was: string }>();
/** Edits being saved: their message goes because of the save, so their words are not looked after. */
export const savingEdits = new Set<string>();

/** What was typed in this chat's edits whose message is no longer there (`has`), and lets go of them. */
export function orphanedEdits(chat: string, has: (message: string) => boolean): string[] {
  const out: string[] = [];
  for (const [box, { words, was }] of edits) {
    const [, of, message] = box.split(":");
    if (of !== chat || savingEdits.has(box) || has(message!)) continue;
    if (words.trim() && words.trim() !== was.trim()) out.push(words.trim());
    dropStaged((b) => b === box);
  }
  return out;
}

export function watchStaged(changed: () => void): () => void {
  watchers.add(changed);
  return () => void watchers.delete(changed);
}

/** Let go of these boxes' files and edits: the chat was deleted, or this browser signed out. */
export function dropStaged(gone: (box: string) => boolean) {
  for (const box of [...staged.keys()]) if (gone(box)) stage(box, []);
  for (const box of [...edits.keys()]) if (gone(box)) edits.delete(box);
}

/**
 * The pictures of a paste, or none when its words should go in: Excel, Word and web pages put a picture of the words
 * beside them. A copied file has its name as words but no page around them, so it is still a file.
 */
export function pastedPictures(data: Pick<DataTransfer, "getData" | "types" | "items"> | null, now = Date.now()): File[] {
  if (!data) return [];
  if (data.getData("text/plain").trim() && Array.from(data.types).includes("text/html")) return [];
  // Taken out at once: the clipboard is empty after the first wait.
  const files = Array.from(data.items).filter((i) => i.type.startsWith("image/")).flatMap((i) => i.getAsFile() ?? []);
  return files.map((f, n) => (f.name && f.name !== "image.png" ? f : new File([f], `pasted-${now}${n ? `-${n + 1}` : ""}.png`, { type: f.type })));
}
