import type { View, Box } from "@/lib/board";

/**
 * What is settled on a board, kept painted in square tiles so a frame only lays tiles down: a pan paints the few that
 * come into view, a zoom lays down the ones it has (scaled) while a sharp set for the new zoom is painted a few
 * milliseconds a frame, and a change repaints only the part of the tiles it touched.
 *
 * Nothing here knows what an item is: `Source` says what is where and paints a rectangle of it.
 */
export interface Source {
  /** Paint everything in `box` (board units). The context is already clipped and scaled to `scale` pixels a unit. */
  paint(ctx: CanvasRenderingContext2D, box: Box, scale: number, quick?: boolean): void;
  /** The same painting in short spells, for a tile not on show yet: each call paints some more and says whether that was the last; null once the board has changed, and it must be begun again. */
  inParts?(box: Box, scale: number): (ctx: CanvasRenderingContext2D) => boolean | null;
  /** Get ready, for up to `ms`, what painting anywhere in `box` will need; true when all is. */
  ready?(box: Box, ms: number): boolean;
  /** Paint only what was just added on top (see `Change`). */
  paintAdded(ctx: CanvasRenderingContext2D, box: Box, scale: number): void;
}
/** What changed since the last frame: the boxes to paint again, or where something was only added on top. */
export interface Change { all?: boolean; dirty: Box[]; added: Box[] }

const SIDE = 512; // device px
const REST = 50; // ms without a change of zoom before the sharp set for it is begun
const STEP = 1.25; // how far a zoom may stretch the tiles before a sharper set is begun
const WIDE = 3; // the far set: this many views across and down, at 1 / WIDE of the sharpness, for what a fast zoom out uncovers
const JUMP = 8; // past this the old tiles are no use even for a moment
const EDGE = 10; // px past a change: a note's shadow is so many px at any zoom, and an edge is soft
const KEEP = 80; // tiles kept for reuse while things move: about 80 MB, two 4K views of them
const QUIET = 16; // and once the board is at rest
const PART = 0.8, MOST = 4; // ms of the graphics card's time set aside for one part of a tile not on show yet: from about twice what it takes an M4 Pro, for the card has the rest of the frame to draw too (with half of it a board is sharp no sooner: the glide takes longer), to what a slow card is left (see `pace`)
const BEHIND = 12; // ms after which a card not through with what it was given has fallen behind
const LATE = 1000; // ms after which a set still not whole is painted no slower than PART, whatever the card says

type State = 0 | 1 | 2; // never painted, out of date, right
interface Tile { c: HTMLCanvasElement; g: CanvasRenderingContext2D; st: State; /** what it will look like, half painted: laid down only when it is whole */ on?: { t: Tile; paint: (ctx: CanvasRenderingContext2D) => boolean | null } }
interface Level { r: number; tiles: Map<string, Tile>; /** when it was begun, for the set a zoom waits for */ since?: number }
type Cells = [number, number, number, number]; // first column, first row, last column, last row

let flush: CanvasRenderingContext2D | null = null;
const spare: Tile[] = []; // shared by every open board
let open = 0;
let busy = 0; // when the graphics card should be through with those it was given
let part = PART; // what is set aside now
let gl: WebGL2RenderingContext | null | undefined, mark: WebGLSync | null = null, put = 0; // draws nothing: only for its marks
/**
 * Whether the graphics card keeps up, asked of the card: a mark goes in behind the parts it was given, and is looked for a frame
 * later. The frames themselves don't tell: a page goes on at its usual rate with the card 100 ms behind, and a frame is late for many
 * other reasons. Chromium (so WebView2 too) sends canvases and marks to the card in one line; other engines may not, and keep PART.
 */
