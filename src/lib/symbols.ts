/**
 * The drawing symbols (ported from Workings' `symbols.js`): circuits, logic and mechanics, each drawn from a few parts
 * in its own W × H box, with its terminals (`pins`). A two-terminal part also has `body`, the span between its leads:
 * stretched wider than W, only the leads grow, so a part laid between two points keeps its body the size it should be.
 *   ["l", x, y, x, y, …]       a polyline        ["p", …] the same, closed     ["f", …] a filled polygon
 *   ["c", cx, cy, r]           a circle          ["d", cx, cy, r] a filled dot
 *   ["a", cx, cy, r, from, to] an arc, degrees   ["t", x, y, text] a small mark (+, −, m)   ["o", x, y, x, y] a bar over a mark
 */
export type Part = ["l" | "p" | "f" | "o", ...number[]] | ["c" | "d", number, number, number] | ["a", number, number, number, number, number] | ["t", number, number, string];
export type Group = "circuit" | "logic" | "mech";
export interface SymbolDef { label: string; group: Group; prefix?: string; W: number; H: number; body?: [number, number]; parts: Part[]; pins: Record<string, [number, number]> }

const zig = (x0: number, x1: number, y: number, amp: number, n: number): number[] => {
  const o = [x0, y], step = (x1 - x0) / n;
  for (let i = 0; i < n; i++) o.push(x0 + step * (i + 0.5), y + (i % 2 ? amp : -amp));
  o.push(x1, y);
  return o;
};
const hatch = (x0: number, x1: number, y: number, dx: number, dy: number, gap: number): Part[] => {
  const o: Part[] = [];
  for (let x = x0; x <= x1 + 0.01; x += gap) o.push(["l", x, y, x + dx, y + dy]);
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

/* The gates share one frame, 84 × 50: inputs at 15 and 35, the output at 25. */
const andBody = { tip: 60, back: 14, parts: [["l", 40, 5, 14, 5, 14, 45, 40, 45], ["a", 40, 25, 20, -90, 90]] as Part[] };
const orBody = { tip: 66, back: 15.75, parts: [["p", 12, 5, ...quad(12, 5, 50, 5, 66, 25), ...quad(66, 25, 50, 45, 12, 45), ...quad(12, 45, 22, 25, 12, 5)]] as Part[] };
function gate(name: string, body: typeof andBody, invert: boolean, exclusive = false): SymbolDef {
  const parts = body.parts.slice(), lead = exclusive ? 9.75 : body.back;
  if (exclusive) parts.push(["l", 6, 5, ...quad(6, 5, 16, 25, 6, 45)]);
  parts.push(["l", 0, 15, lead, 15], ["l", 0, 35, lead, 35]);
  if (invert) parts.push(["c", body.tip + 4, 25, 4], ["l", body.tip + 8, 25, 84, 25]);
  else parts.push(["l", body.tip, 25, 84, 25]);
  return { label: name + " gate", group: "logic", W: 84, H: 50, parts, pins: { a: [0, 15], b: [0, 35], y: [84, 25] } };
}
/* A flip-flop or latch: a box with its inputs down the left (a clock as the wedge on its edge), Q and Q̄ on the right. */
function latch(label: string, ins: [string, number][]): SymbolDef {
  const top = ins[0]![1], bot = ins[ins.length - 1]![1];
  const parts: Part[] = [["p", 16, 5, 64, 5, 64, 85, 16, 85], ["l", 64, top, 80, top], ["l", 64, bot, 80, bot], ["t", 55, top, "Q"], ["t", 55, bot, "Q"], ["o", 50.5, bot - 8, 59.5, bot - 8]];
  const pins: Record<string, [number, number]> = {};
  for (const [k, y] of ins) {
    parts.push(["l", 0, y, 16, y]);
    if (k === "clk") parts.push(["l", 16, y - 6, 24, y, 16, y + 6]); else parts.push(["t", 24, y, k]);
    pins[k] = [0, y];
  }
  pins.q = [80, top]; pins.qn = [80, bot];
  return { label, group: "logic", W: 80, H: 90, parts, pins };
}

export const SYMBOLS: Record<string, SymbolDef> = {
  resistor: { label: "Resistor", group: "circuit", prefix: "R", W: 80, H: 24, body: [16, 64], parts: [["l", 0, 12, 16, 12], ["l", ...zig(16, 64, 12, 8, 6)], ["l", 64, 12, 80, 12]], pins: { a: [0, 12], b: [80, 12] } },
  resistorBox: { label: "Resistor (IEC)", group: "circuit", prefix: "R", W: 80, H: 24, body: [18, 62], parts: [["l", 0, 12, 18, 12], ["p", 18, 4, 62, 4, 62, 20, 18, 20], ["l", 62, 12, 80, 12]], pins: { a: [0, 12], b: [80, 12] } },
  capacitor: { label: "Capacitor", group: "circuit", prefix: "C", W: 60, H: 40, body: [26, 34], parts: [["l", 0, 20, 26, 20], ["l", 26, 4, 26, 36], ["l", 34, 4, 34, 36], ["l", 34, 20, 60, 20]], pins: { a: [0, 20], b: [60, 20] } },
  inductor: { label: "Inductor", group: "circuit", prefix: "L", W: 80, H: 20, body: [12, 68], parts: [["l", 0, 14, 12, 14], ["a", 19, 14, 7, 180, 360], ["a", 33, 14, 7, 180, 360], ["a", 47, 14, 7, 180, 360], ["a", 61, 14, 7, 180, 360], ["l", 68, 14, 80, 14]], pins: { a: [0, 14], b: [80, 14] } },
  diode: { label: "Diode", group: "circuit", prefix: "D", W: 70, H: 30, body: [22, 46], parts: [["l", 0, 15, 22, 15], ["p", 22, 3, 22, 27, 46, 15], ["l", 46, 3, 46, 27], ["l", 46, 15, 70, 15]], pins: { a: [0, 15], k: [70, 15] } },
  dcSource: { label: "DC source", group: "circuit", prefix: "V", W: 70, H: 44, body: [17, 53], parts: [["l", 0, 22, 17, 22], ["c", 35, 22, 18], ["l", 53, 22, 70, 22], ["t", 27, 22, "+"], ["t", 43, 22, "−"]], pins: { p: [0, 22], n: [70, 22] } },
  acSource: { label: "AC source", group: "circuit", prefix: "V", W: 70, H: 44, body: [17, 53], parts: [["l", 0, 22, 17, 22], ["c", 35, 22, 18], ["l", 53, 22, 70, 22], ["l", ...sine(35, 22, 22, 6)]], pins: { a: [0, 22], b: [70, 22] } },
  currentSource: { label: "Current source", group: "circuit", prefix: "I", W: 70, H: 44, body: [17, 53], parts: [["l", 0, 22, 17, 22], ["c", 35, 22, 18], ["l", 53, 22, 70, 22], ["l", 25, 22, 45, 22], ["l", 39, 16, 45, 22, 39, 28]], pins: { a: [0, 22], b: [70, 22] } },
  battery: { label: "Battery", group: "circuit", prefix: "B", W: 60, H: 40, body: [26, 36], parts: [["l", 0, 20, 26, 20], ["l", 26, 4, 26, 36], ["l", 34, 12, 34, 28], ["l", 35.5, 12, 35.5, 28], ["l", 35.5, 20, 60, 20], ["t", 18, 8, "+"]], pins: { p: [0, 20], n: [60, 20] } },
  switch: { label: "Switch", group: "circuit", prefix: "S", W: 80, H: 30, body: [21.5, 58.5], parts: [["l", 0, 22, 21.5, 22], ["d", 24, 22, 2.5], ["l", 24, 22, 54, 7], ["d", 56, 22, 2.5], ["l", 58.5, 22, 80, 22]], pins: { a: [0, 22], b: [80, 22] } },
  ground: { label: "Ground", group: "circuit", W: 40, H: 32, parts: [["l", 20, 0, 20, 14], ["l", 4, 14, 36, 14], ["l", 10, 21, 30, 21], ["l", 16, 28, 24, 28]], pins: { g: [20, 0] } },
  junction: { label: "Junction", group: "circuit", W: 10, H: 10, parts: [["d", 5, 5, 4]], pins: { j: [5, 5] } },
  opamp: { label: "Op-amp", group: "circuit", prefix: "U", W: 90, H: 80, parts: [["p", 15, 5, 15, 75, 80, 40], ["l", 0, 25, 15, 25], ["l", 0, 55, 15, 55], ["l", 80, 40, 90, 40], ["t", 24, 25, "−"], ["t", 24, 55, "+"]], pins: { inn: [0, 25], inp: [0, 55], out: [90, 40] } },
  and: gate("AND", andBody, false), nand: gate("NAND", andBody, true),
  or: gate("OR", orBody, false), nor: gate("NOR", orBody, true),
  xor: gate("XOR", orBody, false, true), xnor: gate("XNOR", orBody, true, true),
  buffer: { label: "Buffer", group: "logic", W: 80, H: 40, body: [18, 58], parts: [["l", 0, 20, 18, 20], ["p", 18, 6, 18, 34, 58, 20], ["l", 58, 20, 80, 20]], pins: { a: [0, 20], y: [80, 20] } },
  not: { label: "NOT (inverter)", group: "logic", W: 80, H: 40, body: [18, 62], parts: [["l", 0, 20, 18, 20], ["p", 18, 6, 18, 34, 54, 20], ["c", 58, 20, 4], ["l", 62, 20, 80, 20]], pins: { a: [0, 20], y: [80, 20] } },
  dff: latch("D flip-flop", [["D", 25], ["clk", 65]]),
  jkff: latch("JK flip-flop", [["J", 20], ["clk", 45], ["K", 70]]),
  srlatch: latch("SR latch", [["S", 25], ["R", 65]]),
  spring: { label: "Spring", group: "mech", prefix: "k", W: 80, H: 24, body: [14, 66], parts: [["l", 0, 12, 14, 12], ["l", ...zig(14, 66, 12, 9, 8)], ["l", 66, 12, 80, 12]], pins: { a: [0, 12], b: [80, 12] } },
  damper: { label: "Damper", group: "mech", prefix: "c", W: 80, H: 30, body: [26, 50], parts: [["l", 0, 15, 26, 15], ["l", 50, 4, 26, 4, 26, 26, 50, 26], ["l", 40, 8, 40, 22], ["l", 40, 15, 80, 15]], pins: { a: [0, 15], b: [80, 15] } },
  pin: { label: "Pin support", group: "mech", W: 50, H: 40, parts: [["p", 25, 6, 9, 30, 41, 30], ["c", 25, 6, 4], ["l", 2, 30, 48, 30], ...hatch(6, 46, 30, -6, 8, 8)], pins: { pin: [25, 6] } },
  roller: { label: "Roller support", group: "mech", W: 50, H: 48, parts: [["p", 25, 6, 11, 27, 39, 27], ["c", 25, 6, 4], ["c", 17, 32.5, 5], ["c", 33, 32.5, 5], ["l", 2, 38, 48, 38], ...hatch(6, 46, 38, -6, 8, 8)], pins: { pin: [25, 6] } },
  fixed: { label: "Fixed support", group: "mech", W: 24, H: 70, parts: [["l", 18, 0, 18, 70], ...Array.from({ length: 9 }, (_, i): Part => ["l", 18, 4 + i * 8, 8, 12 + i * 8])], pins: { face: [18, 35] } },
  mass: { label: "Mass", group: "mech", prefix: "m", W: 60, H: 50, parts: [["p", 0, 0, 60, 0, 60, 50, 0, 50], ["t", 30, 25, "m"]], pins: { n: [30, 0], e: [60, 25], s: [30, 50], w: [0, 25] } },
  pulley: { label: "Pulley", group: "mech", W: 50, H: 50, parts: [["c", 25, 25, 22], ["d", 25, 25, 3.5]], pins: { n: [25, 3], e: [47, 25], s: [25, 47], w: [3, 25] } },
};
/** Kinds saved by the first port, drawn as the part they became. */
const ALIAS: Record<string, string> = { source: "acSource", wall: "fixed" };
export const ORDER = Object.keys(SYMBOLS);
export const SYMBOL_KINDS = [...ORDER, ...Object.keys(ALIAS)];
export const defOf = (kind: string): SymbolDef => SYMBOLS[ALIAS[kind] ?? kind] ?? SYMBOLS.resistor!;

/** The strip along the bottom while the tool is out, a group at a time, as the original's. */
export const STRIP: Record<Group, string[]> = {
  circuit: ["resistor", "capacitor", "inductor", "dcSource", "acSource", "diode", "switch", "ground", "opamp", "junction"],
  logic: ["and", "or", "not", "nand", "nor", "xor", "xnor", "buffer", "dff", "jkff", "srlatch", "junction"],
  mech: ["spring", "damper", "mass", "pin", "roller", "fixed", "pulley"],
};
export const GROUPS: [Group, string, string][] = [["circuit", "Circuit", "Circuits"], ["logic", "Logic", "Logic"], ["mech", "Mech", "Mechanics"]];

interface Box { x: number; y: number; w: number; h: number; kind: string; rot?: number; s?: string }
/** How a symbol's own coordinates land in its (unturned) box: a two-terminal part keeps its body in proportion and gives the rest of the width to its leads; anything else is scaled to the box. */
export function mapper(it: Box) {
  const S = defOf(it.kind);
  if (S.body) {
    const [b0, b1] = S.body, bodyW = b1 - b0, pinY = Object.values(S.pins)[0]![1];
    const k = Math.min(Math.abs(it.h / S.H), Math.abs(it.w) / bodyW), lead = Math.max(0, (it.w - bodyW * k) / 2);
    const X = (v: number) => it.x + (v <= b0 ? (b0 ? v / b0 : 0) * lead : v >= b1 ? it.w - (S.W - b1 ? (S.W - v) / (S.W - b1) : 0) * lead : lead + (v - b0) * k);
    const Y = (v: number) => it.y + it.h / 2 + (v - pinY) * k; // the body sits on the pins' line, through the middle of the box
    return { S, k, X, Y };
  }
  const sx = it.w / S.W, sy = it.h / S.H;
  return { S, k: Math.min(Math.abs(sx), Math.abs(sy)), X: (v: number) => it.x + v * sx, Y: (v: number) => it.y + v * sy };
}

/** The parts in the item's (unturned) box, in board units. */
export function placed(it: Box): { k: number; parts: Part[] } {
  const { S, k, X, Y } = mapper(it);
  return { k, parts: S.parts.map((p): Part => {
    const [t, ...a] = p as [string, ...number[]];
    if (t === "c" || t === "d") return [t, X(a[0]!), Y(a[1]!), a[2]! * k];
    if (t === "a") return ["a", X(a[0]!), Y(a[1]!), a[2]! * k, a[3]!, a[4]!];
    if (t === "t") return ["t", X(a[0]!), Y(a[1]!), (p as [string, number, number, string])[3]];
    return [t as "l", ...a.map((v, i) => (i % 2 ? Y(v) : X(v)))];
  }) };
}

const turn = (it: Box, x: number, y: number): [number, number] => {
  if (!it.rot) return [x, y];
  const [cx, cy, c, s] = [it.x + it.w / 2, it.y + it.h / 2, Math.cos(it.rot), Math.sin(it.rot)];
  return [cx + (x - cx) * c - (y - cy) * s, cy + (x - cx) * s + (y - cy) * c];
};
/** The terminals, turned with the part: what wires and parts snap and tie to. */
export function pinsOf(it: Box): { k: string; x: number; y: number }[] {
  const { S, X, Y } = mapper(it);
  return Object.entries(S.pins).map(([k, [px, py]]) => { const [x, y] = turn(it, X(px), Y(py)); return { k, x, y }; });
}

/** Where the label goes, before the part's turn: just above its drawing, as the original's; turned past three-quarters, below (it stays upright). */
export function labelAt(it: Box, fs: number): [number, number] {
  const { S, Y } = mapper(it);
  let top = Infinity;
  // a circle or arc by its top (the original also reads an arc's angles as heights, which lifts a gate's name far above it)
  for (const p of S.parts) if (p[0] === "c" || p[0] === "a") top = Math.min(top, (p[2] as number) - (p[3] as number)); else if (p[0] !== "t") for (let i = 2; i < p.length; i += 2) top = Math.min(top, p[i] as number);
  const cx = it.x + it.w / 2, above = (isFinite(top) ? Y(top) : it.y) - fs * 0.75;
  const r = it.rot ? Math.atan2(Math.sin(it.rot), Math.cos(it.rot)) : 0;
  return Math.abs(r) > (3 * Math.PI) / 4 ? [cx, it.y + it.h / 2 + (it.y + it.h / 2 - above)] : [cx, above];
}

/** A part of `kind` at its usual size (times `scale`), its middle at (x, y). */
export function makeSymbol(kind: string, x: number, y: number, scale = 1) {
  const S = defOf(kind);
  return { t: "symbol" as const, kind, x: x - (S.W * scale) / 2, y: y - (S.H * scale) / 2, w: S.W * scale, h: S.H * scale };
}

/**
 * A two-terminal part with its terminals on a and b: its leads take up the length, its body stays its size, and it
 * is turned to lie along a → b. Shorter than its body, it keeps its body's length about the middle.
 */
export function spanning(kind: string, a: [number, number], b: [number, number], scale = 1) {
  const S = defOf(kind), it = makeSymbol(kind, 0, 0, scale), k = it.h / S.H, minW = S.body ? (S.body[1] - S.body[0]) * k + 12 : it.w;
  const len = Math.max(Math.hypot(b[0] - a[0], b[1] - a[1]), minW), ang = Math.atan2(b[1] - a[1], b[0] - a[0]);
  const [cx, cy] = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  return { ...it, w: len, x: cx - len / 2, y: cy - it.h / 2, ...(Math.abs(ang) > 1e-6 ? { rot: ang } : {}) };
}

/** A drag nearly square to the page lies square to it, as the original's (within 8 degrees). */
export function squareUp(a: [number, number], b: [number, number]): [number, number] {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]], ang = Math.atan2(dy, dx), q = Math.round(ang / (Math.PI / 2)) * (Math.PI / 2);
  if (Math.abs(ang - q) >= 0.14) return b;
  const l = Math.hypot(dx, dy);
  return [a[0] + Math.cos(q) * l, a[1] + Math.sin(q) * l];
}

/** The part changed to `kind` about its middle: a two-terminal part for another keeps its span, anything else its scale; a name of another kind of part is dropped. */
export function swapKind<T extends Box>(it: T, kind: string): T {
  const was = defOf(it.kind), now = SYMBOLS[kind];
  if (!now || kind === it.kind) return it;
  const k = was.body ? mapper(it).k : it.w / was.W, w = was.body && now.body ? it.w : now.W * k, h = now.H * k;
  const [cx, cy] = [it.x + it.w / 2, it.y + it.h / 2];
  const n = { ...it, kind, w, h, x: cx - w / 2, y: cy - h / 2 };
  if (n.s && was.prefix !== now.prefix) delete n.s;
  return n;
}

/** The next free name for a part of `kind`: R3 when R1 and R2 are on the board; "" for a part that is not named. */
export function nextName(items: { t: string; kind?: string; s?: string }[], kind: string): string {
  const pre = defOf(kind).prefix;
  if (!pre) return "";
  const re = new RegExp(`^${pre}(\\d+)`);
  let n = 0;
  for (const it of items) { const m = it.t === "symbol" && it.s ? re.exec(it.s) : null; if (m) n = Math.max(n, +m[1]!); }
  return pre + (n + 1);
}
