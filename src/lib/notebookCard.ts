// A meeting notebook's card on a board (docs/NOTEBOOK.md): what of it is worked out from the recording's lines. Pure, for the
// card (components/Board/NotebookCard.tsx), the board (chatCards.ts) and the tests.
import { fold, foundIn, splitAtFound } from "./foldText.ts";
import type { BoardItem, BoardNotebook, Notebook, NotebookEntry, NotebookKeep, NotebookTab } from "./types.ts";

export const TABS: [NotebookTab, string][] = [["transcript", "Transcript"], ["notes", "Notes"], ["todos", "To-dos"], ["readings", "Readings"]];
/** Its sizes, in board units: just placed (and as small as it is of use), while it records, and open to read. */
export const FRESH: [number, number] = [300, 128], LIVE: [number, number] = [340, 262], OPEN: [number, number] = [400, 500];
/** How much fits at `w` by `h` px on screen: 0 only its name and strip, 1 the strip, play and a line of the write-up, 2 its tabs too. */
export const tierOf = (w: number, h: number): 0 | 1 | 2 => (w < 170 || h < 84 ? 0 : w >= 220 && h >= 290 ? 2 : 1);

export const clock = (ms: number) => { const s = Math.floor(ms / 1000); return s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
/** "1:05" or "1:02:05" as ms; null when it is not a time. */
export const parseClock = (t: string): number | null => {
  const m = /^\s*(?:(\d+):)?(\d{1,2}):(\d{2})\s*$/.exec(t);
  return m ? (Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3])) * 1000 : null;
};
/** What a date and time field says, as a moment; null for one not all typed (typing a year goes through the year 2). */
export const momentOf = (typed: string): number | null => { const t = new Date(typed).getTime(); return t > 0 ? t : null; };
/** "42 min", "1 h 5 min", "30 s". */
export const lasts = (ms: number) => { const m = Math.round(ms / 60000); return ms < 60000 ? `${Math.max(1, Math.round(ms / 1000))} s` : m < 60 ? `${m} min` : `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`; };

export const STATUS: Record<Notebook["status"], string> = { new: "", recording: "Recording", transcribing: "Transcribing", summarising: "Writing it up", ready: "", failed: "Failed" };
export const busy = (s: Notebook["status"]) => s === "transcribing" || s === "summarising";
/** Nothing to transcribe with yet, rather than a failure (`transcriber` in notebook.rs). */
export const noTranscriber = (error: string) => /speech model first|notebookSttModel/.test(error);
/** Whether it records now, in this page or anywhere. One stopped here whose save failed does not, though the computer has not heard so. */
export const isRec = (n: Pick<Notebook, "id" | "status">, recs: ReadonlyMap<string, { rec: unknown; src?: string | null }>) => !!recs.get(n.id)?.rec || (n.status === "recording" && !recs.get(n.id)?.src);

export interface Said { start: number; end: number; speaker: number; name: string; text: string }
/** How long the recording is: its audio, or its last word where that is kept no longer. */
export const lengthOf = (nb: Pick<Notebook, "audioMs" | "lines">) => Math.max(nb.audioMs, nb.lines.at(-1)?.end ?? 0);