function pace(now: number, lead: number, zooming: boolean) {
  if (!mark) return;
  if (gl!.isContextLost()) { gl = undefined; mark = null; part = PART; return; } // the card was reset, or it is another one now
  const done = gl!.getSyncParameter(mark, gl!.SYNC_STATUS) === gl!.SIGNALED;
  if (!done && now - put < Math.max(BEHIND, 2 * lead)) return;
  if (!done) part = Math.min(MOST, part * 1.5);
  else if (zooming) part = Math.max(PART, part * 0.95); // the few it gets in the quiet show nothing
  if (!done) busy = Math.max(busy, now + BEHIND); // let it catch up
  gl!.deleteSync(mark);
  mark = null;
}
function setMark() {
  if (mark || !gl) return;
  mark = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
  gl.flush();
  put = performance.now();
}
/** A tile's strokes are turned into pixels only when it is first laid down: have that begun now. They are handed to the graphics card, not waited for, so the clock here shows about a tenth of what they take (see `pace`). */
export function settle(t: { c: HTMLCanvasElement }) {
  flush ??= document.createElement("canvas").getContext("2d")!;
  flush.drawImage(t.c, 0, 0, 1, 1, 0, 0, 1, 1);
  flush.canvas.width = 1; // let go of the tile again
}
const lost = new Set<() => void>(); // each open set of tiles' way to ask for a frame
function take(): Tile {
  const t = spare.pop();
  if (t) { t.st = 0; return t; }
  const c = document.createElement("canvas"), n: Tile = { c, g: c.getContext("2d")!, st: 0 };
  c.width = c.height = SIDE;
  // The graphics card was reset (sleep, a driver update, a laptop changing cards): the tile is empty now, whatever it held.
  c.addEventListener("contextrestored", () => { n.st = 0; lost.forEach((f) => f()); });
  return n;
}
function back(t: Tile) {
  if (t.on) { const o = t.on.t; t.on = undefined; back(o); }
  if (spare.length < KEEP) spare.push(t); else t.c.width = t.c.height = 0;
}
function give(l: Level | null) {
  if (!l) return;
  l.tiles.forEach(back);
  l.tiles.clear();
}

export class BoardTiles {
  private show: Level | null = null;
  private next: Level | null = null;
  private wide: Level | null = null;
  private wideAt: { box: Box } | null = null;
  private shot: { c: HTMLCanvasElement; g: CanvasRenderingContext2D; r: number; x: number; y: number } | null = null; // the first picture: the view in one pass, shown where its tiles are still to come
  private lastZ = 0;
  private turned = 0; // when the zoom last changed
  private drew = -1e9; // when the last frame was
  private idle = 0;
  src: Source;
  private again: () => void;
  private ask = () => this.again(); // its own, though a board's sets share `again`

  constructor(src: Source, again: () => void) { this.src = src; this.again = again; open++; lost.add(this.ask); }

  /** Forget every tile: the next frame paints them from nothing. */
  clear() { window.clearTimeout(this.idle); give(this.show); give(this.next); give(this.wide); this.show = this.next = this.wide = null; this.drop(); }
  /** Put by for a while: nothing is painted until it is drawn again. */
  rests() { window.clearTimeout(this.idle); }
  /** The board has closed. */
  free() { this.clear(); lost.delete(this.ask); if (!--open) { for (const t of spare) t.c.width = t.c.height = 0; spare.length = 0; } }

  /** The cells of level `r` that the view (device px) looks at. */
  private cells(r: number, v: View, dpr: number, W: number, H: number, ring = 0): Cells {
    const k = (v.z * dpr) / r, s = SIDE * k, ox = v.x * dpr, oy = v.y * dpr;
    return [Math.floor(-ox / s) - ring, Math.floor(-oy / s) - ring, Math.ceil((W - ox) / s) - 1 + ring, Math.ceil((H - oy) / s) - 1 + ring];
  }

