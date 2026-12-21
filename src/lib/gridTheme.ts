// The Grid's colours from the app theme: chat cards, widgets and windows on a board take the theme's surfaces and accent,
// so Ember cards are warm, Lagoon ones teal, Paper ones ink on cream. Pure (hex in, hex out), so the canvas painter, the
// DOM cards and the tests all use the same numbers.
import { accentInk, contrast, normalizeHex } from "./color.ts";
import { BASE_PALETTE } from "./themes.ts";
import type { CardState } from "./gridCards.ts";
import type { ThemeColorKey } from "../store/app";

export interface GridPalette { mode: "dark" | "light"; bg: string; panel: string; panelHover: string; border: string; text: string; textMuted: string; accent: string }
/** One state's colours. `glow`: the soft ring a card that needs you, or is working, wears (none for the rest). */
export interface GridTone { fill: string; edge: string; edgeW: number; text: string; word: string; chip: string; glow: string | null }

/** `a` mixed `t` of the way towards `b` (0: all a, 1: all b), in sRGB, as color-mix(in srgb) does. */
export function mix(a: string, b: string, t: number): string {
  const x = normalizeHex(a) ?? "#000000", y = normalizeHex(b) ?? "#000000";
  const ch = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round(ch(x, i) + (ch(y, i) - ch(x, i)) * t).toString(16).padStart(2, "0")).join("")}`;
}
/** The first of `want`, then the theme's text, that reads on `on` at 4.5:1. */
const readable = (want: string, on: string, text: string) => (contrast(want, on) >= 4.5 ? want : accentInk(want, on) ?? text);

// The two signal hues every theme keeps, so "needs you" reads as the same thing in every theme: amber asks, red failed.
// Their strength follows the theme: brighter on dark, deeper on light.
const AMBER = { dark: "#f0b13c", light: "#b7620a" }, RED = { dark: "#f07167", light: "#c0392b" };

/** A colour's hue in degrees (0–360), or -1 for a grey. */
export function hueOf(hex: string): number {
  const c = normalizeHex(hex) ?? "#000000", [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255) as [number, number, number];
  const mx = Math.max(r, g, b), d = mx - Math.min(r, g, b);
  if (d < 0.08) return -1;
  const h = mx === r ? ((g - b) / d) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return (h * 60 + 360) % 360;
}
const hueGap = (a: number, b: number) => (a < 0 || b < 0 ? 180 : Math.min(Math.abs(a - b), 360 - Math.abs(a - b)));

export function gridTone(state: CardState, p: GridPalette): GridTone {
  const dark = p.mode === "dark", amber = AMBER[p.mode], red = RED[p.mode];
  // An orange or gold accent (Ember, Paper, High contrast) would make a working card look like one that needs you: then
  // working goes quieter (the accent toward the text, no ring), so "needs you" is still the loudest thing on the board.
  const work = hueGap(hueOf(p.accent), hueOf(amber)) < 40 ? mix(p.accent, p.text, 0.5) : p.accent, workRing = work === p.accent;
  const base = mix(p.panel, p.bg, 0.35); // a card at rest sits a step into the board, not on top of it
  const tone = (fill: string, edge: string, edgeW: number, word: string, glow: string | null, text = p.text): GridTone =>
    ({ fill, edge, edgeW, text: readable(text, fill, p.text), word: readable(word, fill, p.text), chip: mix(word, fill, dark ? 0.82 : 0.86), glow });
  switch (state) {
    case "needs": { const f = mix(p.panel, amber, dark ? 0.12 : 0.08); return tone(f, amber, 2, amber, mix(amber, p.bg, 0.55)); }
    case "failed": { const f = mix(p.panel, red, dark ? 0.1 : 0.06); return tone(f, mix(red, f, 0.25), 1.5, red, null); }
    case "working": { const f = mix(p.panel, work, dark ? 0.1 : 0.06); return tone(f, work, 1.5, work, workRing ? mix(work, p.bg, 0.6) : null); }
    case "done": return tone(p.panel, mix(p.border, p.text, 0.3), 1, p.accent, null); // a new answer: the full panel, an accent word
    case "finished": return tone(mix(base, p.bg, 0.4), mix(p.border, p.bg, 0.3), 1, p.textMuted, null, p.textMuted);
    case "idle": return tone(base, p.border, 1, p.textMuted, null);
    default: return tone(base, mix(p.border, p.bg, 0.2), 1, p.textMuted, null, p.textMuted); // gone, locked, private
  }
}

/** The palette of the theme in force: the mode's own colours, with the theme's changes over them. */
export function paletteOf(theme: { mode: "dark" | "light"; accent: string; colorsDark?: Partial<Record<ThemeColorKey, string>>; colorsLight?: Partial<Record<ThemeColorKey, string>> }): GridPalette {
  const mine = (theme.mode === "light" ? theme.colorsLight : theme.colorsDark) ?? {};
  const own = Object.fromEntries(Object.entries(mine).flatMap(([k, v]) => { const h = normalizeHex(v ?? ""); return h ? [[k, h]] : []; })); // one that is no plain colour keeps the mode's own
  return { ...BASE_PALETTE[theme.mode], ...own, mode: theme.mode, accent: normalizeHex(theme.accent) ?? "#3b82f6" };
}

const STATES: CardState[] = ["needs", "working", "done", "idle", "finished", "failed", "gone", "locked", "private"];
/**
 * Every state's colours as CSS: an element says its state (`data-tone`) and wears `--gc-…`. One small style sheet for all
 * boards, so a new theme colours every card at once and no card is drawn again for it.
 */
export function toneCss(p: GridPalette): string {
  const work = gridTone("working", p), needs = gridTone("needs", p), light = p.mode === "light";
  return STATES.map((s) => {
    const t = gridTone(s, p);
    return `[data-tone="${s}"]{--gc-fill:${t.fill};--gc-edge:${t.edge};--gc-edge-w:${t.edgeW}px;--gc-text:${t.text};--gc-word:${t.word};--gc-chip:${t.chip};--gc-ring:${t.glow ? `0 0 0 4px ${t.glow}73` : "0 0 #0000"}}`; // 73: 45%
  }).join("\n") + `
:root{--mz-needs:${needs.edge};--mz-needs-word:${needs.word};--mz-working:${work.edge};--mz-failed:${gridTone("failed", p).edge};--gc-lift:${light ? "0 1px 2px #0000000f,0 6px 16px -6px #0000001f" : "0 8px 24px -12px #00000099"}}
.mz-goal{--goal-lit:${work.edge};--goal-amber:${needs.edge}}`;
}

/** What the boards' cards wear now, for the canvas under them (`null`: no cards on this page, as on a guest's). */
export let worn: GridPalette | null = null;
/** Puts the theme's colours on every card on the page. */
export function wearTheme(p: GridPalette): void {
  worn = p;
  let el = document.getElementById("mz-grid-tones");
  if (!el) { el = document.createElement("style"); el.id = "mz-grid-tones"; document.head.append(el); }
  el.textContent = toneCss(p);
}