/** One bar of the strip: who spoke most in it (-1: nobody) and how much was said, 0 to 1. */
export interface Bar { who: number; much: number }
/** The recording in `n` equal parts. */
export function stripOf(lines: readonly Said[], ms: number, n: number): Bar[] {
  const heard = Array.from({ length: n }, () => new Map<number, number>()), part = Math.max(1, ms / n);
  for (const l of lines) {
    const from = Math.min(n - 1, Math.floor(l.start / part)), to = Math.min(n - 1, Math.floor(l.end / part)), long = Math.max(1, l.end - l.start);
    for (let i = from; i <= to; i++) {
      const share = Math.max(1, Math.min(l.end, (i + 1) * part) - Math.max(l.start, i * part)) / long;
      heard[i]!.set(l.speaker, (heard[i]!.get(l.speaker) ?? 0) + share * Math.max(1, l.text.length));
    }
  }
  const all = heard.map((h) => [...h.values()].reduce((a, b) => a + b, 0)), top = Math.max(1, ...all), low = Math.min(top, ...all.filter((n) => n > 0));
  return heard.map((h, i) => ({ who: [...h].reduce((a, b) => (b[1] > a[1] || (b[1] === a[1] && b[0] < a[0]) ? b : a), [-1, 0])[0], much: !all[i] ? 0 : low === top ? 1 : 0.25 + (0.75 * (all[i]! - low)) / (top - low) })); // from the quietest talk to the busiest, or an even meeting is a flat block
}
/** The strip a card carries with it (no lines here to count): who, and all of one height. */
export const keptStrip = (strip: readonly number[], n: number): Bar[] => Array.from({ length: n }, (_, i) => { const who = strip[Math.floor((i * strip.length) / n)] ?? -1; return { who, much: who < 0 ? 0 : 0.5 }; });
/** The bars as one path for each speaker (and `-1`, the quiet), `w` by `h` px, a bar every 5. */
export function stripPaths(bars: readonly Bar[], h: number): Map<number, string> {
  const out = new Map<number, string>();
  bars.forEach(({ who, much }, i) => { const tall = who < 0 ? 0.1 : 5 + much * (h - 10); out.set(who, `${out.get(who) ?? ""}M${5.5 + i * 5} ${h - 2}v${(-tall).toFixed(1)}`); });
  return out;
}
/** How many bars a strip `w` px wide has, and the moment at `x` px along it. */
export const barsIn = (w: number) => Math.max(1, Math.floor((w - 6) / 5));
export const momentAt = (x: number, w: number, ms: number) => Math.round(Math.max(0, Math.min(1, x / Math.max(1, w))) * ms);

/** The line being said at `ms`, or the last one before it; before the first, the first; -1 with none. */
export function lineAt(lines: readonly { start: number }[], ms: number): number {
  let a = 0, b = lines.length;
  while (a < b) { const m = (a + b) >> 1; if (lines[m]!.start <= ms) a = m + 1; else b = m; }
  return lines.length ? Math.max(0, a - 1) : -1;
}

/** The lines with `q` in them, by number; none for no words. */
export function findLines(lines: readonly { text: string }[], q: string): number[] {
  if (!q.trim()) return [];
  return lines.flatMap((l, i) => (foundIn(l.text, [q.trim()]).length ? [i] : []));
}
/** Where a passage found elsewhere was said: the line with the most of `words`, the first of them from `ms` on (a passage is several lines, known by its first); `ms` where none has any. */
export function saidAt(lines: readonly { start: number; text: string }[], words: readonly string[], ms?: number): number | undefined {
  const w = words.map(fold), from = lines.findIndex((l) => l.start >= (ms ?? 0));
  let at = ms, most = 0;
  for (const l of [...lines.slice(Math.max(0, from)), ...lines.slice(0, Math.max(0, from))]) { const t = fold(l.text), k = w.filter((x) => t.includes(x)).length; if (k > most) { at = l.start; most = k; } }
  return at;
}
export interface ReadingText { time: string; label: string; value: string; unit: string }
/** Only what was typed over: the rest may have been changed in another window since, and a time shown to the second is not the moment itself. */
export function readingChanges(now: ReadingText, was: ReadingText, value: number, ms: number | null): { label?: string; value?: number; unit?: string; ms?: number; clearMs?: boolean } {
  return { ...(now.label !== was.label && { label: now.label }), ...(now.value !== was.value && { value }), ...(now.unit !== was.unit && { unit: now.unit }), ...(now.time !== was.time && (ms !== null ? { ms } : { clearMs: true })) };
}
/** `text` cut at each `q`: every second piece is one. */
export const splitFound = (text: string, q: string): string[] => (q.trim() ? splitAtFound(text, [q.trim()]) : [text]);

