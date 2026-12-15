import { bounds, inlineTex, shiftOf, strokeBox, widthAt, type Box, type Units, type View } from "@/lib/board";
import type { BoardItem, BoardMath, BoardStroke } from "@/lib/types";
import { detail, dotColour, dotsFor, inkBox, oldInk, outline, paintItem, paintJunctions, paperFill, startLabels } from "./paint";
import type { Carry } from "@/lib/boardHeld";
import { BoardTiles, type Change, type Source } from "./tiles";

const boxes = new WeakMap<BoardItem, Box>();
/** An item's box, worked out once. Typeset maths is asked each time: its size is measured later, and once for every copy of the formula. */
export const itemBox = (it: BoardItem): Box => {
  if (it.t === "stroke") return strokeBox(it);
  if (it.t === "math" || (it.t === "text" && inlineTex(it))) return bounds(it);
  let b = boxes.get(it);
  if (!b) boxes.set(it, (b = bounds(it)));
  return b;
};
/** The box round several items, from their kept boxes. */
export const boxOf = (items: BoardItem[]): Box | null => {
  let o: Box | null = null;
  for (const it of items) { const b = itemBox(it); if (!o) o = [...b]; else { o[0] = Math.min(o[0], b[0]); o[1] = Math.min(o[1], b[1]); o[2] = Math.max(o[2], b[2]); o[3] = Math.max(o[3], b[3]); } }
  return o;
};

const reach = (it: BoardItem) => inkBox(it, itemBox(it));
/** A stroke's reach into `at`, a little generous: no list made and nothing kept, which is what a board's first picture waited for. */
function strokeReach(s: BoardStroke, at: Float64Array, k: number) {
  const p = s.p;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (let i = 0; i + 2 < p.length; i += 3) { const x = p[i], y = p[i + 1]; if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; }
  const m = widthAt(s.w, 1) / 2 + s.w * 2 + 1; // as `inkBox` has it
  at[k] = x0 - m; at[k + 1] = y0 - m; at[k + 2] = x1 + m; at[k + 3] = y1 + m;
}
const SHADE = 10; // device px past an item's ink: a note's shadow, and the softness of an edge

const texOf = new WeakMap<BoardItem[], [number, BoardMath][]>();
/** The items with maths to typeset (a maths item, or words with $…$ in them), by index, found once a list. */
export const mathsIn = (items: BoardItem[]) => {
  let l = texOf.get(items);
  if (!l) texOf.set(items, (l = items.flatMap((it, i) => { const m = it.t === "math" ? it : it.t === "stroke" ? null : inlineTex(it); return m ? [[i, m] as [number, BoardMath]] : []; })));
  return l;
};

export interface Look { items: BoardItem[]; ink: string; units: Units; /** the sheet's colour, for a shape filled with "paper", and the Smoothing setting, for ink from before it: tiles are painted between frames too, when another board may have set its own */ paper: string; smooth: number; /** anything else the whole picture hangs on */ key: string; /** counts sharper pages drawn since */ img: number; /** the item being typed into, drawn by its text box instead */ edit: number; /** a drag is under way: what it changes is lifted out of the tiles and drawn over them */ drag: boolean; /** many items on their way by the same amount: `items` is the list they set out from */ carry?: Carry | null }

/** A board's settled items on tiles: works out what changed since the last frame, so only that is painted again. */
export class Scene implements Source {
  private was: Look | null = null;
  private now!: Look;
  private at = new Float64Array(0); // the items' boxes with their reach, four numbers each
  private spare = new Float64Array(0); // the array before that, to write the next in
  private hidden = new Set<number>(); // typeset over the canvas instead
  private from = 0; // the first of the items just added on top
  private lifted = new Set<number>();
  private came = new Set<string>(); // pictures in since the last frame
  private tiles: BoardTiles;
  private over: BoardTiles | null = null; // what is carried, on tiles of its own: a frame lays them down where the hand is
  private up: number[] = []; // which those are, in order

  constructor(private again: () => void) { this.tiles = new BoardTiles(this, again); }
  free() { this.tiles.free(); this.down(); this.was = null; this.lifted.clear(); }
  /** Another page: nothing of the last one may show while it is painted. */
  clear() { this.tiles.clear(); this.down(); this.was = null; this.lifted.clear(); }
  private down() { this.over?.free(); this.over = null; this.up = []; }

  /** A picture has loaded; whether it is on this board. */
  loaded(src: string) { const on = !!this.was?.items.some((it) => it.t === "image" && it.src === src); if (on) this.came.add(src); return on; }

