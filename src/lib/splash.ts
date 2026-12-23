// The start-up animations: each a pure function of time, so it plays the same at 60 and 240 Hz. They all build the window
// icon's M their own way and end on the same mark, which fades as the app comes up under it. No imports: this also runs in
// a worker (splashWorker.ts), where nothing the app does while it loads can hold up a frame.

/** The setting (ThemePrefs.startupAnimation) with its names; theme.rs has the same list. */
export const STARTUP_ANIMATIONS = [
  ["none", "None", "Straight to the app"],
  ["still", "Still", "Just the M, then the app"],
  ["swarm", "Swarm", "Dots fly in and melt together"],
  ["meet", "Meet", "Two strokes meet in the middle"],
  ["unfold", "Unfold", "A folded strip opens out"],
  ["tiles", "Tiles", "Laid in small tiles"],
] as const;
export type StartupAnimation = (typeof STARTUP_ANIMATIONS)[number][0];
export type Played = Exclude<StartupAnimation, "none">;
export const startupAnimation = (v: unknown): StartupAnimation => STARTUP_ANIMATIONS.find(([k]) => k === v)?.[0] ?? "still";

type C = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;
type RGB = number[];
type P = [number, number];
export type Colours = { accent: RGB; bg: RGB; light: boolean };

const clamp = (x: number, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const seg = (t: number, a: number, b: number) => clamp((t - a) / (b - a));
const out3 = (x: number) => 1 - (1 - x) ** 3;
const inOut = (x: number) => (x < 0.5 ? 4 * x ** 3 : 1 - (-2 * x + 2) ** 3 / 2);
const mix = (a: RGB, b: RGB, k: number) => a.map((v, i) => v + (b[i] - v) * k);
const rgb = (a: RGB, o = 1) => `rgba(${a.map((v) => Math.round(v)).join(",")},${o})`;
/** A settle with one small overshoot, for things that swing. */
const swing = (x: number) => (x >= 1 ? 1 : 1 - Math.exp(-6.2 * x) * Math.cos(7.2 * x) * (1 - x ** 6));

/** Any CSS colour as red, green and blue; the canvas reads it, as only a page can ask for its computed style. */
export function rgbOf(c: C, css: string, fallback: string): RGB {
  c.fillStyle = fallback;
  c.fillStyle = css;
  const s = String(c.fillStyle);
  const n = s[0] === "#" ? [1, 3, 5].map((i) => parseInt(s.slice(i, i + 2), 16)) : (/^rgba?\(/.test(s) ? s.match(/[\d.]+/g)! : []).slice(0, 3).map(Number);
  return n.length === 3 ? n : rgbOf(c, fallback, fallback);
}

// The window icon, in its own 512 units: two strokes, 70 wide, that meet in the middle.
const L: P[] = [[126, 372], [126, 150], [256, 310]];
const R: P[] = [[386, 372], [386, 150], [256, 310]];
const WIDE = 70, MID: P = [256, 261];

/** The paler stroke that lies over the accent, and how solid it is. */
const tones = ({ accent, light }: Colours) =>
  light ? { second: mix(accent, [20, 30, 50], 0.25), alpha: 0.5 } : { second: mix(accent, [255, 255, 255], 0.72), alpha: 0.62 };

/** How many px across the icon is in a window this size. */
export const sizeFor = (W: number, H: number) => clamp(Math.min(W, H) * 0.3, 120, 520);
/** Put the icon's units in the middle of the window, `size` px across. */
function place(c: C, W: number, H: number, size: number) {
  const k = size / 512;
  c.translate(W / 2, H / 2); c.scale(k, k); c.translate(-MID[0], -MID[1]);
}

/** The first `k` (0 to 1) of a stroke, measured along its length. */
function stroke(c: C, pts: P[], k: number, style: string) {
  if (k <= 0) return;
  const len = pts.slice(1).map((p, i) => Math.hypot(p[0] - pts[i][0], p[1] - pts[i][1]));
  let left = k * len.reduce((a, b) => a + b, 0);
  c.beginPath(); c.moveTo(...pts[0]);
  for (let i = 0; i < len.length && left > 0; i++) {
    const f = Math.min(1, left / len[i]);
    c.lineTo(pts[i][0] + (pts[i + 1][0] - pts[i][0]) * f, pts[i][1] + (pts[i + 1][1] - pts[i][1]) * f);
    left -= len[i];
  }
  c.lineWidth = WIDE; c.lineCap = c.lineJoin = "round"; c.strokeStyle = style; c.stroke();
}
/** The mark, with the first `k` of both strokes. The paler one lies on the theme's background, so over a gradient or the
 *  desktop it is the same colour as in the animations that lead up to it, and nothing jumps. */
function mark(c: C, col: Colours, k = 1) {
  const { second, alpha } = tones(col);
  stroke(c, R, k, rgb(col.bg));
  stroke(c, L, k, rgb(col.accent));
  stroke(c, R, k, rgb(second, alpha));
}

/** Points spread evenly over the mark, each knowing which stroke it is on. Made when first asked for: only Swarm has them. */
type Dot = { x: number; y: number; side: number; a: number; b: number; c: number };
let made: Dot[] | undefined;
function dots(): Dot[] {
  if (made) return made;
  made = [];
  const step = 9.2, half = WIDE / 2;
  const near = (x: number, y: number, pts: P[]) => {
    let d = 1e9;
    for (let i = 1; i < pts.length; i++) {
      const [x1, y1] = pts[i - 1], [x2, y2] = pts[i], dx = x2 - x1, dy = y2 - y1;
      const f = clamp(((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy));
      d = Math.min(d, Math.hypot(x - x1 - f * dx, y - y1 - f * dy));
    }
    return d;
  };
  let r = 7; const rnd = () => (r = (r * 16807) % 2147483647) / 2147483647;
  for (let y = 100, row = 0; y < 420; y += step * 0.866, row++)
    for (let x = 80 + (row % 2) * step / 2; x < 432; x += step) {
      const l = near(x, y, L) <= half - 2, rr = near(x, y, R) <= half - 2;
      if (l || rr) made.push({ x, y, side: l && rr ? 2 : l ? 0 : 1, a: rnd(), b: rnd(), c: rnd() });
    }
  return made;
}

/** How long the mark takes to fade, and the app to come up. */
export const LEAVE = 0.26;
/** `at`: when the finished mark starts to leave (it waits there for an app that isn't ready). `draw`: a frame before that, with
 *  the icon's units in place; Swarm crosses the whole window, so it places its own. */
type Animation = { at: number; whole?: true; draw: (c: C, t: number, col: Colours, W: number, H: number) => void };

export const ANIMATIONS: Record<Played, Animation> = {
  /** Nothing moves. Where the page was already there to be seen, the mark comes up in the first 0.12 s. */
  still: {
    at: 0.44,
    draw(c, t, col) { c.globalAlpha = seg(t, 0, 0.12); mark(c, col); },
  },

  meet: {
    at: 0.68,
    draw(c, t, col) {
      mark(c, col, inOut(seg(t, 0, 0.46)));
      // Where they meet, the overlap answers once: it swells a little and settles. Solid colour, no light around it.
      const hit = seg(t, 0.42, 0.66);
      if (hit <= 0 || hit >= 1) return;
      const s = Math.sin(hit * Math.PI);
      c.beginPath(); c.arc(256, 310, WIDE / 2 * (1 + 0.16 * s), 0, 7);
      c.fillStyle = rgb(mix(col.accent, col.light ? [20, 40, 90] : [255, 255, 255], 0.42), s); c.fill();
    },
  },

  unfold: {
    at: 0.96,
    draw(c, t, col) {
      const { accent, bg } = col, { second, alpha } = tones(col), flat = seg(t, 0.8, 0.92);
      if (flat >= 1) return mark(c, col);
      const legs: P[] = [[126, 372], [126, 150], [256, 310], [386, 150], [386, 372]];
      const len = legs.slice(1).map((p, i) => Math.hypot(p[0] - legs[i][0], p[1] - legs[i][1]));
      const ang = legs.slice(1).map((p, i) => Math.atan2(p[1] - legs[i][1], p[0] - legs[i][0]));
      const rise = out3(seg(t, 0, 0.26));
      let x = 126, y = 372, base = ang[0];
      const parts: number[][] = [];
      for (let i = 0; i < 4; i++) {
        // Folded, a leg lies back along the one before it; it swings out from there, each a beat after the last.
        const open = i === 0 ? 1 : swing(seg(t, 0.08 + i * 0.1, 0.62 + i * 0.1));
        if (i > 0) { const turn = ang[i] - ang[i - 1], folded = Math.PI * Math.sign(turn); base += folded + (turn - folded) * open; }
        const nx = x + Math.cos(base) * len[i] * rise, ny = y + Math.sin(base) * len[i] * rise;
        parts.push([x, y, nx, ny, open]); x = nx; y = ny;
      }
      // Keep the whole thing centred while it opens.
      const xs = parts.flatMap((p) => [p[0], p[2]]);
      c.translate(256 - (Math.min(...xs) + Math.max(...xs)) / 2, 0);
      // Each face takes its own shade, darker while it is edge-on and turning.
      const pale = mix(bg, second, alpha), shade = [accent, mix(accent, bg, 0.22), mix(pale, bg, 0.16), pale];
      for (const i of [3, 2, 1, 0]) {
        const [x1, y1, x2, y2, open] = parts[i];
        c.beginPath(); c.moveTo(x1, y1); c.lineTo(x2, y2);
        c.lineWidth = WIDE; c.lineCap = "round"; c.strokeStyle = rgb(mix(shade[i], bg, 0.3 * (1 - clamp(open)))); c.stroke();
      }
      // Laid flat, the faces lose their shading and it is the plain mark.
      if (flat > 0) { c.globalAlpha = flat; mark(c, col); }
    },
  },

  tiles: {
    at: 0.8,
    draw(c, t, col) {
      if (t >= 0.72) return mark(c, col);
      const cell = WIDE / 3;
      c.beginPath();
      for (let y = 115 + cell / 2; y < 410; y += cell) for (let x = 91 + cell / 2; x < 422; x += cell) {
        // Both feet start; the middle, where the strokes meet, is last.
        const when = 0.36 * clamp((372 - y + 1.6 * (130 - Math.abs(x - 256))) / 380);
        const k = out3(seg(t, when, when + 0.32)), s = (cell + 0.8) * k;
        if (k > 0) c.roundRect(x - s / 2, y - s / 2, s, s, cell * 0.3 * (1 - k));
      }
      c.fillStyle = rgb(col.accent); c.fill(); // the accent, as it shows at the mark's soft edge
      // The tiles only uncover the mark: its colours and its rounded edge are the real ones from the first tile.
      c.globalCompositeOperation = "destination-in"; c.beginPath();
      for (const pts of [L, R]) { c.moveTo(...pts[0]); c.lineTo(...pts[1]); c.lineTo(...pts[2]); }
      c.lineWidth = WIDE; c.lineCap = c.lineJoin = "round"; c.strokeStyle = "#000"; c.stroke();
      c.globalCompositeOperation = "source-atop";
      mark(c, col);
    },
  },

  swarm: {
    at: 1.04, whole: true,
    draw(c, t, col, W, H) {
      const solid = seg(t, 0.78, 0.94), size = sizeFor(W, H), k = size / 512;
      if (solid < 1) {
        const { second, alpha } = tones(col), far = Math.max(W, H) * 0.62;
        const shade = [col.accent, mix(col.bg, second, alpha), mix(col.accent, second, alpha)];
        for (let g = 0; g < 3; g++) {
          c.fillStyle = rgb(shade[g]); c.beginPath();
          for (const p of dots()) {
            if (p.side !== g) continue;
            const right = g === 2 ? p.a >= 0.5 : g === 1, side = right ? 1 : -1;
            // Each group sweeps round from its own side.
            const e = out3(seg(t, p.b * 0.2, 0.52 + p.b * 0.2)), back = 1 - e;
            const turn = side * back * 2.1 + (right ? 0 : Math.PI), r = far * back * (0.55 + 0.6 * p.a);
            const x = W / 2 + (p.x - MID[0]) * k + Math.cos(turn) * r, y = H / 2 + (p.y - MID[1]) * k + Math.sin(turn) * r * 0.62 + side * back * 40 * (p.c - 0.5);
            // Home, they swell until they touch and run together; the smooth mark comes up over them as they do.
            const melt = inOut(seg(t, 0.56 + p.c * 0.06, 0.8 + p.c * 0.06));
            const dot = Math.max(0.9, 4.1 * k) * (0.35 + 0.65 * e) + 1.5 * k * melt * (1 - solid);
            if (x < -9 || y < -9 || x > W + 9 || y > H + 9) continue;
            c.moveTo(x + dot, y); c.arc(x, y, dot, 0, 6.2832);
          }
          c.fill();
        }
      }
      if (solid > 0) { c.globalAlpha = solid; place(c, W, H, size); mark(c, col); }
    },
  },
};

export const lengthOf = (name: Played) => ANIMATIONS[name].at + LEAVE;
/** How much of the app shows at `t`; styles.css has the same curve for the real one (html[data-splash="out"]). */
export const appOpacity = (name: Played, t: number) => out3(seg(t, ANIMATIONS[name].at, lengthOf(name)));

/** One frame at `t` seconds, for a window of W by H, in CSS px. `calm` (reduced motion) leaves out the last small growth. */
export function drawSplash(c: C, name: Played, t: number, W: number, H: number, col: Colours, calm = false) {
  const { at, whole, draw } = ANIMATIONS[name];
  c.save();
  if (t < at) {
    if (!whole) place(c, W, H, sizeFor(W, H));
    draw(c, t, col, W, H);
  } else {
    const k = out3(seg(t, at, at + LEAVE));
    c.globalAlpha = 1 - k;
    place(c, W, H, sizeFor(W, H) * (1 + (calm ? 0 : 0.05 * k)));
    mark(c, col);
  }
  c.restore();
}

/** The canvas's size in CSS px: Swarm needs the window, the others only the icon's square (they fill 0.8 of it at most). */
export function boxFor(name: Played, W: number, H: number): P {
  const box = Math.ceil(sizeFor(W, H));
  return ANIMATIONS[name].whole ? [W, H] : [Math.min(W, box), Math.min(H, box)];
}

export type Play = { name: Played; from: number; W: number; H: number; dpr: number; accent: string; bg: string; light: boolean; calm: boolean };
/** Plays on `canvas`: its first frame at once (`drawn` is called when that is up), the rest from `go`, and the end from `leave`. */
export function playSplash(canvas: HTMLCanvasElement | OffscreenCanvas, o: Play, drawn: () => void) {
  const { at } = ANIMATIONS[o.name], [w, h] = boxFor(o.name, o.W, o.H);
  canvas.width = Math.round(w * o.dpr); canvas.height = Math.round(h * o.dpr);
  const c = canvas.getContext("2d") as C, col: Colours = { accent: rgbOf(c, o.accent, "#4f9cf9"), bg: rgbOf(c, o.bg, "#0b0d10"), light: o.light };
  let going = false, leaving = false, start = 0, left = 0, last = -1, frames = 0, told = false;
  const draw = (t: number) => {
    if (t === last) return;
    last = t;
    c.setTransform(o.dpr, 0, 0, o.dpr, 0, 0); c.clearRect(0, 0, w, h);
    c.translate((w - o.W) / 2, (h - o.H) / 2);
    drawSplash(c, o.name, t, o.W, o.H, col, o.calm);
  };
  const out = () => { if (!told) { told = true; drawn(); } };
  const frame = (now: number) => {
    if (going) start ||= now;
    if (leaving) left ||= now;
    const t = left ? at + (now - left) / 1000 : start ? Math.min(at, o.from + (now - start) / 1000) : o.from;
    draw(t);
    if (++frames === 2) out(); // the one after the first: that one is out
    if (t < at + LEAVE) requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
  // A window nobody sees yet may get no frames at all: then the clock says so, or it would stay unseen.
  setTimeout(() => { if (frames < 2) { draw(o.from); out(); } }, 150);
  return { go: () => { going = true; }, leave: () => { leaving = true; } };
}