/** Photos and readings along a strip `w` px wide, those too close together as one. */
export function pinsOf(entries: readonly NotebookEntry[], ms: number, w: number): { x: number; ids: string[]; photo: boolean }[] {
  const out: { x: number; ids: string[]; photo: boolean }[] = [];
  for (const e of entries.filter((e) => e.ms !== null && ms > 0).sort((a, b) => a.ms! - b.ms!)) {
    const x = Math.min(1, e.ms! / ms) * w, last = out.at(-1);
    if (last && x - last.x < 15) { last.ids.push(e.id); last.photo ||= e.photo; } else out.push({ x, ids: [e.id], photo: e.photo });
  }
  return out;
}

/** The write-up in a line: its first sentence, and how many to-dos. */
export function gist(summary: string | undefined, todos: number): string {
  const s = (summary ?? "").replace(/\s+/g, " ").trim(), first = s.match(/^.*?[.!?](?=\s|$)/)?.[0] ?? s;
  return [first && !/[.!?]$/.test(first) ? `${first}.` : first, todos ? `${todos} to-do${todos === 1 ? "" : "s"}.` : ""].filter(Boolean).join(" ");
}

/** The write-up a card shows: the notebook's own, else what the card carries. */
export const writtenUp = (nb: Notebook | null, keep: NotebookKeep | undefined) => nb?.summary ?? (keep?.summary || keep?.todos?.length || keep?.decisions?.length ? { summary: keep.summary ?? "", decisions: keep.decisions ?? [], todos: keep.todos ?? [] } : null);

/** The board's notebooks from before there were cards, which get theirs now: never one that had it. A computer from before cards
 *  doesn't say `carded`, and can't put one there. */
export const cardless = <T extends Pick<Notebook, "id" | "carded">>(all: readonly T[], items: readonly BoardItem[]): T[] => all.filter((n) => n.carded === false && !items.some((it) => it.t === "notebook" && it.notebook === n.id));
/** The card of notebook `id` among `items`, one on page `pg` first. */
export const cardOf = (items: readonly BoardItem[], id: string, pg?: string) => { const all = items.filter((it): it is BoardNotebook & { pg?: string } => it.t === "notebook" && it.notebook === id); return all.find((it) => (it.pg ?? "") === (pg ?? "")) ?? all[0]; };

/** Rows of different heights in a list that draws only those in sight: guessed at first, then as measured. */
export class RowHeights {
  private h: Float64Array; private y: Float64Array; private from = 0;
  readonly n: number;
  constructor(guess: number[]) { this.n = guess.length; this.h = Float64Array.from(guess); this.y = new Float64Array(guess.length + 1); }
  private sum() { for (let i = this.from; i < this.n; i++) this.y[i + 1] = this.y[i]! + this.h[i]!; this.from = this.n; }
  /** Row `i` is `h` px high; whether that is news. */
  set(i: number, h: number): boolean { if (Math.abs(this.h[i]! - h) < 0.5) return false; this.h[i] = h; this.from = Math.min(this.from, i); return true; }
  top(i: number): number { this.sum(); return this.y[Math.min(i, this.n)]!; }
  get total(): number { return this.top(this.n); }
  /** The row at `y` px down. */
  at(y: number): number { this.sum(); let a = 0, b = this.n; while (a < b) { const m = (a + b) >> 1; if (this.y[m + 1]! <= y) a = m + 1; else b = m; } return Math.min(a, Math.max(0, this.n - 1)); }
}

/** Something added at the bench that no answer came to; its words went back to the box. `of`: its photo's file, "" for words alone. */
export interface TriedEntry { id: string; text: string; of: string }
/** The box once the notebook shows some of them were added after all: their words leave it. Null when none was. */
export function addedAfterAll(typed: string, tried: TriedEntry[], entries: { id: string }[]): { typed: string; tried: TriedEntry[] } | null {
  const there = tried.filter((t) => entries.some((e) => e.id === t.id));
  if (!there.length) return null;
  return { typed: there.reduce((w, t) => (t.text ? w.replace(t.text, () => "").trimStart() : w), typed), tried: tried.filter((t) => !there.includes(t)) };
}
