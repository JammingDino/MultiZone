// The Grid's colours from the app theme: chat cards, widgets and windows on a board take the theme's surfaces and accent,
// so Ember cards are warm, Lagoon ones teal, Paper ones ink on cream. Pure (hex in, hex out), so the canvas painter, the
// DOM cards and the tests all use the same numbers.
import { accentButton, accentInk, accentInkOn, contrast, normalizeHex } from "./color.ts";
import { BASE_PALETTE } from "./themes.ts";
import type { CardState } from "./gridCards.ts";
import type { ThemeColorKey } from "../store/app";

export interface GridPalette { mode: "dark" | "light"; bg: string; panel: string; panelHover: string; border: string; text: string; textMuted: string; accent: string }
const STATES: CardState[] = ["needs", "working", "done", "idle", "finished", "failed", "gone", "locked", "private"];
/** One state's colours. `glow`: the soft ring a card that needs you, or is working, wears (none for the rest). */
export interface GridTone { fill: string; edge: string; edgeW: number; text: string; word: string; chip: string; glow: string | null }

/** `a` mixed `t` of the way towards `b` (0: all a, 1: all b), in sRGB, as color-mix(in srgb) does. */
export function mix(a: string, b: string, t: number): string {
  const x = normalizeHex(a) ?? "#000000", y = normalizeHex(b) ?? "#000000";
  const ch = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round(ch(x, i) + (ch(y, i) - ch(x, i)) * t).toString(16).padStart(2, "0")).join("")}`;
}
/** What a chip of word `word` is filled with on `on`: the word's colour, faint enough that the word still reads on it at 4.5:1. */
export function chipOn(word: string, on: string, dark: boolean): string {
  let k = dark ? 0.82 : 0.86;
  while (k < 1 && contrast(word, mix(word, on, k)) < 4.5) k += 0.01;
  return mix(word, on, k);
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
  const tone = (fill: string, edge: string, edgeW: number, want: string, glow: string | null, text = p.text): GridTone => {
    const word = readable(want, fill, p.text);
    return { fill, edge, edgeW, text: readable(text, fill, p.text), word, chip: chipOn(word, fill, dark), glow };
  };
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

/** How the cards that are not chats are drawn (ThemePrefs.gridCards): as a chat card, one big thing, a ruled table, or filled with the theme's colour. */
export type GridLook = "chat" | "glance" | "ledger" | "colour";
export const GRID_LOOKS: [GridLook, string, string][] = [
  ["chat", "Chat", "Like a chat card"], ["glance", "Glance", "One big thing"], ["ledger", "Ledger", "Lines and columns"], ["colour", "Colour", "Your theme's colour"],
];
/** Any value a theme holds as a look this app has. */
export const lookOf = (v: unknown): GridLook => (GRID_LOOKS.some(([k]) => k === v) ? (v as GridLook) : "chat");
/** A card's corners in each look, in board units. */
export const LOOK_RADIUS: Record<GridLook, number> = { chat: 12, glance: 20, ledger: 5, colour: 14 };

export interface LookColours {
  /** A card's ground, the words on it and the quieter ones. */
  card: string; text: string; mute: string;
  /** Every ground a state's word lands on in this look, and that word. */
  word: (s: CardState) => string; under: (s: CardState) => string[];
  /** Colour: a card or header filled with the theme's colour, and one that needs you, each with its words. */
  solid: string; onSolid: string; needs: string; onNeeds: string;
  /** An automation's step in Colour. */
  node: string;
  /** A goal's or automation's frame: `a` of `tint` over the board's paper. */
  tint: string; a: number;
  /** A notebook's ground, the line being played on it, the quieter words there, and each speaker's colour with the same as words. */
  note: string; noteRow: string; noteMute: string; speakers: { fill: string; ink: string }[];
}
/** Who speaks, in the order they are first heard: as the bars of a notebook's strip and, dark or deep enough to read, their names. */
export const SPEAKERS = ["#4fb3f6", "#f5b94a", "#49c990", "#dd86ee", "#f4808f", "#9a9bf7"];
/** `c` taken towards black or white, whichever reads on every one of `on`, until it does at `least` to 1. */
export function strong(c: string, on: string[], least: number): string {
  const to = contrast("#000000", on[0]!) > contrast("#ffffff", on[0]!) ? "#000000" : "#ffffff";
  for (let k = 0; k < 1; k += 0.04) { const x = mix(c, to, k); if (on.every((b) => contrast(x, b) >= least)) return x; }
  return to;
}
export function lookColours(look: GridLook, p: GridPalette): LookColours {
  const dark = p.mode === "dark", ask = gridTone("needs", p), work = gridTone("working", p).edge;
  const card = look === "glance" ? p.panel : look === "colour" ? mix(p.panel, p.accent, 0.15) : p.bg;
  const row = (s: CardState) => (s === "needs" || s === "failed" || s === "working" ? mix(p.panel, gridTone(s, p).edge, 0.2) : mix(card, p.panel, 0.65)); // Colour: each chat's own row
  const node = mix(p.panel, p.accent, dark ? 0.24 : 0.04);
  const under = (s: CardState) => (look === "colour" ? [card, node, row(s)] : look === "glance" ? [card] : [card, gridTone(s, p).fill]);
  const reads = (want: string, on: string[]) => { const c = accentInkOn(want, on); return on.every((b) => contrast(c, b) >= 4.5) ? c : p.text; };
  // An accent near the "needs you" amber (Ember, Paper, High contrast) fills nothing with itself, as on the chat cards: the filled cards stay for what needs you.
  const { fill, ink } = accentButton(work);
  const note = look === "chat" ? mix(p.panel, p.accent, 0.09) : card, noteRow = mix(note, p.accent, 0.24), speakers = SPEAKERS.map((c) => ({ fill: strong(c, [note], 3), ink: strong(c, [note, noteRow], 4.5) }));
  const needs = dark ? { fill: ask.edge, ink: "#1b1303" } : accentButton(ask.edge); // on light, deep enough for white
  return { card, text: reads(p.text, [card]), mute: reads(p.textMuted, look === "colour" ? [card, node, row("idle")] : look === "glance" ? [card] : [card, ...STATES.map((s) => gridTone(s, p).fill)]), word: (s) => reads(gridTone(s, p).word, under(s)), under, solid: fill, onSolid: ink, needs: needs.fill, onNeeds: needs.ink, node,
    tint: look === "colour" ? p.accent : look === "glance" ? p.panel : p.bg, a: look === "colour" ? 0.11 : look === "glance" ? 0.62 : 0,
    note, noteRow, noteMute: strong(p.textMuted, [note, noteRow], 4.5), speakers };
}

/** A colour someone picked as a small mark in a list (a project's square, folder or pen): itself where it shows at 3 to 1 on a row
 *  and on one under the pointer, else darkened (lightened on a dark theme) until it does. The colour itself is kept everywhere else. */
export const markInk = (colour: string, p: GridPalette) => strong(colour, [p.panel, p.panelHover], 3);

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

const OTHERS = ":is(.mz-wg,.mz-wn,.mz-rc,.mz-goal,.mz-gc-live[data-tab])";
/** The look's own colours as CSS: `--gl-…`, and each state's word and chip on this look's grounds, on every card that is not a chat. */
export function lookCss(look: GridLook, p: GridPalette): string {
  const c = lookColours(look, p), dark = p.mode === "dark";
  return `:root{--gl-card:${c.card};--gl-text:${c.text};--gl-mute:${c.mute};--gl-solid:${c.solid};--gl-on-solid:${c.onSolid};--gl-needs:${c.needs};--gl-on-needs:${c.onNeeds};--gl-node:${c.node};--nb:${c.note};--nb-row:${c.noteRow};--nb-mute:${c.noteMute};${c.speakers.map((s, i) => `--sp${i}:${s.fill};--sp${i}-ink:${s.ink}`).join(";")}}
` + STATES.map((s) => { const w = c.word(s), row = c.under(s).at(-1)!; return `${OTHERS}[data-tone="${s}"],${OTHERS} [data-tone="${s}"]:not(.mz-gc-chat){--gc-word:${w};--gc-chip:${chipOn(w, row, dark)};--gl-row:${row}}`; }).join("\n");
}

/** What the boards' cards wear now, for the canvas under them (`null`: no cards on this page, as on a guest's). */
export let worn: GridPalette | null = null;
export let wornLook: GridLook = "chat";
/** Puts the theme's colours on every card on the page, and the look the other cards have. */
export function wearTheme(p: GridPalette, look: GridLook = "chat"): void {
  worn = p; wornLook = look;
  let el = document.getElementById("mz-grid-tones");
  if (!el) { el = document.createElement("style"); el.id = "mz-grid-tones"; document.head.append(el); }
  const css = `${toneCss(p)}\n${lookCss(look, p)}`;
  if (el.textContent !== css) el.textContent = css; // its :root colours restyle every element on the page, hidden chats too
}
