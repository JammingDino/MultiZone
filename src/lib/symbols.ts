/**
 * The drawing symbols of the palette (Workings phase 5, ported from its
 * `symbols.js`): circuits, logic and a few mechanics, each drawn from a few
 * parts in an 80 × 40 box that a board item stretches to its own size.
 *   ["l", x, y, x, y, …]       a polyline        ["p", …] the same, closed
 *   ["c", cx, cy, r]           a circle          ["d", cx, cy, r] a filled dot
 *   ["a", cx, cy, r, from, to] an arc, degrees
 */
export type Part = ["l" | "p", ...number[]] | ["c" | "d", number, number, number] | ["a", number, number, number, number, number];

export const SYMBOL_W = 80;
export const SYMBOL_H = 40;

const zig = (x0: number, x1: number, y: number, amp: number, n: number): number[] => {
  const o = [x0, y], step = (x1 - x0) / n;
  for (let i = 0; i < n; i++) o.push(x0 + step * (i + 0.5), y + (i % 2 ? amp : -amp));
  o.push(x1, y);
  return o;
};
const sine = (cx: number, cy: number, w: number, a: number): number[] => {
  const o: number[] = [];
  for (let i = 0; i <= 16; i++) { const t = i / 16; o.push(cx - w / 2 + w * t, cy - Math.sin(t * Math.PI * 2) * a); }
  return o;
};
const quad = (x0: number, y0: number, cx: number, cy: number, x1: number, y1: number, n = 10): number[] => {
  const o: number[] = [];
  for (let i = 1; i <= n; i++) { const t = i / n, u = 1 - t; o.push(u * u * x0 + 2 * u * t * cx + t * t * x1, u * u * y0 + 2 * u * t * cy + t * t * y1); }
  return o;
};
const coil = (x0: number, x1: number, n: number): Part[] => Array.from({ length: n }, (_, i): Part => {
  const w = (x1 - x0) / n;
  return ["a", x0 + w * (i + 0.5), 20, w / 2, 180, 360];
});

export const SYMBOLS: Record<string, { label: string; parts: Part[] }> = {
  resistor: { label: "Resistor", parts: [["l", 0, 20, ...zig(18, 62, 20, 9, 6), 80, 20]] },
  capacitor: { label: "Capacitor", parts: [["l", 0, 20, 34, 20], ["l", 34, 6, 34, 34], ["l", 46, 6, 46, 34], ["l", 46, 20, 80, 20]] },
  inductor: { label: "Inductor", parts: [["l", 0, 20, 16, 20], ...coil(16, 64, 4), ["l", 64, 20, 80, 20]] },
  diode: { label: "Diode", parts: [["l", 0, 20, 28, 20], ["p", 28, 6, 28, 34, 52, 20], ["l", 52, 6, 52, 34], ["l", 52, 20, 80, 20]] },
  battery: { label: "Battery", parts: [["l", 0, 20, 34, 20], ["l", 34, 6, 34, 34], ["l", 46, 13, 46, 27], ["l", 46, 20, 80, 20]] },
  source: { label: "AC source", parts: [["l", 0, 20, 22, 20], ["c", 40, 20, 18], ["l", ...sine(40, 20, 22, 6)], ["l", 58, 20, 80, 20]] },
  switch: { label: "Switch", parts: [["l", 0, 20, 22, 20], ["d", 22, 20, 2], ["l", 22, 20, 56, 6], ["d", 58, 20, 2], ["l", 58, 20, 80, 20]] },
  ground: { label: "Ground", parts: [["l", 40, 0, 40, 20], ["l", 18, 20, 62, 20], ["l", 27, 28, 53, 28], ["l", 35, 36, 45, 36]] },
  and: { label: "AND gate", parts: [["l", 0, 13, 16, 13], ["l", 0, 27, 16, 27], ["l", 40, 5, 16, 5, 16, 35, 40, 35], ["a", 40, 20, 15, -90, 90], ["l", 55, 20, 80, 20]] },
  or: { label: "OR gate", parts: [["l", 0, 13, 17, 13], ["l", 0, 27, 17, 27], ["p", 12, 5, ...quad(12, 5, 44, 5, 62, 20), ...quad(62, 20, 44, 35, 12, 35), ...quad(12, 35, 22, 20, 12, 5)], ["l", 62, 20, 80, 20]] },
  not: { label: "NOT gate", parts: [["l", 0, 20, 18, 20], ["p", 18, 6, 18, 34, 56, 20], ["c", 60, 20, 4], ["l", 64, 20, 80, 20]] },
  spring: { label: "Spring", parts: [["l", 0, 20, ...zig(16, 64, 20, 12, 8), 80, 20]] },
  pin: { label: "Pin support", parts: [["p", 40, 8, 22, 30, 58, 30], ["l", 14, 30, 66, 30], ["l", 20, 30, 14, 38], ["l", 32, 30, 26, 38], ["l", 44, 30, 38, 38], ["l", 56, 30, 50, 38], ["l", 68, 30, 62, 38]] },
  wall: { label: "Fixed wall", parts: [["l", 60, 2, 60, 38], ["l", 60, 8, 52, 14], ["l", 60, 16, 52, 22], ["l", 60, 24, 52, 30], ["l", 60, 32, 52, 38], ["l", 60, 20, 80, 20]] },
  mass: { label: "Mass", parts: [["p", 16, 6, 64, 6, 64, 34, 16, 34], ["l", 0, 20, 16, 20]] },
};
export const SYMBOL_KINDS = Object.keys(SYMBOLS);

/** What a part's automatic name starts with (R1, C1…), as the original's; parts with none get no name. */
const PREFIX: Record<string, string> = { resistor: "R", capacitor: "C", inductor: "L", diode: "D", battery: "B", source: "V", switch: "S", and: "U", or: "U", not: "U", spring: "k", mass: "m" };

/** The next free name for a part of `kind`: R3 when R1 and R2 are on the board; "" for a part that is not named. */
export function nextName(items: { t: string; kind?: string; s?: string }[], kind: string): string {
  const pre = PREFIX[kind];
  if (!pre) return "";
  const re = new RegExp(`^${pre}(\\d+)`);
  let n = 0;
  for (const it of items) { const m = it.t === "symbol" && it.s ? re.exec(it.s) : null; if (m) n = Math.max(n, +m[1]); }
  return pre + (n + 1);
}
