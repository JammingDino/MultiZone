/**
 * Pictures from the web in answers: whether one may be fetched. A picture's address can carry what is in the chat
 * to whoever runs the site, so hostile text (a web page, a mail) can make a model leak it just by being drawn.
 * Everything that draws what a model wrote asks here first.
 */
import { useSyncExternalStore } from "react";

export type WebPictures = "show" | "ask" | "never";
export type PictureRules = { mode: WebPictures; sites: string[] };

const KEPT = "mz.webPictures";
/** What the last window stored, so nothing loads before the settings are read; with nothing kept, ask. */
function kept(): PictureRules {
  try {
    const k = JSON.parse(localStorage.getItem(KEPT)!);
    if (k && Array.isArray(k.sites)) return k;
  } catch { /* none kept, or no storage */ }
  return { mode: "ask", sites: [] };
}
let rules = kept();
/** Addresses (and diagrams) whose "Show" was pressed, until the window closes. */
const shown = new Set<string>();
let stamp = 0;
const watching = new Set<() => void>();
const tell = () => { stamp++; watching.forEach((f) => f()); };
export const onPictureRules = (f: () => void) => { watching.add(f); return () => void watching.delete(f); };
/** Redraws the caller when the setting, the sites or a Show press changes. */
export const usePictureRules = (): PictureRules => (useSyncExternalStore(onPictureRules, () => stamp, () => stamp), rules);
export const pictureRules = () => rules;

export function setPictureRules(mode: WebPictures, sites: string[]) {
  if (rules.mode === mode && rules.sites.join("\n") === sites.join("\n")) return;
  rules = { mode, sites };
  try { localStorage.setItem(KEPT, JSON.stringify(rules)); } catch { /* private window */ }
  tell();
}

/** The site `url` would be fetched from, or null when it stays on this computer (data, the chat's files, this app). */
export function webSite(url: string): string | null {
  let u: URL;
  // "https:host" is a path to a page of the same scheme and another site to any other: always read it as a site.
  const whole = url.replace(/[\t\r\n]/g, "").trim().replace(/^(https?):(?![/\\])/i, "$1://");
  try { u = new URL(whole, "https://relative.invalid/"); } catch { return null; }
  if (u.protocol !== "http:" && u.protocol !== "https:") return null;
  const h = u.hostname.replace(/\.$/, "");
  const own = typeof location === "undefined" ? "" : location.hostname;
  if (h === "relative.invalid" || h === own || h === "localhost" || h.endsWith(".localhost") || h === "[::1]" || /^127(\.\d+){3}$/.test(h)) return null;
  return h;
}

/** Pictures a guest put on a shared board: each waits for a press, whatever the setting. */
const guests = new Set<string>();
export const holdBack = (url: string) => void guests.add(url);

export function mayLoad(url: string): boolean {
  const site = webSite(url);
  if (guests.has(url)) return rules.mode !== "never" && (shown.has(url) || (rules.mode === "ask" && !!site && rules.sites.includes(site)));
  if (!site || rules.mode === "show") return true;
  return rules.mode === "ask" && (shown.has(url) || rules.sites.includes(site));
}

/** Held back now, and a press shows it. */
export const mayAsk = (url: string) => !mayLoad(url) && (rules.mode === "ask" || (rules.mode === "show" && guests.has(url)));

export function showOnce(key: string) { shown.add(key); tell(); }
export const wasShown = (key: string) => rules.mode === "ask" && shown.has(key);

/**
 * Whether a diagram's source or a page could fetch anything: it isn't parsed, so this errs towards yes. Mermaid
 * reads `#58;`, `&#x3a;`, `&colon;` and CSS escapes as the characters they stand for, and a tab inside an address (`&Tab;`) is dropped.
 */
export function mayReachWeb(text: string): boolean {
  const plain = text
    // A node's link is followed only when clicked.
    .replace(/^[ \t]*click[ \t]+[\w-]+[ \t]+(?:href[ \t]+)?"[^"<>\n]*"(?:[ \t]+"[^"<>\n]*")?(?:[ \t]+_\w+)?[ \t]*$/gm, "")
    .replace(/(?:&#|#)(x[0-9a-f]+|\d+);?/gi, (m, n: string) => {
      const code = n[0] === "x" || n[0] === "X" ? parseInt(n.slice(1), 16) : Number(n);
      return code > 0 && code < 128 ? String.fromCharCode(code) : m;
    })
    .replace(/[\t\r\n]/g, "");
  return /https?:|\/\/|\\|url\s*\(|@import|image-set|[#&](colon|sol|bsol|tab|newline);/i.test(plain);
}

/** The same for an HTML page, which runs what it holds: any script can put an address together. */
export const pageMayReachWeb = (html: string) => mayReachWeb(html) || /<(script|link|meta|iframe|frame|object|embed)\b|\bon[a-z]+\s*=|javascript:/i.test(html);
