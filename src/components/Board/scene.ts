import { bounds, inlineTex, shiftOf, strokeBox, widthAt, type Box, type Units, type View } from "@/lib/board";
import { isLight } from "@/lib/ink";
import type { BoardItem, BoardMath, BoardStroke } from "@/lib/types";
import { THIN_PX, detail, dotColour, dotsFor, inkBox, oldInk, outline, paintItem, paintJunctions, paperFill, startLabels, thinLine } from "./paint";
import { alongWith, matOf, muchInk, othersIn, restOf, toOf, STAY, type Carry, type Mat } from "@/lib/boardHeld";
import { Lift, type Stand } from "./lift";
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
const PART = 96; // items painted between two looks at the clock
const SHADE = 10; // device px past an item's ink: a note's shadow, and the softness of an edge

const texOf = new WeakMap<BoardItem[], [number, BoardMath][]>();
/** The items with maths to typeset (a maths item, or words with $…$ in them), by index, found once a list. */
export const mathsIn = (items: BoardItem[]) => {
  let l = texOf.get(items);
  if (!l) texOf.set(items, (l = items.flatMap((it, i) => { const m = it.t === "math" ? it : it.t === "stroke" ? null : inlineTex(it); return m ? [[i, m] as [number, BoardMath]] : []; })));
  return l;
};

