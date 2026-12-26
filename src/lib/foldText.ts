/** Text as a search box compares it: case and Latin accents aside, however the accent was typed. Japanese and Thai marks stay, and й and ї are letters of their own; only ё is е, as in the search of all chats (`search.rs`). */
export const fold = (s: string): string => /^[\0-\x7f]*$/.test(s) ? s.toLowerCase()
  : s.normalize("NFC").replace(/[^\u0400-\u04ff]+/g, (part) => part.normalize("NFD").replace(/[\u0300-\u036f]/g, "")).toLowerCase().replace(/ς/g, "σ").replace(/ё/g, "е").normalize("NFC");

/** `fold(text)` letter by letter. A letter and its marks (a Korean syllable and its parts) are folded together; `from[i]`
 *  is where unit `i` of `t` came from, and one more entry says where `text` ends. */
export function foldFrom(text: string): { t: string; from: number[] } {
  let t = "";
  const from: number[] = [];
  for (const m of text.matchAll(/[\u1100-\u1112][\u1161-\u1175][\u11a8-\u11c2]?|\P{M}\p{M}*|\p{M}+/gu)) {
    const f = fold(m[0]);
    for (let i = 0; i < f.length; i++) from.push(m.index);
    t += f;
  }
  from.push(text.length);
  return { t, from };
}

/** Where any of `words` is in `text` as `fold` sees it, as [from, to) in `text` itself, so a mark never leaves its letter. A space matches any run of them, but not a blank line: what is either side of one is drawn apart. */
export function foundIn(text: string, words: readonly string[]): [number, number][] {
  const wanted = words.map((w) => fold(w).replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\s+/g, "(?=\\s)[^\\S\\n]*(?:\\n[^\\S\\n]*)?")).filter(Boolean);
  if (!wanted.length) return [];
  // Find in chat asks this of every message at every key: letter by letter only where a letter's length changes.
  const re = new RegExp(wanted.join("|"), "g"), whole = fold(text);
  if (whole.search(re) < 0) return [];
  if (whole.length === text.length && !/\p{M}/u.test(text)) return [...whole.matchAll(re)].map((m) => [m.index, m.index + m[0].length]);
  const { t: folded, from } = foldFrom(text);
  return [...folded.matchAll(re)].map((m) => {
    let end = m.index + m[0].length;
    while (from[end] === from[end - 1]) end++; // the rest of a letter that folds to several
    return [from[m.index]!, from[end]!];
  });
}

/** `text` cut at each place found: every second piece is one. */
export function splitAtFound(text: string, words: readonly string[]): string[] {
  const out: string[] = [];
  let at = 0;
  for (const [a, b] of foundIn(text, words)) { out.push(text.slice(at, a), text.slice(a, b)); at = b; }
  out.push(text.slice(at));
  return out;
}
