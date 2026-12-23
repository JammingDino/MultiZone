// The maths of a shared board, typeset over its canvas as the board itself does it (BoardTab's syncMath): the painter
// draws none of it. Fetched only for a board with a formula on it. This page's policy allows KaTeX's inline styles.
import katex from "katex";
import "katex/contrib/mhchem";
import "katex/dist/katex.min.css";
import { inlineTex, mathKey, mathSizes, type View } from "@/lib/board";
import type { BoardItem } from "@/lib/types";

const made = new Map<string, HTMLElement>();

/** Typeset `items`' maths in `layer`; true when a size is news, so what is drawn round it is drawn again. */
export function showMaths(layer: HTMLElement, items: BoardItem[], view: View, ink: string): boolean {
  layer.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.z})`;
  const seen = new Map<string, number>(), shown: [string, HTMLElement][] = [];
  for (const item of items) {
    const it = item.t === "math" ? item : inlineTex(item);
    if (!it) continue;
    const size = mathKey(it), nth = seen.get(size) ?? 0, key = `${nth}|${size}`;
    seen.set(size, nth + 1);
    let el = made.get(key);
    if (!el) {
      el = document.createElement("div");
      el.style.cssText = `position:absolute;left:0;top:0;transform-origin:0 0;white-space:nowrap;line-height:1.25;font-size:${it.size}px`;
      el.innerHTML = katex.renderToString(it.s, { throwOnError: false });
      made.set(key, el);
      layer.append(el);
    }
    el.style.color = it.c === "ink" ? ink : it.c;
    el.style.transform = `translate(${it.x}px, ${it.y}px)`;
    shown.push([key, el]);
  }
  const keep = new Set(shown.map(([k]) => k));
  for (const [k, el] of made) if (!keep.has(k)) { el.remove(); made.delete(k); }
  let news = false;
  for (const [key, el] of shown) {
    const size = key.slice(key.indexOf("|") + 1), was = mathSizes.get(size);
    if (el.offsetWidth && (was?.[0] !== el.offsetWidth || was[1] !== el.offsetHeight)) { mathSizes.set(size, [el.offsetWidth, el.offsetHeight]); news = true; }
  }
  return news;
}
