/** `text` split at `sep`, outside brackets, parentheses and quotes. */
function splitAt(text: string, sep: RegExp): string[] {
  const out = [""];
  let depth = 0, quote = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "\\") { out[out.length - 1] += c + (text[++i] ?? ""); continue; }
    if (quote) { if (c === quote) quote = ""; }
    else if (c === '"' || c === "'") quote = c;
    else if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (!depth && sep.test(c)) { out.push(""); continue; }
    out[out.length - 1] += c;
  }
  return out.map((s) => s.trim());
}

/** [ids, classes and attributes, tags] of a selector of only those, else null: a browser that doesn't know a `:state` drops the whole rule, but only that part of an `:is()`. */
function weight(sel: string): [number, number, number] | null {
  const bare = sel.replace(/\[[^\]]*\]/g, ".a").replace(/\\./g, "a");
  if (/[(&:]/.test(bare)) return null;
  const n = (re: RegExp) => bare.match(re)?.length ?? 0;
  return [n(/#/g), n(/\./g), n(/(?:^|[\s>+~])[a-z]/gi)];
}

/**
 * `.a :is(.b, .c)` as `.a .b, .a .c`, and `:where(.a .b, .a .c)` as `:where(.a .b), :where(.a .c)`.
 *
 * A browser files each rule under a class, id or tag of the element it is for, and tries on an element only the rules
 * filed under what that element has. A list in `:is()` or `:where()` can't be filed, so such a rule is tried on every
 * element there is. The tiles' style sheet and the board's held some eighty of them: half of what styling a chat full
 * of maths cost (T222). The weight of a rule stays: `:is()` weighs as its heaviest, so a lighter one has its class
 * said again to make up for it, and a list where that can't be done stays as it is.
 */
export function bucketed(selector: string): string[] {
  const last = splitAt(selector, /[\s>+~]/).at(-1)!, head = selector.slice(0, selector.lastIndexOf(last));
  // Filed under a name of its own already, or no list to take apart.
  const list = /^((?:\[[^\]]*\]|:[a-z-]+(?![a-z-(]))*):(is|where)\(/i.exec(last);
  if (!list) return [selector];
  const from = list[0].length;
  let to = from;
  for (let depth = 1; to < last.length; to++) if (last[to] === "(") depth++; else if (last[to] === ")" && !--depth) break;
  const parts = splitAt(last.slice(from, to), /,/), [before, after] = [list[1], last.slice(to + 1)];
  if (parts.length < 2) return [selector];
  if (list[2] === "where") return parts.flatMap((p) => bucketed(`${head}${before}:where(${p})${after}`));
  const weights = parts.map(weight);
  if (weights.some((w) => !w || w[0] !== weights[0]![0] || w[2] !== weights[0]![2])) return [selector];
  const most = Math.max(...weights.map((w) => w![1])), out: string[] = [];
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i]!;
    const own = /\.(?:\\.|[\w-])+/.exec(splitAt(p, /[\s>+~]/).at(-1)!)?.[0], short = most - weights[i]![1];
    // A part of more than one step (`.b > .c`) goes wherever `.a` is further out, which only `:is()` says.
    if ((short && !own) || (head && splitAt(p, /[\s>+~]/).length > 1)) return [selector];
    if (before && !/^[.#[]/.test(p)) return [selector];
    out.push(`${head}${before}${p}${(own ?? "").repeat(short)}${after}`);
  }
  return out;
}

/** Trellis's `box-sizing: border-box` for all but what is in a tab: tried on everything in every tab, and Tailwind's own reset says it already. */
export const TRELLIS_RESET = /^:where\(\.trellis\) :where\(\*:not\(/;

/** The word on a drop's outline is right inside it: as "somewhere inside", all the way up was looked through for every span. */
export const outlineWord = (selector: string) => selector.replace(/(\[data-trellis-part="(?:snap-preview|marquee-target)"\]) span/g, "$1 > span");

/** As a PostCSS plugin (vite.config.ts). */
export const cssBuckets = {
  postcssPlugin: "mz-css-buckets",
  Rule(rule: { selectors: string[]; remove(): void }) {
    if (TRELLIS_RESET.test(rule.selectors[0])) return rule.remove();
    const out = rule.selectors.flatMap((s) => bucketed(outlineWord(s)));
    if (out.length > rule.selectors.length) rule.selectors = out;
  },
};
