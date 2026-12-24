import katex from "katex";

/** Typesets a board's formula in `el`. What KaTeX gives up on altogether (brackets thousands deep, which a guest can type) stays its words: thrown, it closed the page the board was on. */
export function typesetIn(el: HTMLElement, tex: string) {
  try { el.innerHTML = katex.renderToString(tex, { throwOnError: false }); } catch { el.textContent = tex; }
}
