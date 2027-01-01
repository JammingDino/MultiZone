/**
 * Settings search (0.21): matching and ranking over the index that
 * scripts/gen-settings-index.mjs reads out of the Settings tabs.
 */

import { fold, foldFrom } from "./foldText.ts";

/** One `<h3>` section of a Settings tab. */
export type SettingsEntry = {
  tab: string;
  tabLabel: string;
  heading: string;
  description: string;
  /** Other words the section shows: toggle and option labels, help text. */
  keywords: string[];
  /** Folded under the tab's "Advanced" disclosure. */
  advanced?: true;
};

export type SettingsHit = {
  entry: SettingsEntry;
  score: number;
  /** Indices into `entry.heading` to mark. */
  headingMarks: number[];
  /** The line that explains the match: a description or keyword, or "". */
  detail: string;
  detailMarks: number[];
};

type Folded = { t: string; from: number[] | null };
const folds = new Map<string, Folded>();
/** `text` as it is matched (`fold`: case and accents aside, however typed). `from` is null where the places are the same.
 *  Kept for what isn't plain ASCII: the palette asks about every row at every key. */
function folded(text: string): Folded {
  // eslint-disable-next-line no-control-regex
  if (/^[\0-\x7f]*$/.test(text)) return { t: text.toLowerCase(), from: null };
  let f = folds.get(text);
  if (!f) {
    const t = fold(text);
    f = t.length === text.length && !/\p{M}/u.test(text) ? { t, from: null } : foldFrom(text);
    if (folds.size > 100_000) folds.clear();
    folds.set(text, f);
  }
  return f;
}

/** Places in the folded text as places in the text itself: a letter is marked with all its accents. */
function placed({ from }: Folded, at: number[]): number[] {
  if (!from) return at;
  const out = new Set<number>();
  for (const i of at) {
    let next = i + 1;
    while (from[next] === from[i]) next++;
    for (let k = from[i]!; k < from[next]!; k++) out.add(k);
  }
  return [...out];
}

/**
 * Subsequence match, the standard palette contract: the query's characters must
 * appear in order but not adjacently, so "nwc" finds "New chat" and "zonlib"
 * finds "Zone library".
 *
 * Returns a score (lower is better) and the matched indices, or null for no
 * match. Consecutive runs and matches at a word boundary score better, which is
 * what makes a short query put the obvious answer first instead of whichever
 * item happened to be built earliest.
 */
export function fuzzyMatch(query: string, text: string): { score: number; indices: number[] } | null {
  const f = folded(text), m = subsequence(fold(query), f.t);
  return m && { score: m.score, indices: placed(f, m.indices) };
}

/** `fuzzyMatch` over text already folded, from `from` on. */
function subsequence(q: string, t: string, from = 0): { score: number; indices: number[] } | null {
  if (!q) return { score: 0, indices: [] };
  const indices: number[] = [];
  let score = 0;
  let ti = from;
  let prevMatch = -2;
  for (let qi = 0; qi < q.length; qi++) {
    const found = t.indexOf(q[qi], ti);
    if (found === -1) return null;
    // Distance from the previous match is the gap we skipped over.
    score += found - prevMatch - 1;
    // A match at the start of a word is worth more than one mid-word.
    if (found === 0 || /[\s\-_/:]/.test(t[found - 1] ?? "")) score -= 2;
    indices.push(found);
    prevMatch = found;
    ti = found + 1;
  }
  // Prefer shorter targets when the match is otherwise equal, so "chat" ranks
  // "New chat" above "Show / hide the sidebar in a chat".
  return { score: score + t.length * 0.01, indices };
}

/** The places of `word` where it starts a word of `text` (case and accents aside), or null. */
function wordMarks(word: string, text: string): number[] | null {
  const f = folded(text), w = fold(word);
  for (let i = f.t.indexOf(w); i !== -1; i = f.t.indexOf(w, i + 1)) {
    if (i === 0 || !/[\p{L}\p{N}]/u.test(f.t[i - 1]!)) return placed(f, range(i, w.length));
  }
  return null;
}
/** Where `word` starts a word of `text`, or -1. */
export const wordPrefixAt = (word: string, text: string): number => wordMarks(word, text)?.[0] ?? -1;

const range = (start: number, len: number) => Array.from({ length: len }, (_, i) => start + i);
const atWordStart = (t: string, i: number) => i === 0 || !/[\p{L}\p{N}]/u.test(t[i - 1]);

/**
 * A subsequence match on a heading that a person would make: jumps to the start
 * of a word are free, and the letters skipped inside words add up to no more
 * than the query is long. "lgt dark" finds "Light or dark"; "tray" does not
 * find "Typography". Tried from every place the first letter occurs, because
 * the leftmost one is often the wrong word ("chat" in "Clicking a chat").
 */
export function headingMatch(q: string, heading: string): { score: number; indices: number[]; /** Letters passed over inside words. */ skipped: number } | null {
  const f = folded(heading), t = f.t, wanted = fold(q);
  if (!wanted) return null;
  let best: { score: number; indices: number[]; skipped: number } | null = null;
  for (let at = t.indexOf(wanted[0]!); at !== -1; at = t.indexOf(wanted[0]!, at + 1)) {
    const m = subsequence(wanted, t, at);
    if (!m) break;
    let skipped = 0;
    for (let i = 1; i < m.indices.length; i++) {
      if (!atWordStart(t, m.indices[i])) skipped += m.indices[i] - m.indices[i - 1] - 1;
    }
    if (skipped <= wanted.length && (!best || m.score < best.score)) best = { ...m, skipped };
  }
  return best && { ...best, indices: placed(f, best.indices) };
}
/** A name's score, behind every whole word when letters inside its words were passed over: "compete" is not first "Compare the…". */
const nameMatch = (q: string, name: string) => { const m = headingMatch(q, name); return m ? m.score + (m.skipped ? 6 : 0) : Infinity; };

