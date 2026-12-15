/**
 * The system clipboard and a board. Items copied on a board also put their words there, so whatever was copied last is
 * what a paste brings; and "Paste here", which gets no paste event, asks for what Ctrl+V is handed.
 */
import type { BoardItem } from "./types";

/** Windows hands text back with its own line ends. */
const plain = (s: string) => s.replace(/\r\n?/g, "\n").trimEnd();

/** What other apps get when board items are copied: their words, or how many there are. */
export const clipWords = (items: BoardItem[]) =>
  plain(items.map((i) => ("s" in i && i.s) || "").filter(Boolean).join("\n")) || `[${items.length} board item${items.length === 1 ? "" : "s"}]`;

/** Whether `text` off the clipboard is what copying on the board put there. */
export const isOurs = (text: string, put: string) => !!put && plain(text) === put;

/** Pasted words in lines of a readable width: a text item is as wide as its longest line. */
export function wrapWords(s: string, cols = 60): string {
  return plain(s).split("\n").flatMap((line) => {
    if (line.length <= cols) return [line];
    const out = [""];
    for (const w of line.split(" ")) {
      const last = out[out.length - 1];
      if (last && last.length + w.length >= cols) out.push(w);
      else out[out.length - 1] = last ? `${last} ${w}` : w;
    }
    return out;
  }).join("\n");
}

/** Put words on the clipboard. Over plain http there is no Clipboard API, only the old copy command. */
export async function putClip(text: string): Promise<void> {
  try {
    if (navigator.clipboard) return await navigator.clipboard.writeText(text);
  } catch { /* refused: the old way may still work */ }
  const on = (e: ClipboardEvent) => { e.clipboardData?.setData("text/plain", text); e.preventDefault(); };
  document.addEventListener("copy", on, { once: true });
  document.execCommand("copy");
  document.removeEventListener("copy", on);
}

/** What is on the clipboard, a picture before words as a paste event is read. `blocked`: this window may not look. */
export async function readClip(cb: Pick<Clipboard, "read" | "readText"> | undefined): Promise<{ image?: Blob; text?: string; blocked?: boolean }> {
  try {
    const found = cb?.read ? await cb.read() : null;
    for (const it of found ?? []) {
      const type = it.types.find((t) => t.startsWith("image/"));
      if (type) return { image: await it.getType(type) };
    }
    const words = found?.find((it) => it.types.includes("text/plain"));
    if (words) return { text: await (await words.getType("text/plain")).text() };
    if (found) return {};
  } catch { /* refused: words alone may still be allowed */ }
  try {
    if (cb?.readText) return { text: await cb.readText() };
  } catch { /* refused too */ }
  return { blocked: true };
}
