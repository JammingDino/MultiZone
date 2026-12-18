// How much room a board takes against its limit (Settings → Boards → Limits; docs/designs/r30-board-limits.md).
import type { Board } from "./types";

export const MB = 1048576;
/** The sizes the limit steps through; 0 (no limit) comes after the last. */
export const LIMIT_STEPS = [24, 48, 96, 200, 400, 800];
/** A phone is asked before it opens a board bigger than this. */
export const PHONE_OPENS_BYTES = 100 * MB;
/** A save slower than this (ms) is said so in the page bar. */
export const SLOW_SAVE_MS = 100;

type Size = NonNullable<Board["size"]>;

/** The next limit that holds the board (0: none). */
export const raiseTo = (limitMb: number, bytes: number): number => LIMIT_STEPS.find((m) => m * MB > Math.max(limitMb * MB, bytes)) ?? 0;
export const mb = (bytes: number): string => { const m = bytes / MB; return m >= 10 || m === 0 ? String(Math.round(m)) : m < 0.1 ? "under 0.1" : m.toFixed(1).replace(/\.0$/, ""); };

/** The line in the page bar, if any: quiet from 80% of the limit; full says what to do. `triedBytes`: what a save that was refused had. */
export function roomLine(size: Size | null | undefined, full: number | null): { text: string; raise: number; full: boolean } | null {
  if (!size || size.limit <= 0) return null;
  const bytes = Math.max(size.bytes, full ?? 0), to = raiseTo(size.limit, bytes);
  const by = to ? `Raise to ${to} MB` : "Raise the limit";
  if (full !== null || bytes > size.limit * MB) return { text: `This board is full (${size.limit} MB). ${by} or move some to another board.`, raise: to, full: true };
  if (bytes >= 0.8 * size.limit * MB) return { text: `This board is ${mb(bytes)} of ${size.limit} MB.`, raise: to, full: false };
  return null;
}

/** "Pictures 18 MB, ink 5 MB, recordings 1 MB": only what is there. */
export function sizeWords(size: Size): string {
  const parts: [string, number | undefined][] = [["Pictures", size.pictures], ["ink", size.ink], ["recordings", size.recordings]];
  return parts.filter(([, n]) => n).map(([k, n]) => `${k} ${mb(n!)} MB`).join(", ") || "Empty";
}

/** The size a refused save says it had: "its items are 25.3 MB and a board holds 24 MB". */
export const triedBytes = (message: string): number => Math.round(Number(/items are ([\d.]+) MB/.exec(message)?.[1] ?? 0) * MB);
export const isFullError = (message: string): boolean => /this board is full/i.test(message);
/** The median of the last saves is over the line: one slow save is not "slow". */
export const slowSave = (ms: number[]): boolean => ms.length >= 2 && [...ms].sort((a, b) => a - b)[ms.length >> 1]! > SLOW_SAVE_MS;
