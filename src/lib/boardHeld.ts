import { inlineTex, moveItem, relink, strokeBox, widthAt, type Box } from "./board.ts";
import type { BoardItem, BoardStroke } from "./types.ts";

/** What a canvas's `setTransform` takes: x' = a x + c y + e, y' = b x + d y + f. */
export type Mat = [number, number, number, number, number, number];
export const STAY: Mat = [1, 0, 0, 1, 0, 0];
/** `n`, then `m`. */
export const after = (m: Mat, n: Mat): Mat => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
export const undoing = (m: Mat): Mat => { const k = m[0] * m[3] - m[1] * m[2]; return [m[3] / k, -m[1] / k, -m[2] / k, m[0] / k, (m[2] * m[5] - m[3] * m[4]) / k, (m[1] * m[4] - m[0] * m[5]) / k]; };
export const boxBy = (m: Mat, b: Box): Box => {
  const x = (b[0] + b[2]) / 2, y = (b[1] + b[3]) / 2, w = (b[2] - b[0]) / 2, h = (b[3] - b[1]) / 2, X = m[0] * x + m[2] * y + m[4], Y = m[1] * x + m[3] * y + m[5], W = Math.abs(m[0]) * w + Math.abs(m[2]) * h, H = Math.abs(m[1]) * w + Math.abs(m[3]) * h;
  return [X - W, Y - H, X + W, Y + H];
};

/** Items on their way somewhere, all by the same amount. */
export interface Carry {
  from: BoardItem[]; ids: Set<number>; dx: number; dy: number;
  /** More than a plain move (a turn, another size, or a move with something tied to it): what becomes of an item, and of a picture of them all. */
  by?: { to: (it: BoardItem) => BoardItem; m: Mat };
  /** the list with them moved, once someone has asked for it */ made?: BoardItem[];
  rest?: BoardItem[];
}
export const matOf = (c: Carry): Mat => c.by?.m ?? [1, 0, 0, 1, c.dx, c.dy];
export const toOf = (c: Carry) => c.by?.to ?? ((it: BoardItem) => moveItem(it, c.dx, c.dy));

const others = new WeakMap<BoardItem[], number[]>();
/** Which items are not ink (or could have something tied to them all the same). */
export const othersIn = (items: BoardItem[]) => { let l = others.get(items); if (!l) others.set(items, (l = items.flatMap((it, i) => (it.t !== "stroke" || "id" in it ? [i] : [])))); return l; };
/** Those (`othersIn`) as they are now, with what is tied to them following: all a frame needs to know but the ink. */
export const restOf = (c: Carry): BoardItem[] => { const to = toOf(c); return (c.rest ??= relink(othersIn(c.from).map((i) => (c.ids.has(i) ? to(c.from[i]!) : c.from[i]!)))); };
/** What must go along: the chosen, and whatever is tied to one of them. */
export function alongWith(items: BoardItem[], ids: Set<number>): Set<number> {
  const all = new Set(ids), names = new Set<string>(), rest = othersIn(items);
  for (const i of rest) { const id = (items[i] as { id?: string }).id; if (id && ids.has(i)) names.add(id); }
  if (names.size) for (const i of rest) { const it = items[i]!; if (it.t === "shape" ? names.has(it.a ?? "") || names.has(it.b ?? "") : it.t === "dim" && (names.has(it.ar?.[0] ?? "") || names.has(it.br?.[0] ?? ""))) all.add(i); }
  return all;
}

/**
 * The items of the page in front. `current` is always the list as it stands. While many are dragged together it is worked
 * out only when someone asks for it (a save, the hand letting go): a frame needs `carry` alone, the list the drag began
 * from and how far it has come.
 */
export class Held {
  carry: Carry | null = null;
  /** The last one, put down. Whoever asks holds its list against the one there is now: letting go sets the list twice. */
  landed: Carry | null = null;
  private list: BoardItem[] | null = [];
  get current(): BoardItem[] {
    const c = this.carry;
    if (this.list) return this.list;
    const to = toOf(c!), made = c!.from.map((it, i) => (c!.ids.has(i) ? to(it) : it));
    return (this.list = c!.made = c!.by ? relink(made) : made);
  }
  set current(l: BoardItem[]) { this.list = l; if (this.carry?.made) this.landed = this.carry; this.carry = null; }
  move(from: BoardItem[], ids: Set<number>, dx: number, dy: number) { this.carry = { from, ids, dx, dy }; this.list = null; }
  turn(from: BoardItem[], ids: Set<number>, by: NonNullable<Carry["by"]>) { this.carry = { from, ids, dx: 0, dy: 0, by }; this.list = null; }
}

const MANY = 40; // fewer are as quick one by one
/** Whether moving `ids` only moves them: nothing is tied to or from anything, and none is set in type over the canvas or wears a link's badge. */
export const carries = (items: BoardItem[], ids: Set<number>): boolean =>
  ids.size > MANY && !items.some((it, i) => (it.t === "shape" && (!!(it.a || it.b) || it.r === "elbow")) || (it.t === "dim" && !!(it.ar || it.br)) || it.t === "symbol" || (ids.has(i) && (!!it.ln || it.t === "math" || it.t === "dim" || it.t === "ruler" || (it.t !== "stroke" && !!inlineTex(it)))));
/** Whether there is so much ink among `ids` that it is worth going along as a picture. */
export const muchInk = (items: BoardItem[], ids: Iterable<number>): boolean => { let n = 0; for (const i of ids) if (items[i]?.t === "stroke" && ++n > MANY) return true; return false; };