export interface Look { items: BoardItem[]; ink: string; units: Units; /** the sheet's colour, for a shape filled with "paper", and the Smoothing setting, for ink from before it: tiles are painted between frames too, when another board may have set its own */ paper: string; smooth: number; /** anything else the whole picture hangs on */ key: string; /** counts sharper pages drawn since */ img: number; /** the item being typed into, drawn by its text box instead */ edit: number; /** a drag is under way: what it changes is lifted out of the tiles and drawn over them */ drag: boolean; /** many items on their way by the same amount: `items` is the list they set out from */ carry?: Carry | null; /** the last such, put down */ landed?: Carry | null; /** what is chosen, while no hand is on the board: much of it is got ready to be turned or resized */ sel?: number[] }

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
  private landing: Carry | null = null; // what was carried is put down: still shown as it was carried until `land` is ready to take over
  private land: BoardTiles | null = null; // the whole board as it is now, being painted a little a frame
  private whole = false; // painting for `land`: nothing is lifted there
  // Turned, resized, or moved with things tied to it: the ink goes as pictures, the rest is drawn over them afresh each frame.
  private lift: Lift | null = null; // made ready while the items are only chosen
  private held = false; // and now in the hand, or put down and not yet landed
  private kept: BoardTiles | null = null; // the board as it was, for when the hand lets go of it where it was
  private early = 0;
  private idle = 0;
  private lastM: Mat | null = null; // where it was last frame, and the view
  private lastV: Mat | null = null;

  constructor(private again: () => void) { this.tiles = new BoardTiles(this, again); }
  free() { this.tiles.free(); this.down(); this.was = null; this.lifted.clear(); }
  /** Another page: nothing of the last one may show while it is painted. */
  clear() { this.tiles.clear(); this.down(); this.was = null; this.lifted.clear(); }
  private down() { this.over?.free(); this.land?.free(); this.kept?.free(); this.over = this.land = this.landing = this.kept = null; this.up = []; this.held = false; this.unready(); }
  private unready() { this.quiet(); this.lift?.free(); this.lift = null; }
  private quiet() { window.clearTimeout(this.early); if (this.idle) window.cancelIdleCallback?.(this.idle); this.idle = 0; }

  /** A picture has loaded; whether it is on this board. */
  loaded(src: string) { const on = !!this.was?.items.some((it) => it.t === "image" && it.src === src); if (on) this.came.add(src); return on; }

  private sees(i: number, b: Box) { const a = this.at, k = i * 4; return a[k] <= b[2] && a[k + 2] >= b[0] && a[k + 1] <= b[3] && a[k + 3] >= b[1]; }
  private item(g: CanvasRenderingContext2D, i: number) { paintItem(g, this.now.items[i], this.now.ink, this.now.units); }
  private shown = (i: number) => i !== this.now.edit && (this.whole || !this.lifted.has(i)) && !this.hidden.has(i);

  private begin(scale: number) { detail.scale = scale; paperFill.c = this.now.paper; oldInk.smooth = this.now.smooth; }
  /** What is in `at`, in the order it is painted: highlighter under the ink. */
  private list(at: Box, scale: number): number[] {
    const { items } = this.now, m = SHADE / scale, x0 = at[0] - m, y0 = at[1] - m, x1 = at[2] + m, y1 = at[3] + m, a = this.at, under: number[] = [], seen: number[] = [];
    for (let i = 0, k = 0; i < items.length; i++, k += 4) {
      if (!(a[k] <= x1 && a[k + 2] >= x0 && a[k + 1] <= y1 && a[k + 3] >= y0) || !this.shown(i)) continue;
      const it = items[i];
      (it.t === "stroke" && it.e ? under : seen).push(i);
    }
    return under.concat(seen);
  }
  /** Paint `l` from its `k`th to its `end`th. Lines in a row too thin to show their width, of one pen, are one path: far out, that is nearly all of a page of writing. */
  private items(g: CanvasRenderingContext2D, l: number[], k: number, end: number, scale: number, items = this.now.items) {
    const { ink } = this.now;
    const thin = (it: BoardItem | undefined) => (it?.t === "stroke" && !it.e && (it.o ?? 1) >= 1 && it.w * scale < THIN_PX ? it : null);
    while (k < end) {
      const s = thin(items[l[k]]), c = s && (s.c === "ink" ? ink : s.c);
      if (!s || isLight(c!) === null) { paintItem(g, items[l[k++]], ink, this.now.units); continue; } // see-through ink darkens where two lines cross
      g.beginPath();
      for (let n = s; k < end; k++, n = thin(items[l[k]])!) { if (!n || n.c !== s.c || n.w !== s.w) break; thinLine(g, n, scale); }
      g.strokeStyle = c!;
      g.lineWidth = Math.max(s.w, 0.9 / scale);
      g.stroke();
    }
  }
  private dots(g: CanvasRenderingContext2D) { if (!this.held || this.whole) paintJunctions(g, this.now.items, this.now.ink); } // in the hand they go with the wires
  paint(g: CanvasRenderingContext2D, at: Box, scale: number, quick = false) {
    const { items } = this.now, l = this.list(at, scale);
    this.begin(scale);
    detail.quick = quick && items.length > 300; // fewer have their outlines made in a few ms
    startLabels(true);
    this.items(g, l, 0, l.length, scale);
    this.dots(g);
    startLabels(false);
    detail.scale = Infinity;
    detail.quick = false;
  }
  private epoch = 0; // counts the changes to what is painted
  inParts(at: Box, scale: number) { return this.parts(this.list(at, scale), scale); }
  private parts(l: number[], scale: number, dots = true) {
    const epoch = this.epoch, part = l.some((i) => this.now.items[i].t === "dim" || this.now.items[i].t === "ruler") ? Infinity : PART; // their labels nudge each other, so those are painted together
    let k = 0;
    return (g: CanvasRenderingContext2D) => {
      if (epoch !== this.epoch) return null;
      const end = Math.min(l.length, k + part);
      this.begin(scale);
      startLabels(true);
      this.items(g, l, k, end, scale);
      k = end;
      if (dots && k === l.length) this.dots(g);
      startLabels(false);
      detail.scale = Infinity;
      return k === l.length;
    };
  }
  /** The carried items, where they set out from. */
  private carried: Source = {
    paint: (g, at, scale, quick = false) => {
      const l = this.upIn(at, scale);
      this.back(g);
      this.begin(scale);
      detail.quick = quick;
      this.items(g, l, 0, l.length, scale);
      detail.scale = Infinity;
      detail.quick = false;
    },
    inParts: (at, scale) => { const part = this.parts(this.upIn(at, scale), scale, false); return (g) => { this.back(g); return part(g); }; },
    paintAdded: () => {},
  };
  /** Once put down they are in the list where they landed: painted from there, back to where they set out. */
  private back(g: CanvasRenderingContext2D) { if (this.landing) g.translate(-this.landing.dx, -this.landing.dy); }
  private upIn(at: Box, scale: number) { const m = SHADE / scale, { dx, dy } = this.landing ?? { dx: 0, dy: 0 }, box: Box = [at[0] + dx - m, at[1] + dy - m, at[2] + dx + m, at[3] + dy + m]; return this.up.filter((i) => this.sees(i, box)); }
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

  private placed = 0; // how many of the items have their box in `at`
  private same = 0; // the next of the last list's that may be the same one
  private had: BoardItem[] = []; // that list, its boxes in `at` until the new ones are all in `spare`
  /** Work the items' boxes out, for up to `ms`; true when all are. */
  private place(ms: number): boolean {
    const l = this.now.items, { at: was, spare: at, had } = this, t0 = performance.now();
    for (let i = this.placed, j = this.same; i < l.length; i++) {
      if (i % 32 === 31 && ms < 1e3 && performance.now() - t0 > ms) { this.placed = i; this.same = j; return false; }
      const it = l[i], k = i * 4;
      // The same line as before, a few places on when some before it were rubbed out: the box it had.
      for (let n = j; n < j + 64 && n < had.length; n++) if (had[n] === it) { j = n; break; }
      if (it.t === "stroke" && !shiftOf(it) && (it === had[j] || ms > 1e3)) { if (it === had[j]) { const o = j * 4; at[k] = was[o]; at[k + 1] = was[o + 1]; at[k + 2] = was[o + 2]; at[k + 3] = was[o + 3]; j++; } else strokeReach(it, at, k); }
      else if (it.t === "dim" || it.t === "ruler") { at[k] = at[k + 1] = -Infinity; at[k + 2] = at[k + 3] = Infinity; } // their labels nudge each other, so all are painted everywhere
      else { const b = reach(it); at[k] = b[0]; at[k + 1] = b[1]; at[k + 2] = b[2]; at[k + 3] = b[3]; }
    }
    if (this.placed < l.length || this.had.length) { this.at = at; this.spare = was; }
    this.placed = l.length;
    this.had = [];
    return true;
  }
  /** Whether `n` is `w` with what was in the hand put down, and nothing else. */
  private puts(w: Look, n: Look) { const m = !n.carry && w.carry && n.landed?.ids === w.carry.ids ? n.landed.made! : null; return !!m && m.length === n.items.length && n.items.every((it, i) => it === m[i]); }
  private change(): Change | null {
    const w = this.was, n = this.now;
    if (!w) return null;
    const dirty: Box[] = [], added: Box[] = [], a = w.items, b = n.items;
    const same = w.img === n.img && !this.came.size && a[w.edit] === b[n.edit];
    if (n.carry && (n.carry.by || this.held)) { this.hold(n.carry, same && a === b); this.came.clear(); return same ? null : { all: true, dirty: [], added: [] }; }
    if (this.held && !this.landing) {
      const put = this.puts(w, n);
      if (!same || !(put || this.kept || a === b)) { this.down(); this.lifted.clear(); dirty.push([-1e7, -1e7, 1e7, 1e7]); }
      else if (put || !this.kept) { // let go: it stays a picture until the whole board is painted with it there
        this.landing = put ? n.landed! : { from: a, ids: this.lift!.chosen, dx: 0, dy: 0 };
        this.land = new BoardTiles(this, this.again);
        this.kept?.free();
        this.kept = null;
        return null;
      } else { // taken back
        this.tiles.free();
        this.tiles = this.kept!;
        this.kept = null;
        this.held = false;
        this.lifted.clear();
        this.epoch++;
      }
    }
    if (this.landing) {
      if (same && a === b && !n.carry) return null;
      this.down(); // something else happened before it was ready: all of it now, as it would have been
      this.lifted.clear();
      dirty.push([-1e7, -1e7, 1e7, 1e7]);
    }
    if (this.over && same && this.puts(w, n)) {
      this.landing = n.landed!;
      this.land = new BoardTiles(this, this.again);
      return null;
    }
    if (this.over && w.carry && !n.carry && same && a === b) { // let go of where it was taken from
      this.landing = { from: a, ids: w.carry.ids, dx: 0, dy: 0 };
      this.land = new BoardTiles(this, this.again);
      return null;
    }
    if (a[w.edit] !== b[n.edit]) for (const [l, i] of [[a, w.edit], [b, n.edit]] as const) if (l[i]) dirty.push(reach(l[i]));
    if (!n.drag && this.lifted.size) { for (const i of this.lifted) if (b[i]) dirty.push(reach(b[i])); this.lifted.clear(); }
    if (n.carry && !this.over) {
      const under = (i: number) => { const it = b[i]; return it.t === "stroke" && it.e ? 0 : 1; };
      this.up = [...n.carry.ids].sort((x, y) => under(x) - under(y) || x - y); // highlighter under the ink, as it lies on the board
      if (this.up.length === b.length && !this.lifted.size && !dirty.length && a === b && same && !dotsFor(b).length) { // all there is: the tiles that show it go with the hand, and nothing is left behind
        this.over = this.tiles;
        this.over.src = this.carried;
        this.tiles = new BoardTiles(this, this.again);
        this.up.forEach((i) => this.lifted.add(i));
        this.epoch++;
        return null;
      }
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

  /** Take hold of `c`. `same`: nothing else has changed since the last frame. */
  private hold(c: Carry, same: boolean) {
    if (this.held && this.landing && same && this.lift!.holds(this.lift!.from, c.ids)) { // taken again before it had landed: the pictures there are will do
      this.lift!.settled(matOf(this.landing), c.from);
      this.land?.free();
      this.land = this.landing = null;
    }
    if (this.held && (this.landing || this.lift!.from !== c.from)) { this.down(); this.lifted.clear(); }
    if (!same) { this.kept?.free(); this.kept = null; } // what it shows is not how the board would be
    if (this.held) return;
    if (this.landing || this.over || !this.lift?.holds(c.from, c.ids)) { this.down(); this.make(c.from, c.ids); }
    this.quiet();
    this.held = true;
    if (same && !this.lifted.size) { this.kept = this.tiles; this.kept.rests(); } else this.tiles.free();
    this.lifted = new Set(this.lift!.ids);
    this.tiles = new BoardTiles(this, this.again);
    this.epoch++;
  }
  private make(from: BoardItem[], chosen: Set<number>) {
    const paint = (g: CanvasRenderingContext2D, items: BoardItem[], scale: number, quick: boolean) => {
      this.begin(scale);
      detail.quick = quick;
      this.items(g, items.map((_, i) => i), 0, items.length, scale, items);
      detail.scale = Infinity;
      detail.quick = false;
    };
    this.lift = new Lift(from, chosen, alongWith(from, chosen), paint, reach, this.again);
  }
  private stand(v: View, dpr: number, W: number, H: number, c?: Carry): Stand { const r = v.z * dpr; return { view: [r, 0, 0, r, Math.round(v.x * dpr), Math.round(v.y * dpr)], scale: r, W, H, m: c ? matOf(c) : STAY, to: c ? toOf(c) : null }; }
  /** Much ink is chosen and no hand is on it: what taking hold of it will want is painted in the quiet after a frame. */
  private ahead(sel: number[], v: View, dpr: number, W: number, H: number) {
    const later = (f: (idle?: IdleDeadline) => void, ms: number) => { this.early = window.setTimeout(() => (window.requestIdleCallback ? (this.idle = window.requestIdleCallback(f, { timeout: 500 })) : f()), ms); }; // in the gaps between frames, where there are such (not WebKit)
    this.quiet();
    const { items } = this.now;
    if (this.lift && (this.lift.from !== items || this.lift.chosen.size !== sel.length || !sel.every((i) => this.lift!.chosen.has(i)))) this.unready();
    if (!this.lift && !muchInk(items, sel)) return;
    const st = this.stand(v, dpr, W, H), go = (idle?: IdleDeadline) => {
      if (!this.lift) this.make(items, new Set(sel));
      else if (this.lift.work(st, idle ? Math.min(3, idle.timeRemaining() - 0.5) : 3)) return void this.lift.inkBox(STAY);
      later(go, 12);
    };
    later(go, 90);
  }
  /** The box round what is in the hand, or just put down, without going through its every point; null for nothing. */
  heldBox(c = this.was?.carry ?? this.landing): Box | null {
    if (!this.held || !c || this.lift!.from !== c.from) return null;
    const rest = restOf(c), l = othersIn(c.from).flatMap((i, k) => (c.ids.has(i) && c.from[i].t !== "stroke" ? [rest[k]] : [])), b = boxOf(l), k = this.lift!.inkBox(matOf(c));
    return b && k ? [Math.min(b[0], k[0]), Math.min(b[1], k[1]), Math.max(b[2], k[2]), Math.max(b[3], k[3])] : b ?? k ?? null;
  }
  private lay(ctx: CanvasRenderingContext2D, c: Carry, st: Stand) {
    const lift = this.lift!, rest = restOf(c), at = new Map(othersIn(c.from).map((i, k) => [i, rest[k]])), r = st.scale, [, , , , X, Y] = st.view, pad = 400;
    const x0 = -X / r - pad, y0 = -Y / r - pad, x1 = (st.W - X) / r + pad, y1 = (st.H - Y) / r + pad; // words run past an item's box: not by this much
    startLabels(true);
    lift.bands.forEach((b, n) => {
      ctx.setTransform(r, 0, 0, r, X, Y);
      ctx.lineCap = ctx.lineJoin = "round";
      this.begin(r);
      for (const i of b.rest) {
        if (i === this.now.edit || this.hidden.has(i)) continue;
        const it = at.get(i)!, q = itemBox(it);
        if (q[0] <= x1 && q[2] >= x0 && q[1] <= y1 && q[3] >= y0) paintItem(ctx, it, this.now.ink, this.now.units);
      }
      lift.lay(ctx, n, st);
    });
    ctx.setTransform(r, 0, 0, r, X, Y);
    paintJunctions(ctx, rest, this.now.ink);
    startLabels(false);
    detail.scale = Infinity;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  /** One frame of the settled items, `W` by `H` device px; the context is left at the identity. */
  draw(ctx: CanvasRenderingContext2D, look: Look, v: View, dpr: number, W: number, H: number, end?: View) {
    this.now = look;
    const puts = !!this.was && this.held && this.puts(this.was, look);
    if (!this.was || this.was.items !== look.items) {
      const l = look.items;
      this.had = this.was && this.placed >= this.was.items.length ? this.was.items : [];
      if (this.spare.length < l.length * 4) this.spare = new Float64Array(l.length * 6);
      this.placed = this.same = 0;
      this.hidden = new Set(mathsIn(l).filter(([i]) => l[i].t !== "note").map(([i]) => i));
    }
    if (!puts && !(this.held && this.landing && !look.carry)) this.place(Infinity); // put down, a lot of it: a little a frame, before the board is painted with it there
    if (this.was && (this.was.ink !== look.ink || this.was.key !== look.key)) this.clear();
    if (!this.was && look.carry) this.was = { ...look, carry: null, drag: false }; // the theme changed under the hand: what it holds is still in it
    const ch = this.change();
    if (ch || this.was?.items !== look.items) this.epoch++;
    this.was = look;
    if (this.held) return this.drawHeld(ctx, look, v, dpr, W, H, ch, end);
    this.tiles.draw(ctx, v, dpr, W, H, ch, end);
    if (look.sel && !this.over) this.ahead(look.sel, v, dpr, W, H); else this.quiet();
    const put = look.carry ?? this.landing;
    if (this.over && put) {
      const { dx, dy } = put, to = (w: View): View => ({ x: w.x + dx * w.z, y: w.y + dy * w.z, z: w.z }); this.over.draw(ctx, to(v), dpr, W, H, null, end && to(end));
      if (!this.land) return;
      this.whole = true;
      const done = this.land.prepare(v, dpr, W, H, 2);
      this.whole = false;
      if (done) {
        const t = this.tiles, lift = this.lift?.holds(put.from, put.ids) ? this.lift : null; // its pictures, moved with it, are still ready for the next turn
        this.tiles = this.land; this.land = null; t.free();
        if (lift) this.lift = null;
        this.down(); this.lifted.clear();
        if (lift) { lift.settled([1, 0, 0, 1, put.dx, put.dy], look.items); this.lift = lift; }
      }
      this.again();
      return;
    }
    if (!this.lifted.size) return;
    const r = v.z * dpr, box: Box = [-v.x / v.z, -v.y / v.z, (W / dpr - v.x) / v.z, (H / dpr - v.y) / v.z];
    ctx.setTransform(r, 0, 0, r, Math.round(v.x * dpr), Math.round(v.y * dpr)); // where its tiles had it
    this.begin(r);
    ctx.lineCap = ctx.lineJoin = "round";
    for (const i of [...this.lifted].sort((x, y) => x - y)) if (i !== look.edit && !this.hidden.has(i) && this.sees(i, box)) this.item(ctx, i);
    detail.scale = Infinity;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  private drawHeld(ctx: CanvasRenderingContext2D, look: Look, v: View, dpr: number, W: number, H: number, ch: Change | null, end?: View) {
    const t0 = performance.now(), c = look.carry ?? this.landing!, st = this.stand(v, dpr, W, H, c), lift = this.lift!;
    if (this.lifted.size < look.items.length) this.tiles.draw(ctx, v, dpr, W, H, ch, end); // what stays
    else ctx.setTransform(1, 0, 0, 1, 0, 0);
    while (!lift.ready) lift.work({ ...st, m: STAY, to: null }, 0, true); // taken hold of before it was ready
    this.lay(ctx, c, st);
    if (look.carry) { // a frame has 4 ms on a fast screen: the pictures get what the rest has left. A slow machine paints them when they are off by enough to see, or the hand rests
      const spent = performance.now() - t0, still = !!this.lastM && this.lastM.every((n, i) => n === st.m[i]) && this.lastV!.every((n, i) => n === st.view[i]);
      this.lastM = st.m; this.lastV = st.view;
      if ((!still && lift.close(st)) || !lift.work(st, Math.max(0.5, 1.5 - spent))) this.again();
      return;
    }
    this.whole = true;
    const done = this.place(2) && this.land!.prepare(v, dpr, W, H, 2);
    this.whole = false;
    if (done) { // the same on the board: from here it is tiles again, and the pictures wait for the next time
      this.tiles.free();
      this.tiles = this.land!;
      lift.settled(matOf(c), look.items);
      this.land = this.landing = null;
      this.held = false;
      this.lifted.clear();
    }
    this.again();
  }
}
