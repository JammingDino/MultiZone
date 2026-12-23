// Maths in Markdown, by KaTeX. On its own so a guest's page loads it only for a chat with a formula in it.
import katex from "katex";
import rehypeKatex from "rehype-katex";
// Registers `\ce{…}` and `\pu{…}` on the KaTeX instance rehype-katex uses —
// chemistry is half of what a study project is about for some people.
import "katex/contrib/mhchem";

/**
 * Shorthands models reach for that KaTeX does not define — the blackboard
 * sets, physics-style derivatives, siunitx-style units. Without them the whole
 * equation renders as a red error over one unknown command.
 */
const KATEX_MACROS: Record<string, string> = {
  "\\R": "\\mathbb{R}",
  "\\N": "\\mathbb{N}",
  "\\Z": "\\mathbb{Z}",
  "\\Q": "\\mathbb{Q}",
  "\\C": "\\mathbb{C}",
  "\\E": "\\mathbb{E}",
  "\\abs": "\\left\\lvert #1 \\right\\rvert",
  "\\norm": "\\left\\lVert #1 \\right\\rVert",
  "\\set": "\\left\\{ #1 \\right\\}",
  "\\dd": "\\mathrm{d}",
  "\\dv": "\\frac{\\mathrm{d} #1}{\\mathrm{d} #2}",
  "\\pdv": "\\frac{\\partial #1}{\\partial #2}",
  "\\Var": "\\operatorname{Var}",
  "\\Cov": "\\operatorname{Cov}",
  "\\argmax": "\\operatorname*{arg\\,max}",
  "\\argmin": "\\operatorname*{arg\\,min}",
  "\\sgn": "\\operatorname{sgn}",
  "\\tr": "\\operatorname{tr}",
  "\\rank": "\\operatorname{rank}",
  "\\degree": "^{\\circ}",
  "\\celsius": "{}^{\\circ}\\mathrm{C}",
  "\\ohm": "\\Omega",
  "\\unit": "\\,\\mathrm{#1}",
  "\\si": "\\mathrm{#1}",
  "\\SI": "#1\\,\\mathrm{#2}",
  "\\num": "#1",
};

/**
 * KaTeX settings. Lenient: a model's LaTeX is close to LaTeX, not KaTeX, and
 * one unsupported command should cost that command, not the equation.
 * `macros` is a fresh object each time the processor is built — every render
 * — so a `\newcommand` reaches the rest of its message, and neither leaks into
 * other messages nor collides with itself when a streaming message re-renders.
 */
const lenient = () => ({ strict: "ignore" as const, throwOnError: false, trust: false, macros: { ...KATEX_MACROS } });
type HNode = { type: string; tagName?: string; value?: string; properties?: Record<string, unknown>; children?: HNode[] };
const FORMULA = /^<span class="(katex(?:-display)?)">(.*)<\/span>$/s;

/** rehype-katex as it comes, with our settings: what `rehypeKatexHtml` is held to (scripts/markdown-math.test.mjs). */
export function rehypeKatexLenient(this: unknown) {
  return (rehypeKatex as (this: unknown, o: object) => unknown).call(this, lenient());
}

/** KaTeX's HTML with each style under another name, for a page whose policy refuses a style written in HTML (a guest's):
 *  the page sets them through the elements. Words have their quotes escaped, so only attributes match. */
export const stylesLater = (html: string) => html.replaceAll(' style="', ' data-css="');

/**
 * A formula stays the HTML KaTeX wrote, in one `<mz-math>` (Markdown.tsx, GuestMarkdown.tsx), for the browser to
 * read. rehype-katex reads it into a tree, and that becomes a React element for each of the 300 or so pieces of a formula:
 * half of the wait for a chat full of maths. It reads it with a DOMParser, too, which a guest page's policy logs a refusal
 * for at every style. What KaTeX can't read at all is left to it.
 */
export function rehypeKatexHtml(this: unknown) {
  const options = lenient();
  const rest = (rehypeKatex as (this: unknown, o: object) => (tree: HNode, file: unknown) => void).call(this, options);
  const walk = (node: HNode) => node.children?.forEach((child, i) => {
    const code = child.tagName === "pre" ? child.children?.[0] : child, kind = code?.properties?.className;
    if (code?.tagName !== "code" || !Array.isArray(kind) || !kind.includes("language-math")) return walk(child);
    const tex = code.children?.[0]?.value ?? "";
    try {
      const [, className, html] = FORMULA.exec(katex.renderToString(tex, { ...options, displayMode: code !== child || kind.includes("math-display") })) ?? [];
      // Its text is the formula as written: what a table sorts and copies.
      if (html) node.children![i] = { type: "element", tagName: "mz-math", properties: { className: [className], html }, children: [{ type: "text", value: tex }] };
    } catch { /* left to rehype-katex, which shows what is wrong */ }
  });
  return (tree: HNode, file: unknown) => { walk(tree); rest(tree, file); };
}

/** `\newcommand{\R}` on a name defined above would be an error; make it a redefinition. */
const OURS = new RegExp(
  `\\\\newcommand(\\s*\\{?\\s*\\\\(?:${Object.keys(KATEX_MACROS).map((k) => k.slice(1)).join("|")})(?![a-zA-Z]))`,
  "g",
);
export const ownMacros = (src: string) => (src.includes("\\newcommand") ? src.replace(OURS, "\\renewcommand$1") : src);
