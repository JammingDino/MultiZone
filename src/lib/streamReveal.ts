/**
 * How streamed text arrives on screen (0.18.3).
 *
 * A model's tokens do not come evenly: a burst of forty characters, a pause, a
 * burst of three. Shown as they land, an answer lurches. Two things smooth it:
 *
 * - **Pacing** (`step`): the view reveals characters at a rate proportional to
 *   how far it is behind, so bursts are spread out and pauses are bridged. It
 *   trails the model by about `smoothMs`, and keeps going after the stream
 *   ends until it has caught up.
 * - **A reveal animation** (`rehypeReveal`): each newly shown character or
 *   word is its own span with a CSS animation that plays when it mounts.
 *   React keys spans by position, so text already on screen never replays.
 */

export type RevealUnit = "char" | "word" | "adaptive";

/** Slowest the reveal ever goes, chars/ms, so the last few characters come. */
const MIN_RATE = 0.03;
/** Above this (chars/ms), "adaptive" reveals whole words — fast text reads better in words. */
const WORD_RATE = 0.06;

/**
 * One tick of the reveal. `pos` is the fractional position reached so far,
 * `shown` how many characters are on screen; returns the new position and how
 * far to show. Pure, so the pacing is testable without a clock.
 */
export function step(
  src: string,
  pos: number,
  shown: number,
  dt: number,
  smoothMs: number,
  unit: RevealUnit,
): { pos: number; end: number } {
  const len = src.length;
  if (smoothMs <= 0 || pos >= len) return { pos: len, end: len };
  const rate = Math.max((len - pos) / smoothMs, MIN_RATE);
  const next = Math.min(len, pos + rate * dt);
  let end = Math.floor(next);
  // By word: stop before a word still being revealed, so words land whole.
  if (end < len && (unit === "word" || (unit === "adaptive" && rate > WORD_RATE))) {
    while (end > shown && !/\s/.test(src[end - 1])) end--;
  }
  // Never inside a character: half an emoji draws as a broken glyph or as its parts.
  if (end < len && end > shown) end = Math.max(shown, graphemes.segment(src).containing(end)?.index ?? end);
  return { pos: next, end: Math.max(end, shown) };
}

type HNode = { type: string; tagName?: string; value?: string; properties?: Record<string, unknown>; children?: HNode[] };

/** Left whole: their contents are read as text (code, tables) or already laid out (math). */
function skip(n: HNode): boolean {
  if (n.tagName && ["pre", "code", "table", "svg", "math"].includes(n.tagName)) return true;
  const cls = n.properties?.className;
  return Array.isArray(cls) && cls.some((c) => String(c).startsWith("katex"));
}

const span = (className: string[], children: HNode[]): HNode => ({
  type: "element",
  tagName: "span",
  properties: { className },
  children,
});

/** Characters as the reader sees them: a flag, a skin tone or a ZWJ emoji split into spans draws as its parts. */
const graphemes = new Intl.Segmenter();
const chars = (s: string) => Array.from(graphemes.segment(s), (g) => g.segment);

/** A colour glyph ignores `color`, so a token with an emoji is marked to fade by opacity (styles.css). */
const tokClass = (s: string) => (/\p{Extended_Pictographic}|\p{Regional_Indicator}|\uFE0F/u.test(s) ? ["mz-tok", "mz-emo"] : ["mz-tok"]);

/** Words per run; see `rehypeReveal`. */
const RUN_WORDS = 32;

/**
 * Rehype plugin: split text into word spans (`mz-w`), and — unless revealing
 * by word — each word into character spans. The animated span is `mz-tok`:
 * the word itself by word, each character otherwise. Whitespace stays plain
 * text, so lines wrap exactly as they would without it.
 *
 * "Adaptive" text mostly comes in whole words, whose characters would all fade
 * as one: such a word is one span, and only a word first seen half written has
 * its characters. `seen` keeps which it was, for a word that changed shape
 * would play again. `whole` says that the last word shown is complete.
 *
 * Each text node's words go in runs of `RUN_WORDS` (`<mz-run>`, inline). A run
 * with two more after it has long finished animating, so it is plain text:
 * a long paragraph keeps a few hundred spans, not one per character, and
 * style and layout stay cheap per tick. React keys siblings by tag name and
 * count, so a run turning into text never re-keys (and replays) the spans of
 * the runs after it.
 */
export function rehypeReveal({ unit, seen, whole }: { unit: RevealUnit; seen?: Map<string, boolean>; whole?: boolean }) {
  const wordAsOne = (key: string, last: boolean): boolean => {
    if (unit !== "adaptive" || !seen) return unit === "word";
    if (!seen.has(key)) seen.set(key, !last || !!whole);
    return seen.get(key)!;
  };
  const tok = (piece: string, asOne: boolean): HNode =>
    /^\s/.test(piece)
      ? { type: "text", value: piece }
      : asOne
        ? span(["mz-w", ...tokClass(piece)], [{ type: "text", value: piece }])
        : span(["mz-w"], chars(piece).map((ch) => span(tokClass(ch), [{ type: "text", value: ch }])));
  let nodes = 0;
  const runs = (text: string, end: boolean): HNode[] => {
    const node = nodes++;
    const groups: string[][] = [];
    let words = RUN_WORDS;
    for (const piece of text.match(/\s+|\S+/g) ?? []) {
      const word = !/^\s/.test(piece);
      if (word && words === RUN_WORDS) { groups.push([]); words = 0; }
      if (!groups.length) groups.push([]);
      groups[groups.length - 1].push(piece);
      if (word) words++;
    }
    return groups.map((g, i) => ({
      type: "element",
      tagName: "mz-run",
      properties: {},
      children: i < groups.length - 2 ? [{ type: "text", value: g.join("") }] : g.map((p, j) => tok(p, wordAsOne(`${node}:${i}:${j}`, end && i === groups.length - 1 && j === g.length - 1))),
    }));
  };
  /** `end`: nothing comes after this node. A newline between two blocks is not text a reader sees. */
  const walk = (node: HNode, end: boolean) => {
    if (!node.children) return;
    const out: HNode[] = [], last = node.children.map((c) => c.type !== "text" || !!c.value?.trim()).lastIndexOf(true);
    node.children.forEach((child, i) => {
      if (child.type === "text" && child.value) out.push(...runs(child.value, end && i >= last));
      else {
        if (child.type === "element" && !skip(child)) walk(child, end && i >= last);
        out.push(child);
      }
    });
    node.children = out;
  };
  return (tree: HNode) => { nodes = 0; walk(tree, true); };
}

/**
 * Ease-out in steps of `stepMs`, for the fade of new text. A colour is animated on the main thread, at whatever rate the
 * screen runs: 60 steps a second look the same at 240 Hz and draw a quarter of the frames. A step is a whole part of a
 * stream tick (`motionStep`), so the fades running at one moment step together.
 */
export function fadeSteps(ms: number, stepMs: number): string {
  const n = Math.max(1, Math.round(ms / stepMs)), at = (i: number) => `${+((100 * i) / n).toFixed(2)}%`;
  return `linear(${Array.from({ length: n }, (_, i) => `${+(1 - (1 - i / n) ** 1.7).toFixed(3)} ${at(i)} ${at(i + 1)}`).join(", ")})`;
}
