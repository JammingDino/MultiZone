import type { Box } from "@/lib/board";
import { after, bandsOf, boxBy, rimBox, rimOf, undoing, STAY, type Band, type Mat } from "@/lib/boardHeld";
import type { BoardItem } from "@/lib/types";
import { settle } from "./tiles";

interface Sheet { c: HTMLCanvasElement; g: CanvasRenderingContext2D; /** from where the items set out to its pixels */ t: Mat; /** all of the band's ink is on it */ all: boolean }
interface Job { band: number; far: boolean; s: Sheet; l: number[]; k: number; view: Mat; scale: number; to: ((it: BoardItem) => BoardItem) | null }
/** How a frame stands: the board to device px, px a unit, the canvas, and how far the items have come. */
export interface Stand { view: Mat; scale: number; W: number; H: number; m: Mat; to: ((it: BoardItem) => BoardItem) | null }

const CHUNK = 8; // lines between two looks at the clock
const FAR = 2048; // px: the picture of all of it, for what a turn or a smaller size brings into view
const straight = (m: Mat) => Math.abs(m[0] - 1) < 1e-6 && Math.abs(m[3] - 1) < 1e-6 && Math.abs(m[1]) < 1e-6 && Math.abs(m[2]) < 1e-6;

/**
 * Much ink turned, resized or moved at once: pictures of it that go along with the hand (tens of thousands of points cost
 * one drawImage), each painted again as it should look by now, a little a frame, and shown when whole. So a picture is
 * never far from what it shows: lines have their right width and are sharp a moment later, with no long frame anywhere.
 * What is not ink is the caller's, drawn afresh in each frame between the pictures (`bands`).
 */
export class Lift {
  private bandList: Band[] | null = null;
  private rim: [number, number, number][] | null = null;
  private near: (Sheet | null)[] = [];
  private far: (Sheet | null)[] = [];
  private job: Job | null = null;
  private spare: Sheet[] = [];
  from: BoardItem[];
  /** everything that goes along */ readonly ids: Set<number>;
  /** of those, what was chosen */ readonly chosen: Set<number>;
  private paint: (g: CanvasRenderingContext2D, items: BoardItem[], scale: number, quick: boolean) => void;
  private box: (it: BoardItem) => Box;
  private again: () => void;
  constructor(from: BoardItem[], chosen: Set<number>, ids: Set<number>, paint: Lift["paint"], box: Lift["box"], again: () => void) { this.from = from; this.chosen = chosen; this.ids = ids; this.paint = paint; this.box = box; this.again = again; }

  get bands() { return (this.bandList ??= bandsOf(this.from, this.ids, this.box)); }
  holds(from: BoardItem[], chosen: Set<number>) { if (from !== this.from || chosen.size !== this.chosen.size) return false; for (const i of chosen) if (!this.chosen.has(i)) return false; return true; }
  /** The box round the chosen ink, once it has gone by `m`. */
  inkBox(m: Mat): Box | null { this.rim ??= rimOf(this.from, [...this.chosen].filter((i) => this.from[i]!.t === "stroke")); return this.rim.length ? rimBox(this.rim, m) : null; }
  /** The items have landed where `m` took them: `from` is the list with them there. */
  settled(m: Mat, from: BoardItem[]) {
    const back = undoing(m);
    for (const s of [...this.near, ...this.far]) if (s) s.t = after(s.t, back);
    if (this.job) { this.spare.push(this.job.s); this.job = null; }
    this.from = from;
    this.rim = null;
  }
  free() { for (const s of [...this.near, ...this.far, ...this.spare, this.job?.s]) if (s) s.c.width = s.c.height = 0; this.near = []; this.far = []; this.spare = []; this.job = null; }

