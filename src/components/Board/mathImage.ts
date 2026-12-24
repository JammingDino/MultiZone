import { typesetIn } from "@/lib/boardTex";
import type { BoardMath } from "@/lib/types";

const toData = (b: Blob) => new Promise<string>((res) => { const r = new FileReader(); r.onload = () => res(String(r.result)); r.readAsDataURL(b); });

let css: Promise<string> | null = null;
/** KaTeX's stylesheet with its fonts inlined: a picture drawn from SVG cannot fetch anything of its own. */
export function katexCss(): Promise<string> {
  css ??= (async () => {
    let out = "";
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRule[];
      try { rules = Array.from(sheet.cssRules); } catch { continue; }
      for (const r of rules) {
        if (r instanceof CSSFontFaceRule && /KaTeX/.test(r.style.getPropertyValue("font-family"))) {
          const url = /url\(["']?([^"')]+\.woff2)["']?\)/.exec(r.cssText)?.[1];
          if (!url) continue;
          const data = await fetch(new URL(url, sheet.href ?? location.href)).then((x) => x.blob()).then(toData).catch(() => null);
          if (data) out += `@font-face{font-family:${r.style.getPropertyValue("font-family")};font-style:${r.style.getPropertyValue("font-style") || "normal"};font-weight:${r.style.getPropertyValue("font-weight") || "normal"};src:url(${data}) format("woff2")}`;
        } else if (r.cssText.includes(".katex")) out += r.cssText;
      }
    }
    return out;
  })();
  return css;
}

const made = new Map<string, Promise<{ img: HTMLImageElement; w: number; h: number } | null>>();

/** A picture of one maths item as the page typesets it (KaTeX), for a PNG of the board; null if the picture cannot be made. */
export function mathImage(it: BoardMath, ink: string): Promise<{ img: HTMLImageElement; w: number; h: number } | null> {
  const colour = it.c === "ink" ? ink : it.c, key = `${colour}\n${it.size}\n${it.s}`;
  let p = made.get(key);
  if (!p) {
    p = (async () => {
      const probe = document.createElement("div");
      probe.style.cssText = `position:fixed;left:-9999px;top:0;white-space:nowrap;line-height:1.25;font-size:${it.size}px`;
      // In a box of its own: where KaTeX gives up the words would sit in `probe` itself, and go into the picture off screen with it.
      const set = probe.appendChild(document.createElement("span"));
      typesetIn(set, it.s);
      document.body.append(probe);
      await document.fonts.ready; // KaTeX's fonts load when first used; measure with them
      const [w, h] = [probe.offsetWidth + 8, probe.offsetHeight + 4];
      const xhtml = new XMLSerializer().serializeToString(set); // well-formed, as a picture needs
      probe.remove();
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><foreignObject width="100%" height="100%"><div xmlns="http://www.w3.org/1999/xhtml" style="white-space:nowrap;line-height:1.25;font-size:${it.size}px;color:${colour}"><style><![CDATA[${await katexCss()}]]></style>${xhtml}</div></foreignObject></svg>`;
      const img = new Image();
      img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
      await img.decode();
      return { img, w, h };
    })().catch(() => null);
    if (made.size >= 200) made.delete(made.keys().next().value!); // a long session of edits must not keep every formula's picture
    made.set(key, p);
  }
  return p;
}
