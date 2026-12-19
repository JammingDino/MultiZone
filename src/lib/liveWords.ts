// Live words while a notebook records in a page (docs/NOTEBOOK.md): the same joining the computer does (notebook.rs, live_join).

/** Audio since the last settled chunk that is long enough to settle. */
export const LIVE_CHUNK_SECONDS = 10;
const SHOWN = 600;

/** What was settled, then the newest guess; whisper's markers for silence are left out. */
export function liveJoin(settled: string, next: string): string {
  const n = next.trim(), s = settled.trim();
  if (!n || /^[[(][^\])]*[\])]$/.test(n)) return s;
  return s ? `${s} ${n}` : n;
}

/** The last SHOWN characters, starting at a whole word. */
export function liveLast(text: string, max = SHOWN): string {
  if (text.length <= max) return text;
  const cut = text.slice(text.length - max), i = cut.indexOf(" ");
  return `…${i < 0 ? cut : cut.slice(i + 1)}`;
}
