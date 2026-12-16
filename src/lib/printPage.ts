/**
 * What a page printed from a window of its own (`printHtml`: the Mac, the
 * phone) must carry with it. It is served from elsewhere, so it can load
 * nothing of this page's: not its stylesheets, and not the fonts typeset maths
 * is drawn with, without which a fraction prints as loose letters.
 */

async function dataUrl(url: string): Promise<string> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`could not read ${url}`);
  const blob = await res.blob();
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = () => reject(r.error);
    r.readAsDataURL(blob);
  });
}

/** `css` with each woff2 font it names replaced by what `load` answers for it. */
export async function inlineFonts(css: string, load: (url: string) => Promise<string>): Promise<string> {
  const urls = [...new Set([...css.matchAll(/url\(\s*["']?([^"')]+\.woff2)["']?\s*\)/g)].map((m) => m[1]))];
  const fonts = new Map(await Promise.all(urls.map(async (u) => [u, await load(u)] as const)));
  return css.replace(/url\(\s*["']?([^"')]+\.woff2)["']?\s*\)/g, (_, u: string) => `url("${fonts.get(u)}")`);
}

/** This page's styles as one `<style>`, fonts inside. */
export async function inlineStyles(): Promise<string> {
  const css = await Promise.all(
    [...document.querySelectorAll<HTMLStyleElement | HTMLLinkElement>('style, link[rel="stylesheet"]')].map(async (n) => {
      const href = n instanceof HTMLLinkElement ? n.href : null;
      const text = href ? await (await fetch(href)).text() : (n.textContent ?? "");
      return inlineFonts(text, (u) => dataUrl(new URL(u, href ?? document.baseURI).href));
    }),
  );
  return `<style>${css.join("\n")}</style>`;
}

/** The HTML inside `node`, its pictures inside it too. One on another site, which this page may not read, is left to load. */
export async function inlineHtml(node: HTMLElement): Promise<string> {
  const copy = node.cloneNode(true) as HTMLElement;
  await Promise.all(
    [...copy.querySelectorAll("img")]
      .filter((i) => i.src && !i.src.startsWith("data:"))
      .map((i) => dataUrl(i.src).then((u) => { i.removeAttribute("srcset"); i.src = u; }, () => {})),
  );
  return copy.innerHTML;
}