const opaque = (it: BoardItem) => it.t === "note" || it.t === "image" || it.t === "graph" || (it.t === "shape" && !!it.f);
const meets = (a: Box, b: Box) => a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1];
const DEEP = 3;
export interface Band { rest: number[]; ink: number[] }
/**
 * `ids` in bands from the bottom up, each some items that are not ink and then ink that is one picture: what covers what
 * stays so, with as few pictures as that takes (nearly always one). Highlighter lies under everything.
 * shortcut: a fourth layer of ink between notes joins the third, and past four million pairs all ink is over all else, until it is put down.
 */
export function bandsOf(items: BoardItem[], ids: Iterable<number>, box: (it: BoardItem) => Box): Band[] {
  const ink: number[] = [], marker: number[] = [], rest: number[] = [];
  for (const i of [...ids].sort((a, b) => a - b)) { const it = items[i]!; (it.t !== "stroke" ? rest : it.e ? marker : ink).push(i); }
  const rb = rest.map((i) => box(items[i]!)), ib = ink.map((i) => box(items[i]!)), level = new Uint8Array(ink.length), at = new Uint8Array(rest.length), top = new Uint8Array(rest.length);
  const count = rest.length * ink.length <= 4e6;
  if (count) for (let k = rest.length - 1; k >= 0; k--) top[k] = +(!ink.some((i, n) => i > rest[k]! && meets(ib[n]!, rb[k]!)) && !rest.some((_, n) => n > k && !top[n] && meets(rb[n]!, rb[k]!))); // nothing lies on it: painted last, it needs no picture of its own
  if (count) rest.forEach((i, k) => {
    if (top[k]) return;
    let l = 0;
    for (let n = 0; n < k; n++) if (!top[n] && at[n]! > l && meets(rb[n]!, rb[k]!)) l = at[n]!;
    if (opaque(items[i]!)) for (let n = 0; n < ink.length && ink[n]! < i; n++) if (level[n]! >= l && meets(ib[n]!, rb[k]!)) l = level[n]! + 1;
    at[k] = l = Math.min(l, DEEP - 1);
    for (let n = 0; n < ink.length; n++) if (ink[n]! > i && level[n]! < l && meets(ib[n]!, rb[k]!)) level[n] = l;
  });
  const out: Band[] = Array.from({ length: DEEP }, (_, l) => ({ rest: rest.filter((_, k) => !top[k] && at[k] === l), ink: ink.filter((_, n) => level[n] === l) }));
  if (marker.some((i) => { const b = box(items[i]!); return rb.some((q) => meets(b, q)); })) out.unshift({ rest: [], ink: marker }); else out[0]!.ink.unshift(...marker);
  out.push({ rest: rest.filter((_, k) => top[k]), ink: [] });
  return out.filter((b) => b.rest.length || b.ink.length);
}

/** The outermost points of some ink, each with half its width there: the box round it, turned or stretched any way, comes from these alone. */
export function rimOf(items: BoardItem[], ids: number[]): [number, number, number][] {
  type P = [number, number, number];
  const strokes = ids.map((i) => items[i] as BoardStroke), side = (a: P, b: P, x: number, y: number) => (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
  let rim: P[] = [];
  const take = (s: BoardStroke) => {
    const all = [...rim];
    for (let i = 0; i + 2 < s.p.length; i += 3) all.push([s.p[i]!, s.p[i + 1]!, widthAt(s.w, s.p[i + 2]!) / 2]);
    all.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    const half = (l: P[]) => { const h: P[] = []; for (const q of l) { while (h.length > 1 && side(h[h.length - 2]!, h[h.length - 1]!, q[0], q[1]) <= 0) h.pop(); h.push(q); } h.pop(); return h; };
    rim = all.length < 3 ? all : [...half(all), ...half(all.reverse())];
  };
  const far = new Set<BoardStroke>(); // the furthest out every way first: then hardly any of the others reaches past those
  for (let k = 0; k < 16; k++) {
    const x = Math.cos((k * Math.PI) / 8), y = Math.sin((k * Math.PI) / 8); let most = -Infinity, s: BoardStroke | undefined;
    for (const q of strokes) { const b = strokeBox(q), d = x * (x > 0 ? b[2] : b[0]) + y * (y > 0 ? b[3] : b[1]); if (d > most) { most = d; s = q; } }
    if (s) far.add(s);
  }
  far.forEach(take);
  for (const s of strokes) {
    if (far.has(s)) continue;
    const b = strokeBox(s);
    if (rim.length < 3 || rim.some((q, i) => { const z = rim[(i + 1) % rim.length]!; return side(q, z, b[0], b[1]) < 0 || side(q, z, b[2], b[1]) < 0 || side(q, z, b[2], b[3]) < 0 || side(q, z, b[0], b[3]) < 0; })) take(s);
  }
  return rim;
}
/** The box round a rim once it has gone by `m`. */
export function rimBox(rim: [number, number, number][], m: Mat): Box {
  const k = (Math.hypot(m[0], m[1]) + Math.hypot(m[2], m[3])) / 2, o: Box = [Infinity, Infinity, -Infinity, -Infinity]; // a line's width grows by the mean
  for (const [X, Y, h] of rim) { const x = m[0] * X + m[2] * Y + m[4], y = m[1] * X + m[3] * Y + m[5], w = h * k; o[0] = Math.min(o[0], x - w); o[1] = Math.min(o[1], y - w); o[2] = Math.max(o[2], x + w); o[3] = Math.max(o[3], y + w); }
  return o;
}