/**
 * A palette row such as "Open board: Plans", by the name a person knows it by: its exact name comes before whatever only
 * begins with it. Part of the name stays behind what does the thing: "goal" is New goal before a board called Goals.
 */
export function namedScore(q: string, label: string, name?: string): number | null {
  // A word typed whole counts wherever it stands in the name: "peas" is "How to store dried peas" before letters scattered over another.
  const l = Math.min(nameMatch(q, label), wordPrefixAt(q, label) === -1 ? Infinity : 4.6 + label.length * 0.01), n = nameMatch(q, name ?? "");
  const best = Math.min(l, fold(name?.trim() ?? "") === fold(q) ? n : n + 4.5);
  return best === Infinity ? null : best;
}

/** A palette row by its second line: below the same match in a name, and last of all where the letters are only scattered over it. */
export function detailScore(q: string, detail: string): number | null {
  const m = headingMatch(q, detail);
  return m && m.score + (wordPrefixAt(q, detail) === -1 ? 15 : 3);
}

/** Long lines are cut to start near their first mark, so the mark is on screen. */
function snippet(text: string, marks: number[]): { detail: string; detailMarks: number[] } {
  const first = Math.min(...marks);
  if (!marks.length || first < 48) return { detail: text, detailMarks: marks };
  const cut = text.lastIndexOf(" ", first - 16) + 1;
  return { detail: "…" + text.slice(cut), detailMarks: marks.map((m) => m - cut + 1) };
}

function matchEntry(entry: SettingsEntry, q: string): Omit<SettingsHit, "entry"> | null {
  // The heading is what people remember, so it gets the forgiving match.
  const hm = headingMatch(q, entry.heading);
  if (hm) return { score: hm.score, headingMarks: hm.indices, detail: entry.description, detailMarks: [] };

  // Otherwise every word has to start a word somewhere in the section, so
  // "new tab" finds "Clicking a chat" by its option "Opens a new tab".
  const fields = [
    { text: entry.heading, cost: 0 },
    { text: entry.tabLabel, cost: 2 },
    { text: entry.description, cost: 4 },
    ...entry.keywords.map((text) => ({ text, cost: 6 })),
  ];
  let score = 10;
  const headingMarks: number[] = [];
  let detail = "";
  let detailMarks: number[] = [];
  for (const word of q.split(/\s+/)) {
    // A label that begins with the word is a name for it; one that has it further on only mentions it.
    const named = (f: (typeof fields)[number]) => f.cost === 6 && wordPrefixAt(word, f.text) === 0;
    const f = fields.find((f) => f.cost < 6 && wordPrefixAt(word, f.text) !== -1) ?? fields.find(named) ?? fields.find((f) => wordPrefixAt(word, f.text) !== -1);
    if (!f) return null;
    const marks = wordMarks(word, f.text)!;
    score += f.cost - (named(f) ? 1 : 0);
    if (f.text === entry.heading) headingMarks.push(...marks);
    else if (f.cost >= 4 && (!detail || detail === f.text)) {
      detail = f.text;
      detailMarks = [...detailMarks, ...marks];
    }
  }
  return detail ? { score, headingMarks, ...snippet(detail, detailMarks) } : { score, headingMarks, detail: entry.description, detailMarks: [] };
}

/** One entry's score against `query` (lower is better), or null — for the command palette. */
export function scoreSetting(entry: SettingsEntry, query: string): number | null {
  const q = query.trim().replace(/\s+/g, " ");
  return q ? (matchEntry(entry, q)?.score ?? null) : null;
}

/** Every section matching `query`, best first. */
export function searchSettings(index: SettingsEntry[], query: string, limit = 50): SettingsHit[] {
  const q = query.trim().replace(/\s+/g, " ");
  if (!q) return [];
  const hits: SettingsHit[] = [];
  for (const entry of index) {
    const m = matchEntry(entry, q);
    if (m) hits.push({ entry, ...m });
  }
  // Stable sort keeps the tabs' own order between equal scores.
  return hits.sort((a, b) => a.score - b.score).slice(0, limit);
}

/** Hits grouped by tab, the tab with the best hit first. */
export function groupByTab(hits: SettingsHit[]): { tab: string; tabLabel: string; hits: SettingsHit[] }[] {
  const groups = new Map<string, { tab: string; tabLabel: string; hits: SettingsHit[] }>();
  for (const h of hits) {
    const g = groups.get(h.entry.tab) ?? { tab: h.entry.tab, tabLabel: h.entry.tabLabel, hits: [] };
    g.hits.push(h);
    groups.set(h.entry.tab, g);
  }
  return [...groups.values()];
}

/** Split `text` into runs, marked where `marks` says, for rendering a match. */
export function markRuns(text: string, marks: number[]): { text: string; hit: boolean }[] {
  const set = new Set(marks);
  const runs: { text: string; hit: boolean }[] = [];
  for (let i = 0; i < text.length; i++) {
    const hit = set.has(i);
    const last = runs[runs.length - 1];
    if (last && last.hit === hit) last.text += text[i];
    else runs.push({ text: text[i], hit });
  }
  return runs;
}