  private paintTile(l: Level, i: number, j: number): Tile {
    const id = `${i},${j}`;
    let t = l.tiles.get(id);
    if (!t) l.tiles.set(id, (t = take()));
    if (t.on) { back(t.on.t); t.on = undefined; }
    this.region(l, t, i, j, 0, 0, SIDE, SIDE);
    t.st = 2;
    return t;
  }
  /** Some more of a tile that is not right yet, on a canvas of its own; true when it is whole, and in its place. */
  private more(l: Level, i: number, j: number): boolean {
    if (!this.src.inParts) { settle(this.paintTile(l, i, j)); return true; }
    const id = `${i},${j}`, r = l.r;
    let t = l.tiles.get(id);
    if (!t) l.tiles.set(id, (t = take()));
    const begin = () => {
      const o = t.on?.t ?? take();
      o.g.setTransform(1, 0, 0, 1, 0, 0);
      o.g.clearRect(0, 0, SIDE, SIDE);
      o.st = 1; // 0 again if the graphics card is reset meanwhile
      return (t.on = { t: o, paint: this.src.inParts!([(i * SIDE) / r, (j * SIDE) / r, ((i + 1) * SIDE) / r, ((j + 1) * SIDE) / r], r) });
    };
    let on = t.on ?? begin(), done: boolean | null = null;
    for (;;) {
      if (!on.t.st) on = begin();
      const { g } = on.t;
      g.save();
      g.setTransform(r, 0, 0, r, -i * SIDE, -j * SIDE);
      g.lineCap = g.lineJoin = "round";
      done = on.paint(g);
      g.restore();
      if (done !== null) break;
      on = begin(); // the board is not what it was when this was begun
    }
    settle(on.t);
    if (!done) return false;
    t.on = undefined;
    on.t.st = 2;
    l.tiles.set(id, on.t);
    back(t);
    return true;
  }
  private region(l: Level, t: Tile, i: number, j: number, x0: number, y0: number, x1: number, y1: number, added = false) {
    const { g } = t, r = l.r, whole = x0 <= 0 && y0 <= 0 && x1 >= SIDE && y1 >= SIDE;
    g.setTransform(1, 0, 0, 1, 0, 0);
    if (!added) g.clearRect(x0, y0, x1 - x0, y1 - y0);
    g.save();
    if (!whole) { g.beginPath(); g.rect(x0, y0, x1 - x0, y1 - y0); g.clip(); }
    g.setTransform(r, 0, 0, r, -i * SIDE, -j * SIDE);
    g.lineCap = g.lineJoin = "round";
    const box: Box = [(i * SIDE + x0) / r, (j * SIDE + y0) / r, (i * SIDE + x1) / r, (j * SIDE + y1) / r];
    if (added) this.src.paintAdded(g, box, r); else this.src.paint(g, box, r);
    g.restore();
  }

  /** Bring the tiles up to date with a change; those in view at once, so nothing is ever seen half changed. */
  private apply(ch: Change, seen: Cells | null) {
    for (const l of [this.show, this.next, this.wide]) {
      if (!l) continue;
      for (const [id, t] of l.tiles) {
        if (ch.all) { t.st = t.st && 1; continue; }
        if (!t.st) continue;
        const [i, j] = id.split(",").map(Number), w = SIDE / l.r, tx = i * w, ty = j * w;
        const part = (b: Box): Box | null => {
          const x0 = Math.max(0, Math.floor((b[0] - tx) * l.r) - EDGE), y0 = Math.max(0, Math.floor((b[1] - ty) * l.r) - EDGE), x1 = Math.min(SIDE, Math.ceil((b[2] - tx) * l.r) + EDGE), y1 = Math.min(SIDE, Math.ceil((b[3] - ty) * l.r) + EDGE);
          return x1 > x0 && y1 > y0 ? [x0, y0, x1, y1] : null;
        };
        const hurt = ch.dirty.map(part).filter((b): b is Box => !!b);
        const fresh = ch.added.some((b) => part(b));
        if (!hurt.length && !fresh) continue;
        const here = l === this.show && !!seen && i >= seen[0] && j >= seen[1] && i <= seen[2] && j <= seen[3];
        if (!here) { t.st = 1; continue; }
        if (t.st === 1) { this.paintTile(l, i, j); continue; }
        if (hurt.length) { // one rectangle round all of it: they are nearly always next to each other
          const b = hurt.reduce((a, c) => [Math.min(a[0], c[0]), Math.min(a[1], c[1]), Math.max(a[2], c[2]), Math.max(a[3], c[3])]);
          this.region(l, t, i, j, b[0], b[1], b[2], b[3]);
          if (fresh) for (const b1 of ch.added) { const q = part(b1); if (q && (q[0] < b[0] || q[1] < b[1] || q[2] > b[2] || q[3] > b[3])) { this.paintTile(l, i, j); break; } }
        } else this.region(l, t, i, j, 0, 0, SIDE, SIDE, true);
      }
    }
  }