  private sheet(w: number, h: number): Sheet {
    const had = this.spare.findIndex((s) => s.c.width === w && s.c.height === h);
    if (had >= 0) { const s = this.spare.splice(had, 1)[0]!; s.g.setTransform(1, 0, 0, 1, 0, 0); s.g.clearRect(0, 0, w, h); return s; }
    const c = document.createElement("canvas"), s: Sheet = { c, g: c.getContext("2d")!, t: STAY, all: false };
    c.width = w; c.height = h;
    c.addEventListener("contextrestored", () => { for (const l of [this.near, this.far]) l.forEach((x, i) => { if (x === s) l[i] = null; }); if (this.job?.s === s) this.job = null; this.again(); }); // the graphics card was reset: it is empty
    return s;
  }
  private begin(band: number, far: boolean, st: Stand): Job {
    const l = this.bands[band]!.ink;
    if (far) { // as they set out, all of it: soft, and only until the next sharp one
      const b = l.map((i) => this.box(this.from[i]!)).reduce((x, y) => [Math.min(x[0], y[0]), Math.min(x[1], y[1]), Math.max(x[2], y[2]), Math.max(x[3], y[3])] as Box), w = b[2] - b[0] + 2, h = b[3] - b[1] + 2, k = Math.min(st.scale, FAR / w, FAR / h);
      const s = this.sheet(Math.ceil(w * k), Math.ceil(h * k)), view: Mat = [k, 0, 0, k, (1 - b[0]) * k, (1 - b[1]) * k];
      return { band, far, s: Object.assign(s, { t: view, all: true }), l, k: 0, view, scale: k, to: null };
    }
    const s = this.sheet(st.W, st.H), t = after(st.view, st.m); let all = true;
    const seen = l.filter((i) => { const b = boxBy(t, this.box(this.from[i]!)), on = b[0] <= st.W && b[2] >= 0 && b[1] <= st.H && b[3] >= 0; if (b[0] < 0 || b[1] < 0 || b[2] > st.W || b[3] > st.H) all = false; return on; });
    return { band, far, s: Object.assign(s, { t, all }), l: seen, k: 0, view: st.view, scale: st.scale, to: st.to };
  }
  /** What is to be painted next: a picture there is none of yet, then one that shows where things were. */
  private wants(st: Stand): [number, boolean] | null {
    const t = after(st.view, st.m), n = this.bands.length;
    for (let i = 0; i < n; i++) if (this.bands[i]!.ink.length && !this.near[i]) return [i, false];
    for (let i = 0; i < n; i++) if (this.near[i] && !this.near[i]!.all && !this.far[i]) return [i, true];
    for (let i = 0; i < n; i++) {
      const s = this.near[i];
      if (!s) continue;
      const r = after(t, undoing(s.t));
      if (!straight(r) || s.c.width !== st.W || s.c.height !== st.H || (!s.all && Math.hypot(r[4], r[5]) > 0.75)) return [i, false];
    }
    return null;
  }
  /** Paint for up to `ms`; true when every picture is as it should be. `quick`: lines with no outline yet the quick way. */
  work(st: Stand, ms: number, quick = false): boolean {
    const t0 = performance.now();
    while (true) {
      if (!this.job) { const w = this.wants(st); if (!w) return true; this.job = this.begin(...w, st); }
      const j = this.job, g = j.s.g, some = j.l.slice(j.k, j.k + CHUNK).map((i) => (j.to ? j.to(this.from[i]!) : this.from[i]!));
      j.k += CHUNK;
      g.setTransform(...j.view);
      g.lineCap = g.lineJoin = "round";
      this.paint(g, some, j.scale, quick);
      settle(j.s);
      if (j.k >= j.l.length) {
        const l = j.far ? this.far : this.near, was = l[j.band];
        l[j.band] = j.s;
        if (was && was.c.width === st.W && was.c.height === st.H && !this.spare.length) this.spare.push(was); else if (was) was.c.width = was.c.height = 0;
        this.job = null;
      }
      if (performance.now() - t0 > ms) return false;
    }
  }
  /** Whether the pictures still pass for what they show: within a tenth of their size, and stretched one way no more than 3%. */
  close(st: Stand): boolean {
    const t = after(st.view, st.m);
    return this.near.every((s) => { if (!s) return true; const r = after(t, undoing(s.t)), x = Math.hypot(r[0], r[1]), y = Math.hypot(r[2], r[3]); return Math.abs(x / y - 1) < 0.03 && Math.abs(x * y - 1) < 0.2; });
  }
  /** Whether there is something to show for every band. */
  get ready() { return this.bands.every((b, i) => !b.ink.length || this.near[i]); }

  /** Lay band `i`'s picture down where its ink is now; the context is left at the identity. */
  lay(ctx: CanvasRenderingContext2D, i: number, st: Stand) {
    const n = this.near[i], f = this.far[i], t = after(st.view, st.m);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    if (!n) return;
    const r = after(t, undoing(n.t)), flat = straight(r);
    if (flat) { r[0] = r[3] = 1; r[1] = r[2] = 0; r[4] = Math.round(r[4]); r[5] = Math.round(r[5]); }
    if (f && !n.all) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, st.W, st.H);
      for (const [k, [x, y]] of [[0, 0], [n.c.width, 0], [n.c.width, n.c.height], [0, n.c.height]].entries()) { const X = r[0] * x + r[2] * y + r[4], Y = r[1] * x + r[3] * y + r[5]; if (k) ctx.lineTo(X, Y); else ctx.moveTo(X, Y); }
      ctx.closePath();
      ctx.clip("evenodd");
      ctx.setTransform(...after(t, undoing(f.t)));
      ctx.drawImage(f.c, 0, 0);
      ctx.restore();
    }
    ctx.imageSmoothingEnabled = !flat;
    ctx.setTransform(...r);
    ctx.drawImage(n.c, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }
}