  private sees(i: number, b: Box) { const a = this.at, k = i * 4; return a[k] <= b[2] && a[k + 2] >= b[0] && a[k + 1] <= b[3] && a[k + 3] >= b[1]; }
  private item(g: CanvasRenderingContext2D, i: number) { paintItem(g, this.now.items[i], this.now.ink, this.now.units); }
  private shown = (i: number) => i !== this.now.edit && !this.lifted.has(i) && !this.hidden.has(i);

  private begin(scale: number) { detail.scale = scale; paperFill.c = this.now.paper; oldInk.smooth = this.now.smooth; }
  paint(g: CanvasRenderingContext2D, at: Box, scale: number, quick = false) {
    const { items, ink } = this.now, m = SHADE / scale, box: Box = [at[0] - m, at[1] - m, at[2] + m, at[3] + m];
    this.begin(scale);
    detail.quick = quick && items.length > 300; // fewer have their outlines made in a few ms
    startLabels(true);
    const seen: number[] = [];
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      if (!(this.sees(i, box) || it.t === "dim" || it.t === "ruler") || !this.shown(i)) continue; // their labels nudge each other, so all are painted
      if (it.t === "stroke" && it.e) this.item(g, i); else seen.push(i); // highlighter under the ink
    }
    for (const i of seen) this.item(g, i);
    paintJunctions(g, items, ink);
    startLabels(false);
    detail.scale = Infinity;
    detail.quick = false;
  }
  /** The carried items, where they set out from. */
  private carried: Source = {
    paint: (g, at, scale, quick = false) => {
      const m = SHADE / scale, box: Box = [at[0] - m, at[1] - m, at[2] + m, at[3] + m];
      this.begin(scale);
      detail.quick = quick;
      for (const i of this.up) if (this.sees(i, box)) this.item(g, i);
      detail.scale = Infinity;
      detail.quick = false;
    },
    paintAdded: () => {},
  };
  private upto = 0; // how far `ready` has come, in the items as they are
  /** The outlines a zoom or a pan from here will want: the first picture is drawn without them. */
  ready(box: Box, ms: number) {
    const { items } = this.now, t0 = performance.now();
    oldInk.smooth = this.now.smooth;
    for (let i = this.upto; i < items.length; i++) {
      const it = items[i];
      if (it.t !== "stroke") continue;
      strokeBox(it); // what the rubber, a press and a lasso ask of every line
      const line = !it.e && this.sees(i, box);
      if (line) outline((shiftOf(it)?.of ?? it) as BoardStroke);
      if ((line || i % 64 === 0) && performance.now() - t0 > ms) { this.upto = i + 1; return false; }
    }
    this.upto = 0;
    return true;
  }
  paintAdded(g: CanvasRenderingContext2D, at: Box, scale: number) {
    const m = SHADE / scale, box: Box = [at[0] - m, at[1] - m, at[2] + m, at[3] + m];
    this.begin(scale);
    for (let i = this.from; i < this.now.items.length; i++) if (this.shown(i) && this.sees(i, box)) this.item(g, i);
    detail.scale = Infinity;
  }

  private change(): Change | null {
    const w = this.was, n = this.now;
    if (!w) return null;
    const dirty: Box[] = [], added: Box[] = [], a = w.items, b = n.items;
    if (a[w.edit] !== b[n.edit]) for (const [l, i] of [[a, w.edit], [b, n.edit]] as const) if (l[i]) dirty.push(reach(l[i]));
    if (!n.drag && this.lifted.size) { for (const i of this.lifted) if (b[i]) dirty.push(reach(b[i])); this.lifted.clear(); }
    if (n.carry && !this.over) {
      this.up = [...n.carry.ids].sort((x, y) => x - y);
      this.over = new BoardTiles(this.carried, this.again);
      for (const i of this.up) if (!this.lifted.has(i)) { this.lifted.add(i); dirty.push(reach(b[i])); }
    } else if (!n.carry && this.over) this.down();
    if (this.over && (this.came.size || w.img !== n.img)) this.over.clear(); // a picture among them, or a sharper page, has come in
    if (this.came.size) { for (const it of b) if (it.t === "image" && this.came.has(it.src)) dirty.push(reach(it)); this.came.clear(); }
    if (a !== b) {
      let p = 0, q = 0;
      const least = Math.min(a.length, b.length);
      while (p < least && a[p] === b[p]) p++;
      while (q < least - p && a[a.length - 1 - q] === b[b.length - 1 - q]) q++;
      const gone = a.slice(p, a.length - q), come = b.slice(p, b.length - q);
      if (n.drag && a.length === b.length) {
        gone.forEach((it, k) => { if (it !== come[k] && !this.lifted.has(p + k)) { this.lifted.add(p + k); dirty.push(reach(it)); } });
      } else {
        if (!gone.length && !q && !dotsFor(b).length && come.every((it) => it.t !== "dim" && it.t !== "ruler" && !(it.t === "stroke" && it.e))) { this.from = p; for (const it of come) added.push(reach(it)); }
        else {
          const A = new Set(gone), B = new Set(come), stay = come.filter((it) => A.has(it));
          for (const it of gone) if (!B.has(it)) dirty.push(reach(it));
          for (const it of come) if (!A.has(it)) dirty.push(reach(it));
          if (stay.length && gone.filter((it) => B.has(it)).some((it, k) => it !== stay[k])) for (const it of stay) dirty.push(reach(it)); // put in another order
        }
      }
      if ([...gone, ...come].some((it) => it.t === "dim" || it.t === "ruler")) for (const it of b) if (it.t === "dim" || it.t === "ruler") dirty.push(reach(it)); // each nudges the others' labels
      const d0 = dotsFor(a), d1 = dotsFor(b);
      if (d0.length || d1.length) {
        const same = dotColour(a) === dotColour(b), has = (l: [number, number][]) => new Set(same ? l.map(String) : []), h0 = has(d0), h1 = has(d1);
        for (const d of [...d0.filter((x) => !h1.has(String(x))), ...d1.filter((x) => !h0.has(String(x)))]) dirty.push([d[0] - 5, d[1] - 5, d[0] + 5, d[1] + 5]);
      }
    }
    if (w.img !== n.img) return { all: true, dirty: [], added: [] };
    if (dirty.length > 400) return { dirty: [dirty.reduce((x, y) => [Math.min(x[0], y[0]), Math.min(x[1], y[1]), Math.max(x[2], y[2]), Math.max(x[3], y[3])])], added }; // as one box, and still at once: what is put down must not be gone for a frame
    return dirty.length || added.length ? { dirty, added } : null;
  }

  /** One frame of the settled items, `W` by `H` device px; the context is left at the identity. */
  draw(ctx: CanvasRenderingContext2D, look: Look, v: View, dpr: number, W: number, H: number, end?: View) {
    this.now = look;
    if (!this.was || this.was.items !== look.items) {
      const l = look.items, was0 = this.at, at = this.spare.length >= l.length * 4 ? this.spare : new Float64Array(l.length * 6), had = this.was?.items ?? [];
      this.spare = was0;
      this.at = at;
      for (let i = 0, j = 0; i < l.length; i++) {
        const it = l[i], k = i * 4;
        // The same line as before, a few places on when some before it were rubbed out: the box it had.
        for (let n = j; n < j + 64 && n < had.length; n++) if (had[n] === it) { j = n; break; }
        if (it.t === "stroke" && !shiftOf(it)) { if (it === had[j]) { const o = j * 4; at[k] = was0[o]; at[k + 1] = was0[o + 1]; at[k + 2] = was0[o + 2]; at[k + 3] = was0[o + 3]; j++; } else strokeReach(it, at, k); }
        else { const b = reach(it); at[k] = b[0]; at[k + 1] = b[1]; at[k + 2] = b[2]; at[k + 3] = b[3]; }
      }
      this.hidden = new Set(mathsIn(l).filter(([i]) => l[i].t !== "note").map(([i]) => i));
    }
    if (this.was && (this.was.ink !== look.ink || this.was.key !== look.key)) this.clear();
    const ch = this.change();
    this.was = look;
    this.tiles.draw(ctx, v, dpr, W, H, ch, end);
    if (this.over && look.carry) { const { dx, dy } = look.carry, to = (w: View): View => ({ x: w.x + dx * w.z, y: w.y + dy * w.z, z: w.z }); this.over.draw(ctx, to(v), dpr, W, H, null, end && to(end)); return; }
    if (!this.lifted.size) return;
    const r = v.z * dpr, box: Box = [-v.x / v.z, -v.y / v.z, (W / dpr - v.x) / v.z, (H / dpr - v.y) / v.z];
    ctx.setTransform(r, 0, 0, r, Math.round(v.x * dpr), Math.round(v.y * dpr)); // where its tiles had it
    this.begin(r);
    ctx.lineCap = ctx.lineJoin = "round";
    for (const i of [...this.lifted].sort((x, y) => x - y)) if (i !== look.edit && !this.hidden.has(i) && this.sees(i, box)) this.item(ctx, i);
    detail.scale = Infinity;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }
}