  /** Paint the cells of `l` in `at` not right yet, nearest the middle first (but `first` before any), until `ms` have gone; true when all are.
   * `lead`: for what is not on show yet, how many ms the graphics card may be behind. Given all it could be handed in `ms`, it held up a later frame until it had caught up (20 to 75 ms, in a zoom). */
  private fill(l: Level, at: Cells, ms: number, first?: ((i: number, j: number) => boolean) | null, lead = Infinity): boolean {
    const need: [number, number, number][] = [], mx = (at[0] + at[2]) / 2, my = (at[1] + at[3]) / 2;
    for (let j = at[1]; j <= at[3]; j++) for (let i = at[0]; i <= at[2]; i++) if (l.tiles.get(`${i},${j}`)?.st !== 2) need.push([i, j, Math.hypot(i - mx, j - my) + (first?.(i, j) ? -1e6 : 0)]);
    need.sort((a, b) => a[2] - b[2]);
    const t0 = performance.now(), paced = lead < Infinity;
    if (paced) pace(t0, lead, !!l.since);
    let cost = part;
    if (t0 - (l.since ?? t0) > LATE) { cost = PART; busy = Math.min(busy, t0 + lead); }
    let n = 0, given = false, whole = true;
    out: for (const [i, j] of need) do {
      const now = performance.now();
      if ((n++ && now - t0 > ms) || busy - now > lead) { whole = false; break out; }
      if (paced) { busy = Math.max(busy, now) + cost; given = true; }
    } while (!this.more(l, i, j));
    if (given) setMark();
    return whole;
  }

  /** Let go of tiles well out of view, so a long pan does not keep the whole board. */
  private trim(l: Level, at: Cells) {
    const w = Math.ceil((at[2] - at[0] + 1) / 2), h = Math.ceil((at[3] - at[1] + 1) / 2); // half a view on every side
    for (const [id, t] of l.tiles) {
      const [i, j] = id.split(",").map(Number);
      if (i >= at[0] - w && i <= at[2] + w && j >= at[1] - h && j <= at[3] + h) continue;
      l.tiles.delete(id);
      back(t);
    }
  }

  private lay(ctx: CanvasRenderingContext2D, l: Level, v: View, dpr: number, at: Cells): Cells[] {
    const k = (v.z * dpr) / l.r, ox = v.x * dpr, oy = v.y * dpr, bare: Cells[] = [];
    const exact = Math.abs(k - 1) < 1e-6, X = exact ? Math.round(ox) : ox, Y = exact ? Math.round(oy) : oy;
    ctx.imageSmoothingEnabled = !exact;
    for (let j = at[1]; j <= at[3]; j++) for (let i = at[0]; i <= at[2]; i++) {
      // Edges on whole pixels: two tiles share one, with no seam and no doubled ink.
      const x0 = Math.round(i * SIDE * k + X), y0 = Math.round(j * SIDE * k + Y), x1 = Math.round((i + 1) * SIDE * k + X), y1 = Math.round((j + 1) * SIDE * k + Y);
      const t = l.tiles.get(`${i},${j}`);
      if (t?.st) ctx.drawImage(t.c, x0, y0, x1 - x0, y1 - y0); else bare.push([x0, y0, x1 - x0, y1 - y0]);
    }
    ctx.imageSmoothingEnabled = true;
    return bare;
  }

