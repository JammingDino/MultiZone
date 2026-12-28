/** Text in any script, cut, wrapped and set beside other text. Import-free, so `node --test` loads it directly. */

const graphemes = new Intl.Segmenter();
/** At most `max` units of `s`, never ending inside a letter and its marks or inside an emoji. */
export const cut = (s: string, max: number): string => s.length <= max ? s : s.slice(0, graphemes.segment(s).containing(Math.max(0, max))!.index);

const RTL = "[\\u0590-\\u08FF\\uFB1D-\\uFDFF\\uFE70-\\uFEFC\\u{10800}-\\u{10FFF}\\u{1E800}-\\u{1EFFF}]";
const runs = new RegExp(`(${RTL}+)`, "u"), anyRtl = new RegExp(RTL, "u");

export const hasRtl = (s: string): boolean => anyRtl.test(s);
/** Does `s` read right to left, going by its first letter, as `dir="auto"` does? */
export const startsRtl = (s: string): boolean => anyRtl.test(/\p{L}/u.exec(s)?.[0] ?? "");

const turns = /[\u202A-\u202E\u2066-\u2069]/; // characters that change the direction of what follows
/** A name inside the app's own sentence: whatever it is written in, the words round it keep their order. `ltr` for a file or
 *  address, whose ending then stays at the right end. */
export const isolated = (name: string, ltr = false): string => !anyRtl.test(name) && !turns.test(name) ? name
  : `${ltr ? "\u2066" : "\u2068"}${name.replace(/[\u2066-\u2069]/g, "").replace(/(?=[\\/])/g, ltr ? "\u200E" : "")}\u2069`;

/** A name by itself in a box that cuts it, such as a tab: a file's name is isolated left to right (above), so the box took
 *  the line to read that way and cut an Arabic or Hebrew name's start. The mark in front says which way it is read. */
export const titled = (name: string): string => (startsRtl(name) ? `\u200F${name}` : name);

/** A command or path on one line, its words in the order typed. */
export const inOrder = (line: string): string => anyRtl.test(line) ? line.split(runs).map((s, i) => (i % 2 ? `\u2068${s}\u2069` : s)).join("") : line;
/** `inOrder` for a block that may be copied: every second piece goes in a `<bdi>`, with no character added. */
export const orderedPieces = (text: string): string[] => text.split(runs);

// Japanese, Chinese, Thai, Lao, Khmer and Burmese put no spaces between words.
const unspaced = /[\u0E00-\u0EFF\u1000-\u109F\u1780-\u17FF\u3040-\u30FF\u3400-\u9FFF\uF900-\uFAFF\uFF00-\uFF60\u{20000}-\u{3FFFF}]/u;
const words = new Intl.Segmenter(undefined, { granularity: "word" });
/** A line as the pieces it may wrap between: its words with their spaces, punctuation kept with the word it belongs to. */
export function breakable(line: string): string[] {
  if (!unspaced.test(line)) return line.split(/(?<= )/);
  const out: string[] = [];
  for (const { segment, isWordLike } of words.segment(line)) {
    const last = out[out.length - 1];
    if (last !== undefined && (/[\p{Ps}\p{Pi}]$/u.test(last) || (!isWordLike && !/^[\p{Ps}\p{Pi}]/u.test(segment)))) out[out.length - 1] += segment;
    else out.push(segment);
  }
  return out;
}

// Neutral at its start, a bare path in an Arabic or Hebrew sentence had its first slash shown at its other end.
const bare = /((?<![\w.~:/-])(?:(?:~|\.{1,2})?\/[\w.~/-]*[\w/]|[A-Za-z]:\\[\w.~\\-]*[\w\\]))/;
/** `text` in pieces, every second one a path to be kept left to right. */
export const barePaths = (text: string): string[] => (anyRtl.test(text) ? text.split(bare) : [text]);

type Hast = { type: string; tagName?: string; value?: string; properties?: Record<string, unknown>; children?: Hast[] };
/** `barePaths` for a parsed answer: each path outside code goes in a `<bdi dir="ltr">`. */
export function rehypeBarePaths() {
  const walk = (node: Hast) => {
    if (node.tagName === "code" || node.tagName === "pre" || !node.children) return;
    node.children = node.children.flatMap((c) => {
      walk(c);
      const parts = c.type === "text" ? barePaths(c.value ?? "") : [];
      return parts.length < 2 ? [c] : parts.map((value, i): Hast => (i % 2 ? { type: "element", tagName: "bdi", properties: { dir: "ltr" }, children: [{ type: "text", value }] } : { type: "text", value }));
    });
  };
  return walk;
}
