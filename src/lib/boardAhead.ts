import type { Board } from "@/lib/types";

/** The board a press is opening, read while its tab is still being drawn. Used once, by that tab; a board changed before then is read afresh. */
let ahead: { id: string; read: Promise<Board> } | null = null;

export function readAhead(id: string, read: Promise<Board>): void {
  const mine = (ahead = { id, read });
  read.catch(() => {}); // the tab that takes it says what went wrong
  setTimeout(() => { if (ahead === mine) ahead = null; }, 2000); // no tab came: a big board isn't held on to
}
export function dropAhead(id: string): void {
  if (ahead?.id === id) ahead = null;
}
export function takeAhead(id: string): Promise<Board> | null {
  const read = ahead?.id === id ? ahead.read : null;
  if (read) ahead = null;
  return read;
}