  private drop() { if (this.shot) this.shot.c.width = this.shot.c.height = 0; this.shot = null; }
  /** Paint the view whole, once: a line is drawn once where tiles draw it in each it crosses, and nothing waits for the pixels. */
  private shoot(v: View, dpr: number, W: number, H: number) {
    const r = v.z * dpr, x = Math.round(v.x * dpr), y = Math.round(v.y * dpr);
    if (!this.shot) { const c = document.createElement("canvas"); this.shot = { c, g: c.getContext("2d")!, r, x, y }; }
    const { c, g } = Object.assign(this.shot, { r, x, y });
    c.width = W; c.height = H; // empties it too
    g.setTransform(r, 0, 0, r, x, y);
    g.lineCap = g.lineJoin = "round";
    this.src.paint(g, [-x / r, -y / r, (W - x) / r, (H - y) / r], r, true);
  }

  /** Paint what a view needs for up to `ms`, showing none of it; true when all of it is there. */
  prepare(v: View, dpr: number, W: number, H: number, ms: number): boolean {
    const r = v.z * dpr;
    if (this.show?.r !== r) { give(this.show); this.show = { r, tiles: new Map() }; }
    return this.fill(this.show, this.cells(r, v, dpr, W, H), ms);
  }

  /** One frame: `ctx` is the whole board's canvas (W by H device px), its transform left as the identity. `end`: the view a glide is on its way to. */
  draw(ctx: CanvasRenderingContext2D, v: View, dpr: number, W: number, H: number, ch: Change | null, end: View = v) {
    if (!W || !H) return;
    window.clearTimeout(this.idle); // what the last view wanted in the quiet: left to run, it went through 138,000 cells a time once a 4K board had been zoomed far in from far out
    const r = v.z * dpr, gliding = end.z !== v.z, now = performance.now();
    if (this.lastZ !== v.z) { this.lastZ = v.z; this.turned = now; }
    const still = now - this.turned > REST; // between two moves of a pinch there are frames where nothing moved: those are not the end of it
    const gap = now - this.drew; this.drew = now;
    const near = (a: number) => Math.abs(a / r - 1) < 1e-6, drift = (a: number) => Math.max(a / r, r / a);
    if (ch) this.apply(ch, this.show && this.cells(this.show.r, v, dpr, W, H));
    let more = false, shoot = !!ch && !!this.shot; // the first picture never outlives a change
    if (!this.show || drift(this.show.r) > JUMP) { give(this.show); this.show = { r, tiles: new Map() }; shoot = true; }
    if (near(this.show.r)) {
      if (this.next) { give(this.next); this.next = null; }
      const at = this.cells(this.show.r, v, dpr, W, H);
      const s = this.shot, X = Math.round(v.x * dpr), Y = Math.round(v.y * dpr);
      const past = (i: number, at: number, was: number, size: number) => Math.max(0, i * SIDE + at) + was - at < 0 || Math.min(size, (i + 1) * SIDE + at) + was - at > size; // in view, and not on the first picture
      more = shoot || !this.fill(this.show, at, 2, s ? (i, j) => past(i, X, s.x, W) || past(j, Y, s.y, H) : undefined);
      if (!more) this.trim(this.show, at);
    } else {
      const aim = end.z * dpr; // a glide's sharp set is painted for where it will stop, so it is ready when it gets there
      if (this.next && (gliding ? Math.abs(this.next.r / aim - 1) > 1e-6 : drift(this.next.r) > STEP)) { give(this.next); this.next = null; }
      if (!this.next && (still || gliding || drift(this.show.r) > STEP)) this.next = { r: aim, tiles: new Map(), since: now };
      const ms = still ? 2.5 : 1.5, lead = gap < 40 ? Math.max(ms, gap * 0.6) : ms; // more of it a frame where there are fewer
      if (this.next && (!gliding || this.fill(this.next, this.cells(aim, end, dpr, W, H), ms, null, lead)) && (!gliding || drift(aim) < STEP) && this.fill(this.next, this.cells(this.next.r, v, dpr, W, H), ms, null, lead)) { // all of it at once: no patchwork of sharp and soft
        give(this.show);
        this.show = this.next;
        this.show.since = undefined;
        this.next = null;
      }
      more = !near(this.show.r);
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    const bare = this.lay(ctx, this.show, v, dpr, this.cells(this.show.r, v, dpr, W, H));
    if (!bare.length) this.drop();
    else if (this.shot || shoot) {
      if (shoot) this.shoot(v, dpr, W, H);
      const s = this.shot!, k = r / s.r, X = Math.round(v.x * dpr - s.x * k), Y = Math.round(v.y * dpr - s.y * k);
      ctx.save();
      ctx.beginPath();
      for (const b of bare) ctx.rect(b[0], b[1], b[2], b[3]);
      ctx.clip();
      ctx.drawImage(s.c, X, Y, Math.round(W * k), Math.round(H * k));
      ctx.restore();
    } else if (this.wide && drift(this.wide.r) < 16) {
      ctx.save();
      ctx.beginPath();
      for (const b of bare) ctx.rect(b[0], b[1], b[2], b[3]);
      ctx.clip();
      this.lay(ctx, this.wide, v, dpr, this.cells(this.wide.r, v, dpr, W, H));
      ctx.restore();
    }
    if (more) this.again(); else this.rest(v, dpr, W, H);
  }

  /** In the quiet after a frame: the tiles just out of view, then the far set. Nothing to show for it, so no frame is asked for. */
  private rest(v: View, dpr: number, W: number, H: number) {
    const go = () => {
      const s = this.show;
      if (!s) return;
      if (gl === undefined) gl = /Chrome\//.test(navigator.userAgent) ? Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("webgl2", { antialias: false, depth: false, failIfMajorPerformanceCaveat: true }) : null; // made here, for it takes a few ms
      const x0 = -v.x / v.z, y0 = -v.y / v.z, w = W / dpr / v.z, h = H / dpr / v.z;
      let done = this.fill(s, this.cells(s.r, v, dpr, W, H, 1), 3, null, 3) && this.src.ready?.([x0 - w, y0 - h, x0 + 2 * w, y0 + 2 * h], 3) !== false;
      if (done) {
        const b = this.wideAt?.box;
        const fits = this.wide && drifted(this.wide.r * WIDE, v.z * dpr) < 1.5 && b && x0 - w / 2 >= b[0] && y0 - h / 2 >= b[1] && x0 + w * 1.5 <= b[2] && y0 + h * 1.5 <= b[3];
        if (!fits) { give(this.wide); this.wide = { r: (v.z * dpr) / WIDE, tiles: new Map() }; this.wideAt = { box: [x0 - w, y0 - h, x0 + 2 * w, y0 + 2 * h] }; }
        const q = this.wideAt!.box, c = SIDE / this.wide!.r;
        done = this.fill(this.wide!, [Math.floor(q[0] / c), Math.floor(q[1] / c), Math.ceil(q[2] / c) - 1, Math.ceil(q[3] / c) - 1], 3, null, 3);
      }
      if (!done) this.idle = window.setTimeout(go, 12);
      else for (const t of spare.splice(QUIET)) t.c.width = t.c.height = 0;
    };
    this.idle = window.setTimeout(go, 120);
  }
}
const drifted = (a: number, b: number) => Math.max(a / b, b / a);
