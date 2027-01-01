import { cut, startsRtl } from "@/lib/scripts";
import { MARKER_O } from "@/lib/boardStyle";
import { holdBack, mayAsk, mayLoad, onPictureRules, webSite } from "@/lib/webPictures";
import { bounds, shiftOf, PX, measured, noteWords, wrapText, type Measured, inlineTex, angleDeg, connectorPath, isWire, junctions, dimGeometry, dimLeader, fmtLen, labelPoint, rulerGeometry, tickStep, toBoard, widthAt, type Box, type Units, type View } from "@/lib/board";
import { calcLines, type CalcLine } from "@/lib/calc";
import { strokeOutline, strokeQuick, type PathSink } from "./strokePath";
import { labelAt, placed as placedParts } from "@/lib/symbols";
import { CURVES, GRAPH_PAD, niceTicks, sampleGraph, surface3 } from "@/lib/graph";
import { PAPER_STEP, isLight, relaxPx, settle } from "@/lib/ink";
import { CARD_RADIUS, stateOfWord } from "@/lib/gridCards";
import { LOOK_RADIUS, gridTone, lookColours, worn, wornLook } from "@/lib/gridTheme";
import type { BoardAngle, BoardChat, BoardGoal, BoardDim, BoardGraph, BoardItem, BoardNote, BoardPaper, BoardRuler, BoardShape, BoardStroke, BoardSymbol, BoardText } from "@/lib/types";

/** The original's five line styles (render.js dashFor), scaled by the line's weight. */
export function dashFor(dash: number | undefined, w: number): number[] {
  const s = Math.max(w || 2, 1.5);
  return dash === 1 ? [s * 3, s * 2.2] : dash === 2 ? [0.1, s * 2.2] : dash === 3 ? [s * 7, s * 2.6, 0.1, s * 2.6] : dash === 4 ? [s * 1.6, s * 2.2] : [];
}

/** The board's paper colour, for a "paper" fill (the original's node fill, which follows the board's paper); set by whoever paints. */
export const paperFill = { c: "" };
const fillOf = (f: string, ink: string) => (f === "ink" ? ink : f === "paper" ? paperFill.c || (isLight(ink) ? "#1f2023" : "#ffffff") : f);

function paintShape(ctx: CanvasRenderingContext2D, s: BoardShape, ink: string) {
  const heads: [string, number, number, number, number][] = [];
  ctx.strokeStyle = s.c === "ink" ? ink : s.c;
  ctx.lineWidth = s.w;
  ctx.lineCap = ctx.lineJoin = "round";
  ctx.setLineDash(dashFor(s.dash, s.w));
  ctx.beginPath();
  const [x0, y0, x1, y1] = [Math.min(s.x1, s.x2), Math.min(s.y1, s.y2), Math.max(s.x1, s.x2), Math.max(s.y1, s.y2)];
  const R = detail.scale, path = s.k === "line" || s.k === "arrow" ? connectorPath(s) : null, solid = ctx.globalAlpha;
  // Upright and level lines fill whole screen pixels: straddling two, a thin one is grey and soft on a screen at 100%.
  const even = !s.rot && s.w * R < 8 && (path ? path.every((v, i) => i < 2 || Math.abs(v - path[i - 2]) * R < 0.5 || Math.abs(path[i ^ 1] - path[(i ^ 1) - 2]) * R < 0.5) : s.k === "rect");
  const px = even ? Math.max(1, Math.round(s.w * R)) : 0, to = (v: number) => (px ? (Math.round(v * R - px / 2) + px / 2) / R : v);
  if (px) ctx.lineWidth = px / R;
  if (s.k === "rect") { const [a, b, w, h] = [to(x0), to(y0), to(x1) - to(x0), to(y1) - to(y0)]; if (s.rr) ctx.roundRect(a, b, w, h, Math.min(s.rr, w / 2, h / 2)); else ctx.rect(a, b, w, h); }
  else if (s.k === "ellipse") ctx.ellipse((x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2, (y1 - y0) / 2, 0, 0, 2 * Math.PI);
  else if (s.k === "diamond") {
    const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
    ctx.moveTo(cx, y0); ctx.lineTo(x1, cy); ctx.lineTo(cx, y1); ctx.lineTo(x0, cy); ctx.closePath();
  } else if (s.k === "poly") { // regular, point up, fitted to the box
    const [cx, cy, n] = [(x0 + x1) / 2, (y0 + y1) / 2, Math.min(12, Math.max(3, Math.round(s.n ?? 6)))];
    for (let i = 0; i < n; i++) { const a = -Math.PI / 2 + (2 * Math.PI * i) / n, x = cx + Math.cos(a) * (x1 - x0) / 2, y = cy + Math.sin(a) * (y1 - y0) / 2; if (i) ctx.lineTo(x, y); else ctx.moveTo(x, y); }
    ctx.closePath();
  } else {
    const p = path!;
    ctx.moveTo(to(p[0]), to(p[1]));
    for (let i = 2; i < p.length; i += 2) ctx.lineTo(to(p[i]), to(p[i + 1]));
    const h = Math.min(Math.hypot(s.x2 - s.x1, s.y2 - s.y1) * 0.3 * Math.max(1, s.hz ?? 1), (12 + s.w * 3) * (s.hz ?? 1)), [px, py, qx, qy] = p.slice(-4), [ax, ay, bx, by] = p.slice(0, 4);
    heads.push([s.he ?? (s.k === "arrow" ? "open" : "none"), qx, qy, Math.atan2(qy - py, qx - px), h], [s.hs ?? "none", ax, ay, Math.atan2(ay - by, ax - bx), h]);
  }
  if (s.f && s.k !== "line" && s.k !== "arrow") { ctx.fillStyle = fillOf(s.f, ink); ctx.fill(); }
  if (px) ctx.globalAlpha = solid * Math.min(1, Math.max(0.35, s.w * R)); // under a pixel it fades, not thins
  ctx.stroke();
  ctx.globalAlpha = solid;
  if (px) ctx.lineWidth = s.w;
  ctx.setLineDash([]);
  for (const [kind, x, y, a, h] of heads) { // the heads, each its own path so a filled one does not fill the line
    if (kind === "none") continue;
    ctx.beginPath();
    if (kind === "dot") { ctx.arc(x, y, h * 0.3, 0, 2 * Math.PI); ctx.fillStyle = ctx.strokeStyle; ctx.fill(); continue; }
    if (kind === "closed") { ctx.moveTo(x, y); ctx.lineTo(x - h * Math.cos(a - 0.45), y - h * Math.sin(a - 0.45)); ctx.lineTo(x - h * Math.cos(a + 0.45), y - h * Math.sin(a + 0.45)); ctx.closePath(); ctx.fillStyle = ctx.strokeStyle; ctx.fill(); continue; }
    for (const d of [-0.5, 0.5]) { ctx.moveTo(x, y); ctx.lineTo(x - h * Math.cos(a + d), y - h * Math.sin(a + d)); }
    ctx.stroke();
  }
  if (s.hatch && s.k !== "line" && s.k !== "arrow") { // diagonal hatching, clipped to the outline just stroked; `back` the other way, `cross` both
    ctx.save(); ctx.clip(); ctx.beginPath(); ctx.lineWidth = Math.max(0.8, s.w * 0.5); ctx.globalAlpha = 0.6;
    if (s.hatch !== "back") for (let k = x0 - (y1 - y0); k < x1; k += 8) { ctx.moveTo(k, y1); ctx.lineTo(k + (y1 - y0), y0); }
    if (s.hatch === "back" || s.hatch === "cross") for (let k = x0 - (y1 - y0); k < x1; k += 8) { ctx.moveTo(k, y0); ctx.lineTo(k + (y1 - y0), y1); }
    ctx.stroke(); ctx.restore();
  }
  if (s.s) {
    // A closed shape's label is centred in it (a diamond's room is its middle half); a connector's sits at its middle.
    const closed = s.k !== "line" && s.k !== "arrow", size = s.size ?? 15, [lx, ly] = labelPoint(s);
    ctx.fillStyle = ctx.strokeStyle;
    ctx.font = `${size}px sans-serif`;
    // A steep connector's label sits beside it: centred above, a vertical line would run through the words.
    const steep = !closed && s.r !== "elbow" && Math.abs(s.y2 - s.y1) > Math.abs(s.x2 - s.x1) * 1.2;
    ctx.textAlign = steep ? "left" : "center";
    ctx.textBaseline = "middle";
    const room = closed ? (x1 - x0) * (s.k === "rect" ? 0.94 : s.k === "diamond" ? 0.62 : 0.8) : 160;
    const lines = wrap(ctx, s.s, room);
    lines.forEach((l, i) => ctx.fillText(l, lx + (steep ? 8 : 0), ly + (i - (lines.length - 1) / 2) * size * 1.25 - (closed || steep ? 0 : size * 0.8)));
    ctx.textAlign = "start";
  }
}

/**
 * Strokes saved before the finish-steadying existed (and before points kept a thousandth of a unit) are all on a 0.01 grid
 * and look stepped zoomed in. When the Smoothing setting is on they are steadied as they are drawn, once each, never in the
 * stored points. The radius is the setting's, in board units as at 100%, but no more than 4 pen widths, so small writing keeps its shape.
 */
export const oldInk = { smooth: 0 };
const steadied = new WeakMap<BoardStroke, { smooth: number; p: number[] }>();
const onGrid = (p: number[]) => { for (let i = 0; i < Math.min(p.length, 24); i++) if (i % 3 < 2 && Math.abs(p[i] * 100 - Math.round(p[i] * 100)) > 1e-6) return false; return true; };
function steady(s: BoardStroke): number[] {
  if (s.e || oldInk.smooth <= 0 || s.p.length < 15 || !onGrid(s.p)) return s.p;
  const c = steadied.get(s);
  if (c && c.smooth === oldInk.smooth) return c.p;
  const p = settle(s.p, undefined, Math.min(relaxPx(oldInk.smooth), 4 * s.w));
  steadied.set(s, { smooth: oldInk.smooth, p });
  return p;
}

/** A line thinner than its width can show, added to the path being made: only the points that would move it on the screen. */
export function thinLine(out: Pick<PathSink, "moveTo" | "lineTo">, s: BoardStroke, scale: number) {
  const from = shiftOf(s), p = steady((from?.of ?? s) as BoardStroke), dx = from?.dx ?? 0, dy = from?.dy ?? 0, near = (0.35 / scale) ** 2, end = p.length - 3;
  let x = p[0], y = p[1];
  out.moveTo(x + dx, y + dy);
  for (let i = 3; i < end; i += 3) { const a = p[i] - x, b = p[i + 1] - y; if (a * a + b * b >= near) { x = p[i]; y = p[i + 1]; out.lineTo(x + dx, y + dy); } }
  if (end > 0) out.lineTo(p[end] + dx, p[end + 1] + dy); else out.lineTo(p[0] + dx + 0.01, p[1] + dy);
}

/** Device pixels a board unit covers in the picture being painted; whoever paints small sets it, so ink thinner than a pixel is drawn as a plain line. */
export const detail = { scale: Infinity, /** the first picture of a full board: lines with no outline yet are drawn the quick way */ quick: false, /** a picture to save, not a screen: the same on every one */ saved: false };
export const THIN_PX = 1.4; // a nib under this shows neither pressure nor taper
const paths = new WeakMap<BoardStroke, { smooth: number; full?: Path2D; thin?: Path2D }>();
export const centre = (out: Pick<PathSink, "moveTo" | "lineTo">, p: number[]) => {
  out.moveTo(p[0], p[1]);
  for (let i = 3; i + 2 < p.length; i += 3) out.lineTo(p[i], p[i + 1]);
  if (p.length < 6) out.lineTo(p[0] + 0.01, p[1]);
};
/** The flat nib's sweep, held at 45 degrees: thick across it, a hairline along it. */
export function chisel(out: PathSink, p: number[], w: number) {
  const n = p.length / 3, c = Math.SQRT1_2;
  for (let k = 0; k < Math.max(1, n - 1); k++) {
    const [ax, ay, bx, by] = [p[k * 3], p[k * 3 + 1], p[(k + 1) * 3] ?? p[k * 3], p[(k + 1) * 3 + 1] ?? p[k * 3 + 1]];
    const h = widthAt(w, p[k * 3 + 2]) * 1.6, dx = c * h, dy = -c * h; // half the nib's length, up and to the right
    const q = [[ax - dx, ay - dy], [ax + dx, ay + dy], [bx + dx, by + dy], [bx - dx, by - dy]];
    if (2 * (dx * (by - ay) - dy * (bx - ax)) < 0) q.reverse(); // one winding for every piece, so overlaps never cancel
    q.forEach(([x, y], i) => (i ? out.lineTo(x, y) : out.moveTo(x, y)));
    out.closePath();
  }
}

const made = (s: BoardStroke, thin: boolean) => { const c = paths.get(s); return c?.smooth === oldInk.smooth ? c[thin ? "thin" : "full"] : undefined; };
/** A stroke's outline, or its centre line when it is too thin to have one: made once and kept. */
export function outline(s: BoardStroke, thin = false): Path2D {
  let path = made(s, thin);
  if (path) return path;
  const p = steady(s), c = paths.get(s), keep = c?.smooth === oldInk.smooth ? c : { smooth: oldInk.smooth };
  path = new Path2D();
  if (thin) centre(path, p); else if (s.nib === "chisel") chisel(path, p, s.w); else strokeOutline(path, p, s.w);
  paths.set(s, { ...keep, [thin ? "thin" : "full"]: path });
  return path;
}

export function paint(ctx: CanvasRenderingContext2D, s: BoardStroke, ink: string) {
  ctx.strokeStyle = ctx.fillStyle = s.c === "ink" ? ink : s.c;
  if (typeof CanvasRenderingContext2D === "undefined" || !(ctx instanceof CanvasRenderingContext2D)) { // an export's context takes the same outline, piece by piece
    const p = steady(s);
    ctx.beginPath();
    if (s.e) { ctx.globalAlpha = s.o ?? MARKER_O; ctx.lineWidth = s.w; centre(ctx, p); ctx.stroke(); ctx.globalAlpha = 1; return; }
    if (s.nib === "chisel") chisel(ctx, p, s.w); else strokeOutline(ctx, p, s.w);
    ctx.fill();
    return;
  }
  const from = shiftOf(s), base = (from?.of ?? s) as BoardStroke; // a stroke that was only moved keeps the outline it had
  const thin = s.e || s.w * detail.scale < THIN_PX;
  if (detail.quick && !thin && !made(base, false) && s.nib !== "chisel" && s.p.length >= 6 && ctx.globalAlpha === 1 && isLight(ctx.fillStyle as string) !== null) { // see-through ink would darken where its runs meet
    if (from) ctx.translate(from.dx, from.dy);
    strokeQuick(ctx, steady(base), s.w, detail.scale);
    if (from) ctx.translate(-from.dx, -from.dy);
    return;
  }
  const path = outline(base, thin);
  if (from) ctx.translate(from.dx, from.dy);
  if (thin) { // one path at one width, so see-through ink does not darken where it crosses itself
    if (s.e) ctx.globalAlpha = s.o ?? MARKER_O;
    ctx.lineWidth = s.e ? s.w : Math.max(s.w, 0.9 / detail.scale);
    ctx.stroke(path);
    if (s.e) ctx.globalAlpha = 1;
  } else ctx.fill(path);
  if (from) ctx.translate(-from.dx, -from.dy);
}

/** Paper: lines, a grid or dots every PAPER_STEP board units, over the part of the board in view. */
export function paintPaper(ctx: CanvasRenderingContext2D, paper: BoardPaper, v: View, w: number, h: number, ink: string) {
  if (paper === "plain" || PAPER_STEP * v.z < 6) return;
  const [x0, y0] = toBoard(v, 0, 0), [x1, y1] = toBoard(v, w, h);
  ctx.strokeStyle = ctx.fillStyle = ink;
  ctx.globalAlpha = 0.14;
  ctx.lineWidth = 1 / v.z;
  ctx.beginPath();
  const fx = Math.floor(x0 / PAPER_STEP) * PAPER_STEP, fy = Math.floor(y0 / PAPER_STEP) * PAPER_STEP;
  if (paper === "dots") {
    for (let y = fy; y <= y1; y += PAPER_STEP) for (let x = fx; x <= x1; x += PAPER_STEP) ctx.rect(x - 1 / v.z, y - 1 / v.z, 2 / v.z, 2 / v.z);
    ctx.fill();
  } else {
    for (let y = fy; y <= y1; y += PAPER_STEP) { ctx.moveTo(x0, y); ctx.lineTo(x1, y); }
    if (paper === "grid") for (let x = fx; x <= x1; x += PAPER_STEP) { ctx.moveTo(x, y0); ctx.lineTo(x, y1); }
    ctx.stroke();
  }
  ctx.globalAlpha = 1;
}

const strip = { c: null as HTMLCanvasElement | null, plus: null as HTMLCanvasElement | null };
/**
 * The paper on screen, in device pixels: every line and dot sits on whole ones, so it is crisp at any zoom. As a zoom out
 * crowds them, they fade and leave every fifth, then every twenty-fifth. On dotted paper every fifth is a small plus.
 */
export function paintGrid(ctx: CanvasRenderingContext2D, paper: BoardPaper, v: View, dpr: number, W: number, H: number, ink: string) {
  if (paper === "plain" || !W || !H) return; // a pane squeezed to nothing: the browser throws on an empty strip
  let gap = PAPER_STEP * v.z;
  while (gap < 6) gap *= 5;
  const t = Math.min(1, (gap - 6) / 8), px = paper === "dots" ? Math.max(1, Math.round(2 * dpr)) : Math.max(1, Math.floor(dpr));
  const full = paper === "dots" ? 0.14 : (0.14 * dpr) / px, thin = full * t * t * (3 - 2 * t);
  ctx.fillStyle = ink;
  for (const [step, alpha, fives] of [[gap * dpr, thin, false], [gap * 5 * dpr, (full - thin) / (1 - thin), true]] as const) { // the fives, over the rest, come to the full strength
    if (alpha < 0.004 && !(fives && paper === "dots")) continue;
    ctx.globalAlpha = Math.min(1, alpha);
    const x0 = (((v.x * dpr) % step) + step) % step, y0 = (((v.y * dpr) % step) + step) % step, c = Math.floor(px / 2);
    if (paper === "dots" && fives) { // one row of pluses, laid down once a row; a hairline is fainter than a dot, so a little stronger
      const arm = Math.round(3.5 * dpr), ln = Math.max(1, Math.round(dpr)), h = arm * 2 + ln, p = (strip.plus ??= document.createElement("canvas"));
      if (p.width !== W + h || p.height !== h) { p.width = W + h; p.height = h; }
      const g = p.getContext("2d")!;
      g.clearRect(0, 0, p.width, h);
      g.fillStyle = ink;
      for (let x = x0 - step; x < W + h; x += step) { const X = Math.round(x); if (X + arm + ln < 0) continue; g.fillRect(X, 0, ln, h); g.fillRect(X - arm, arm, h, ln); }
      ctx.globalAlpha = Math.min(1, Math.max(alpha, full) * 1.9);
      for (let y = y0 - step; y < H + h; y += step) ctx.drawImage(p, 0, Math.round(y) - arm - Math.floor(ln / 2));
      continue;
    }
    if (paper === "dots") { // one row of dots, laid down once a row
      const s = (strip.c ??= document.createElement("canvas"));
      if (s.width !== W || s.height !== px) { s.width = W; s.height = px; }
      const g = s.getContext("2d")!;
      g.clearRect(0, 0, W, px);
      g.fillStyle = ink;
      for (let x = x0 - step; x < W + px; x += step) g.fillRect(Math.round(x) - c, 0, px, px);
      for (let y = y0 - step; y < H + px; y += step) ctx.drawImage(s, 0, Math.round(y) - c);
      continue;
    }
    for (let y = y0; y < H; y += step) ctx.fillRect(0, Math.round(y) - c, W, px);
    if (paper === "grid") for (let x = x0; x < W; x += step) ctx.fillRect(Math.round(x) - c, 0, px, H);
  }
  ctx.globalAlpha = 1;
}

export const NOTE_PAD = 8;
export const NOTE_FONT = 16;
export const NOTE_LINE = 20;
export const NOTE_INK = "#1f2937"; // a note's colour is a pastel in both themes, so its text is always dark

/** `s` broken into lines no wider than `width`, at the context's current font. */
export const wrap = (ctx: CanvasRenderingContext2D, s: string, width: number): string[] => wrapText(s, width, (t) => ctx.measureText(t).width);

/** Pictures are decoded once and kept while a board that has them is open, and the latest after that (`trimPictures`). */
const images = new Map<string, HTMLImageElement>();
/** Pixels of pictures kept for going back to a board: about 40 photos as the app sends them. */
const KEEP_PIXELS = 48e6;
/** A board closed: `own` are its pictures, `used` those of the boards still open. The ones seen longest ago go, past what is kept. */
export function trimPictures(own: Iterable<string>, used: ReadonlySet<string>) {
  for (const src of own) { const im = images.get(src); if (im) { images.delete(src); images.set(src, im); } }
  let px = 0;
  for (const [src, im] of [...images].reverse()) if (!used.has(src) && (px += im.naturalWidth * im.naturalHeight) > KEEP_PIXELS) images.delete(src);
}
const watching = new Set<(src: string) => void>();
/** Told of each picture as it comes in, by its address; answers how to stop. Every open board listens: the picture may be on any of them. */
export const onImageLoaded = (f: (src: string) => void) => { watching.add(f); return () => void watching.delete(f); };
const heldBack = new Set<string>();
onPictureRules(() => watching.forEach((f) => heldBack.forEach(f)));

/** Sharper renders of PDF pages for the current zoom (see BoardTab's `sharpen`), by `pdf|page`; drawn instead of the stored picture once it is stretched past its own pixels. */
export const hires = new Map<string, HTMLCanvasElement>();
export const hiresKey = (it: { pdf?: string; pn?: number }) => `${it.pdf}|${it.pn}`;
/** Past the whole-page cap, the part of a PDF page in view at this zoom's pixels (`u0, v0, u1, v1`: fractions of the page), by `pdf|page`; drawn over the page. */
export const tiles = new Map<string, { c: HTMLCanvasElement; u0: number; v0: number; u1: number; v1: number; px: number }>();

/** How a picture kept beside its board (`src` is `blob:<sha256>`) is fetched: set by whoever reads boards that way (lib/tauri.ts getBoardPicture). */
let pictureOf: ((hash: string) => Promise<string>) | null = null;
export const setPictureSource = (f: (hash: string) => Promise<string>) => { pictureOf = f; };
/** A picture this page has already (just pasted), under the reference it is kept by, so it is not fetched back. */
export const knownPicture = (ref: string, data: string) => { if (!images.has(ref)) { const im = new Image(); im.onload = () => watching.forEach((f) => f(ref)); im.src = data; images.set(ref, im); } };
const REF = /^blob:[0-9a-f]{64}$/;
const coming = new Map<string, Promise<void>>();
/** How long before one that failed is asked for again: a moment at first, as a phone drops out, then longer. */
const retryIn = new Map<string, number>();

function imageOf({ src, ask }: { src: string; ask?: boolean }) {
  if (ask) holdBack(src);
  let img = images.get(src);
  if (!img) {
    const im = (img = new Image());
    im.onload = () => { retryIn.delete(src); watching.forEach((f) => f(src)); };
    const failed = () => {
      const wait = retryIn.get(src) ?? 2000;
      retryIn.set(src, Math.min(60_000, wait * 2));
      // Forgotten, and the boards told: one that shows it draws again, and that asks for it again.
      setTimeout(() => { if (images.get(src) !== im) return; images.delete(src); watching.forEach((f) => f(src)); }, wait);
    };
    im.onerror = failed;
    // A web picture that is held isn't kept here, so it is fetched once it is allowed.
    if (!mayLoad(src)) { heldBack.add(src); return img; }
    if (pictureOf && REF.test(src)) coming.set(src, pictureOf(src.slice(5)).then((d) => { im.src = d; }, failed).finally(() => coming.delete(src)));
    else img.src = src;
    images.set(src, img);
  }
  return img;
}
/** Once every picture among `items` can be drawn (or can't be read at all): an export is painted once, so it has to wait for them. */
export const picturesIn = (items: BoardItem[]) => Promise.all(items.map((it) => {
  if (it.t !== "image") return undefined;
  const img = imageOf(it);
  return (coming.get(it.src) ?? Promise.resolve()).then(() => img.decode()).catch(() => undefined);
}));

function paintImage(ctx: CanvasRenderingContext2D, it: Extract<BoardItem, { t: "image" }>, dark = false) {
  const img = imageOf(it);
  if (img.complete && img.naturalWidth) {
    let src: CanvasImageSource = img;
    const h = it.pdf ? hires.get(hiresKey(it)) : undefined;
    // Only when this zoom stretches the stored picture; a farther-out view downsamples the stored one, which is cheaper.
    if (h && Math.max(it.w, it.h) * ctx.getTransform().a > 1.05 * Math.max(img.naturalWidth, img.naturalHeight)) src = h;
    ctx.imageSmoothingQuality = "high";
    const invert = dark && !!it.pdf; // a PDF page on dark paper is shown dark, as the original does (white pages glare); its colours keep their hue
    if (invert) { ctx.save(); ctx.filter = "invert(1) hue-rotate(180deg)"; } // shortcut: WebKit before Safari 18 ignores canvas filters, so pages stay white there
    const flip = !!(it.fx || it.fy); // mirrored: the picture (cropped or not) turned about its own middle
    if (flip) { ctx.save(); ctx.translate(it.x + it.w / 2, it.y + it.h / 2); ctx.scale(it.fx ? -1 : 1, it.fy ? -1 : 1); }
    const [dx, dy] = flip ? [-it.w / 2, -it.h / 2] : [it.x, it.y];
    if (it.cr) { // cropped: only that part of the picture, in the box
      const [sw, sh] = src === img ? [img.naturalWidth, img.naturalHeight] : [(src as HTMLCanvasElement).width, (src as HTMLCanvasElement).height], [l, t, r, b] = it.cr;
      ctx.drawImage(src, l * sw, t * sh, (r - l) * sw, (b - t) * sh, dx, dy, it.w, it.h);
    } else ctx.drawImage(src, dx, dy, it.w, it.h);
    const tile = it.pdf && !it.cr && !flip ? tiles.get(hiresKey(it)) : undefined; // deep in, the part in view drawn finer still
    if (tile && Math.max(it.w, it.h) * ctx.getTransform().a > 1.05 * Math.max((src as HTMLCanvasElement).width || img.naturalWidth, (src as HTMLCanvasElement).height || img.naturalHeight)) {
      ctx.drawImage(tile.c, it.x + tile.u0 * it.w, it.y + tile.v0 * it.h, (tile.u1 - tile.u0) * it.w, (tile.v1 - tile.v0) * it.h);
    }
    if (flip) ctx.restore();
    if (invert) ctx.restore();
  } else {
    ctx.strokeStyle = "#888"; ctx.strokeRect(it.x, it.y, it.w, it.h);
    if (!mayLoad(it.src)) {
      const size = Math.max(6, Math.min(14, it.w / 18));
      ctx.save(); ctx.fillStyle = "#888"; ctx.font = `${size}px system-ui, sans-serif`; ctx.textAlign = "center";
      ctx.fillText(`Picture from ${webSite(it.src) ?? "a guest"}`, it.x + it.w / 2, it.y + it.h / 2, it.w - 8);
      if (mayAsk(it.src)) ctx.fillText("Select it, then Show", it.x + it.w / 2, it.y + it.h / 2 + size * 1.4, it.w - 8);
      ctx.restore();
    }
  }
}

/** Each note's lines at its own size, the widths of its words, and how they were last set from far out: a zoom paints a note again and again, and measuring is what costs. */
const noteSet = new WeakMap<BoardNote, { own: string[]; words?: Measured; far: number; set: ReturnType<typeof noteWords> }>();
function paintNote(ctx: CanvasRenderingContext2D, it: BoardNote) {
  ctx.fillStyle = it.bg;
  ctx.shadowColor = "rgba(0,0,0,0.25)";
  ctx.shadowBlur = 6;
  ctx.shadowOffsetY = 2;
  ctx.fillRect(it.x, it.y, it.w, it.h);
  ctx.shadowColor = "transparent";
  ctx.fillStyle = NOTE_INK;
  ctx.font = `${NOTE_FONT}px sans-serif`;
  ctx.textBaseline = "top";
  ctx.save();
  ctx.beginPath();
  ctx.rect(it.x, it.y, it.w, it.h);
  ctx.clip();
  if (!inlineTex(it)) { // with $…$ the words are typeset over it
    const far = farUnits(ctx), w = it.w - 2 * NOTE_PAD;
    const put = (lines: string[], x: number, y: number) => lines.forEach((l, i) => say(ctx, l, startsRtl(l) ? x + w - ctx.measureText(l).width : x, y + i * NOTE_LINE));
    let was = far ? noteSet.get(it) : undefined; // an SVG and a PDF measure for themselves
    if (!was) { was = { own: wrap(ctx, it.s, w), far: 0, set: null }; if (far) noteSet.set(it, was); }
    if (was.far !== far) { was.far = far; was.set = far > NOTE_FONT ? noteWords((was.words ??= measured(it.s, (t) => ctx.measureText(t).width)), w, it.h - NOTE_PAD, far, NOTE_FONT) : null; }
    if (was.set) { // scaled, not in another font size: each new one has its letters shaped again
      ctx.translate(it.x + NOTE_PAD, it.y + NOTE_PAD); ctx.scale(was.set.size / NOTE_FONT, was.set.size / NOTE_FONT);
      put(was.set.lines, 0, 0);
    } else put(was.own, it.x + NOTE_PAD, it.y + NOTE_PAD);
  }
  ctx.restore();
}

/**
 * A chat card as a picture: what a guest, an export and the board's own tiles draw. It says "Private" unless the copy
 * being drawn was given the chat's name (an export that includes the chats); the window lays the live card over it.
 */
function paintChat(ctx: CanvasRenderingContext2D, it: BoardChat, ink: string) {
  // The app's own cards wear its theme; a private box (a guest's, a picture's) is a plain grey one on any paper.
  const tone = worn && it.chat ? gridTone(stateOfWord(it.state ?? ""), worn) : isLight(ink) === false ? { fill: "#f3f4f6", edge: "#c9ced6", edgeW: 1, text: "#5b6270", word: "#5b6270" } : { fill: "#1a1d23", edge: "#353b45", edgeW: 1, text: "#8b93a0", word: "#8b93a0" }, pad = 14;
  ctx.save();
  ctx.beginPath(); ctx.roundRect(it.x, it.y, it.w, it.h, Math.min(CARD_RADIUS, it.w / 4, it.h / 4));
  ctx.fillStyle = tone.fill; ctx.fill();
  ctx.lineWidth = tone.edgeW; ctx.strokeStyle = tone.edge; ctx.stroke();
  ctx.clip();
  ctx.textBaseline = "top"; ctx.fillStyle = tone.text;
  ctx.font = "600 15px Inter, system-ui, sans-serif";
  const name = it.title ?? (it.chat ? "" : "Private"); // a goal, notebook or widget comes as this box too; the owner's own board: the live card lies over this box
  if (name) say(ctx, name, it.x + pad, it.y + pad, Math.max(10, it.w - 2 * pad));
  const note = it.state ?? (!it.chat && it.title === undefined ? "Only the owner sees this" : ""); // a guest's box says why it is empty
  if (note) { ctx.globalAlpha = 0.7; ctx.font = "12px Inter, system-ui, sans-serif"; ctx.fillStyle = tone.word; ctx.fillText(note, it.x + pad, it.y + pad + 22, Math.max(10, it.w - 2 * pad)); ctx.globalAlpha = 1; }
  if (it.words) { // the end that fits, as the card shows it
    ctx.font = "13px Inter, system-ui, sans-serif"; ctx.fillStyle = tone.text;
    const top = it.y + pad + 46, lines = it.words.split(/\n+/).flatMap((p) => wrap(ctx, p, it.w - 2 * pad)), fit = Math.max(0, Math.floor((it.y + it.h - pad - top) / 19));
    lines.slice(-fit).forEach((l, i) => say(ctx, l, it.x + pad, top + i * 19));
  }
  ctx.restore();
}

/**
 * A goal's or automation's ground, in the look its band and border have (the window lays those over it, chatCards.ts, with the
 * same corners): the board's own paper, its dots dulled, with the look's tint. See-through, so ink under it stays in sight. A
 * guest, an export or a picture only ever gets the frame as a private chat box (gridCards pictureItems).
 */
function paintGoal(ctx: CanvasRenderingContext2D, it: XYWH, ink: string) {
  const own = worn && (!paperFill.c || paperFill.c === worn.bg), c = worn && lookColours(wornLook, worn);
  ctx.save();
  ctx.beginPath(); ctx.roundRect(it.x, it.y, it.w, it.h, Math.min(LOOK_RADIUS[wornLook] * 1.5, it.w / 6, it.h / 6));
  ctx.fillStyle = paperFill.c || (worn?.bg ?? (isLight(ink) ? "#1f2023" : "#ffffff")); ctx.globalAlpha = 0.8; ctx.fill();
  if (c?.a) { ctx.fillStyle = own || wornLook === "colour" ? c.tint : ink; ctx.globalAlpha = own || wornLook === "colour" ? c.a : 0.04; ctx.fill(); } // on a paper of its own colour, the ink's tint
  ctx.restore();
}

type XYWH = { x: number; y: number; w: number; h: number };
/** Under a widget or a window: a plain box in the card's own colour, inside its edge, so none of it shows round the card. */
function paintUnder(ctx: CanvasRenderingContext2D, it: XYWH, ink: string) {
  ctx.save();
  ctx.beginPath(); ctx.roundRect(it.x + 1, it.y + 1, Math.max(1, it.w - 2), Math.max(1, it.h - 2), Math.min(LOOK_RADIUS[wornLook], it.w / 4, it.h / 4));
  ctx.fillStyle = worn ? lookColours(wornLook, worn).card : isLight(ink) ? "#1a1d23" : "#f3f4f6"; ctx.fill();
  ctx.restore();
}

/** A line of the user's words, run its own way as a paragraph in the page is; `x` stays its left edge. */
function say(ctx: CanvasRenderingContext2D, line: string, x: number, y: number, max?: number) {
  const was = ctx.textAlign;
  ctx.textAlign = "left"; ctx.direction = startsRtl(line) ? "rtl" : "ltr";
  ctx.fillText(line, x, y, max);
  ctx.textAlign = was; ctx.direction = "ltr";
}

/** The original's Hand font stack. */
export const HAND_FONT = '"Segoe Print","Bradley Hand","Comic Sans MS",cursive';
function paintText(ctx: CanvasRenderingContext2D, it: BoardText, ink: string) {
  ctx.fillStyle = it.c === "ink" ? ink : it.c;
  ctx.font = `${it.size}px ${it.font === "hand" ? HAND_FONT : "sans-serif"}`;
  ctx.textBaseline = "top";
  if (!it.calc) {
    const lines = it.w ? wrap(ctx, it.s, it.w) : it.s.split("\n"), ws = it.al || it.w ? lines.map((l) => ctx.measureText(l).width) : [], wide = it.w ?? Math.max(0, ...ws); // a set width: wrapped to it, aligned in it
    // With no alignment chosen, Arabic and Hebrew in a box of set width keep to its right, as they do while typed.
    lines.forEach((l, i) => say(ctx, l, it.x + (it.al ? (wide - ws[i]) / (it.al === "c" ? 2 : 1) : it.w && startsRtl(l) ? wide - ws[i] : 0), it.y + i * it.size * 1.25));
    return;
  }
  let res = calcCache.get(it.s);
  if (!res) { res = calcLines(it.s); calcCache.set(it.s, res); if (calcCache.size > 200) calcCache.delete(calcCache.keys().next().value!); }
  res.forEach((r, i) => {
    const y = it.y + i * it.size * 1.25;
    ctx.fillStyle = it.c === "ink" ? ink : it.c;
    ctx.fillText(r.src, it.x, y);
    if (!r.out && !r.err) return;
    ctx.fillStyle = r.err ? "#e5484d" : "#2563eb";
    ctx.fillText(r.err ? "  ?" : `  = ${r.out}`, it.x + ctx.measureText(r.src).width, y);
  });
}
const calcCache = new Map<string, CalcLine[]>();

const colourOf = (c: string, ink: string) => (c === "ink" ? ink : c);

function head(ctx: CanvasRenderingContext2D, x: number, y: number, ang: number, size: number) {
  ctx.beginPath();
  ctx.moveTo(x, y);
  ctx.lineTo(x - size * Math.cos(ang - 0.35), y - size * Math.sin(ang - 0.35));
  ctx.lineTo(x - size * Math.cos(ang + 0.35), y - size * Math.sin(ang + 0.35));
  ctx.closePath();
  ctx.fill();
}

/** Boxes of the dimension and ruler labels placed so far in this pass; null outside one (nothing is nudged). */
let placed: [number, number, number, number][] | null = null;
export const startLabels = (on: boolean) => { placed = on ? [] : null; };

export function givenUp(stop?: () => boolean) { if (stop?.()) throw new Error("export given up"); }

/**
 * For a long export: call it between items. Every 30 ms of painting it hands the screen a turn, then puts back what the
 * board's own drawing may have changed meanwhile. Throws once `stop` says the export was given up.
 */
export function breather(stop?: () => boolean) {
  let at = performance.now();
  return async () => {
    if (performance.now() - at < 30) return;
    const mine = placed, fill = paperFill.c;
    placed = null; // the board's own drawing starts clean, also once the export is given up
    await new Promise((ok) => setTimeout(ok));
    givenUp(stop);
    placed = mine; paperFill.c = fill; at = performance.now();
  };
}

/** Text along a direction, kept upright (never upside down), centred on (x, y). `nudge`: slide it out until it clears the labels placed before it. */
function labelAlong(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, ang: number, size: number, lift: number, nudge = false) {
  const a = Math.cos(ang) < 0 ? ang + Math.PI : ang;
  ctx.font = `${size}px sans-serif`;
  let k = 0;
  if (nudge && placed) {
    const w = ctx.measureText(text).width, [c, s] = [Math.cos(a), Math.sin(a)];
    const hw = (Math.abs(c) * w + Math.abs(s) * size) / 2, hh = (Math.abs(s) * w + Math.abs(c) * size) / 2;
    const at = (n: number): [number, number, number, number] => { // the label's box when slid n steps along its "up"
      const d = lift + n * (size + 2), cx = x + s * d, cy = y - c * d;
      return [cx - hw, cy - hh - size / 2, cx + hw, cy + hh - size / 2];
    };
    const clash = (b: [number, number, number, number]) => placed!.some((o) => b[0] < o[2] && b[2] > o[0] && b[1] < o[3] && b[3] > o[1]);
    while (k < 8 && clash(at(k))) k++;
    placed.push(at(k));
  }
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(a);
  ctx.textAlign = "center";
  ctx.textBaseline = "alphabetic";
  ctx.fillText(text, 0, -(lift + k * (size + 2)));
  ctx.restore();
}

function paintDim(ctx: CanvasRenderingContext2D, d: BoardDim, ink: string, u: Units) {
  const g = dimGeometry(d), c = colourOf(d.c, ink), ang = Math.atan2(g.u[1], g.u[0]), size = Math.max(10, 12 + d.w);
  ctx.strokeStyle = ctx.fillStyle = c;
  ctx.lineWidth = Math.max(1, d.w / 2);
  const side = d.off < 0 ? -1 : 1, over = 6 * side;
  ctx.beginPath();
  // Extension lines, from just off the measured point to a little past the dimension line.
  if (!d.k) for (const [pt, at] of [[g.a, g.p], [g.b, g.q]] as const) { // a radius or diameter lies on the circle: no extension lines
    ctx.moveTo(pt[0] + g.n[0] * 3 * side, pt[1] + g.n[1] * 3 * side);
    ctx.lineTo(at[0] + g.n[0] * over, at[1] + g.n[1] * over);
  }
  ctx.moveTo(g.p[0], g.p[1]);
  ctx.lineTo(g.q[0], g.q[1]);
  const l = d.k ? dimLeader(d) : null;
  if (l) { ctx.lineTo(l.t[0], l.t[1]); ctx.lineTo(l.s[0], l.s[1]); } // a radius or diameter reads off a leader outside the circle, as the original's
  ctx.stroke();
  const hs = Math.min(9 + d.w, g.len / 3);
  if (d.k !== "r") head(ctx, g.p[0], g.p[1], ang + Math.PI, hs); // a radius has its one head on the circle
  head(ctx, g.q[0], g.q[1], ang, hs);
  if (l) {
    ctx.font = `${l.size}px sans-serif`; ctx.textAlign = l.side > 0 ? "left" : "right"; ctx.textBaseline = "alphabetic";
    ctx.fillText(d.s || (d.k === "r" ? "R " : "Ø ") + fmtLen(g.len, u), l.s[0] + l.side * 3, l.t[1] + l.size * 0.35);
    ctx.textAlign = "start";
    return;
  }
  labelAlong(ctx, d.s || (d.k === "r" ? "R " : d.k === "d" ? "Ø " : "") + fmtLen(g.len, u), (g.p[0] + g.q[0]) / 2, (g.p[1] + g.q[1]) / 2, ang, size, 4, true);
}

function paintRuler(ctx: CanvasRenderingContext2D, r: BoardRuler, ink: string, u: Units) {
  const g = rulerGeometry(r), c = colourOf(r.c, ink), ang = Math.atan2(g.u[1], g.u[0]);
  ctx.strokeStyle = ctx.fillStyle = c;
  ctx.lineWidth = 1;
  ctx.globalAlpha = 0.08;
  ctx.beginPath();
  ctx.moveTo(r.x1, r.y1); ctx.lineTo(r.x2, r.y2); ctx.lineTo(g.c[0], g.c[1]); ctx.lineTo(g.d[0], g.d[1]); ctx.closePath();
  ctx.fill();
  ctx.globalAlpha = 1;
  ctx.stroke();
  const step = tickStep(u), per = 1 / u.scale; // board units per unit
  const n = Math.min(2000, Math.floor(g.len / (step * per)));
  ctx.beginPath();
  for (let i = 0; i <= n; i++) {
    const at = i * step * per, major = i % 10 === 0, mid = i % 5 === 0;
    const [px, py] = [r.x1 + g.u[0] * at, r.y1 + g.u[1] * at], k = (major ? 0.5 : mid ? 0.35 : 0.2);
    ctx.moveTo(px, py);
    ctx.lineTo(px + g.n[0] * k, py + g.n[1] * k);
    if (major && i) { /* the label is drawn below, once the path is stroked */ }
  }
  ctx.stroke();
  for (let i = 10; i <= n; i += 10) {
    const at = i * step * per;
    labelAlong(ctx, String(+(i * step).toFixed(6)), r.x1 + g.u[0] * at + g.n[0] * 0.7, r.y1 + g.u[1] * at + g.n[1] * 0.7 + g.u[1] * 0, ang, 10, -4);
  }
  labelAlong(ctx, fmtLen(g.len, u), (g.c[0] + g.d[0]) / 2, (g.c[1] + g.d[1]) / 2, ang, 12, -4, true);
}

function paintAngle(ctx: CanvasRenderingContext2D, a: BoardAngle, ink: string) {
  ctx.strokeStyle = ctx.fillStyle = colourOf(a.c, ink);
  ctx.lineWidth = Math.max(1, a.w / 2);
  ctx.beginPath();
  ctx.moveTo(a.x1, a.y1); ctx.lineTo(a.x, a.y); ctx.lineTo(a.x2, a.y2);
  ctx.stroke();
  const [a1, a2] = [Math.atan2(a.y1 - a.y, a.x1 - a.x), Math.atan2(a.y2 - a.y, a.x2 - a.x)];
  let d = a2 - a1;
  while (d > Math.PI) d -= 2 * Math.PI;
  while (d <= -Math.PI) d += 2 * Math.PI;
  const r = Math.min(Math.hypot(a.x1 - a.x, a.y1 - a.y), Math.hypot(a.x2 - a.x, a.y2 - a.y)) * 0.4;
  ctx.beginPath();
  ctx.arc(a.x, a.y, r, a1, a1 + d, d < 0);
  ctx.stroke();
  const mid = a1 + d / 2;
  ctx.font = "13px sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(`${angleDeg([a.x, a.y], [a.x1, a.y1], [a.x2, a.y2]).toFixed(1)}°`, a.x + Math.cos(mid) * (r + 18), a.y + Math.sin(mid) * (r + 18));
  ctx.textAlign = "start";
}

function paintSymbol(ctx: CanvasRenderingContext2D, s: BoardSymbol, ink: string) {
  const { k, parts } = placedParts(s), [cx, cy] = [s.x + s.w / 2, s.y + s.h / 2];
  ctx.save();
  if (s.rot) { ctx.translate(cx, cy); ctx.rotate(s.rot); ctx.translate(-cx, -cy); }
  ctx.strokeStyle = ctx.fillStyle = colourOf(s.c, ink);
  ctx.lineWidth = 2;
  ctx.lineCap = ctx.lineJoin = "round";
  for (const p of parts) {
    const [t, ...v] = p as [string, ...number[]];
    ctx.beginPath();
    if (t === "c" || t === "d") { ctx.arc(v[0]!, v[1]!, v[2]!, 0, 2 * Math.PI); if (t === "d") ctx.fill(); else ctx.stroke(); }
    else if (t === "a") { ctx.arc(v[0]!, v[1]!, v[2]!, (v[3]! * Math.PI) / 180, (v[4]! * Math.PI) / 180); ctx.stroke(); }
    else if (t === "t") { ctx.font = `600 ${14 * k}px sans-serif`; ctx.textAlign = "center"; ctx.textBaseline = "middle"; ctx.fillText(String(p[3]), v[0]!, v[1]!); }
    else {
      for (let i = 0; i + 1 < v.length; i += 2) { if (i) ctx.lineTo(v[i]!, v[i + 1]!); else ctx.moveTo(v[i]!, v[i + 1]!); }
      if (t === "p" || t === "f") ctx.closePath();
      if (t === "f") ctx.fill(); else ctx.stroke();
    }
  }
  if (s.s) { // above the part, upright however it is turned, as the original's
    const [lx, ly] = labelAt(s, SYMBOL_LABEL);
    ctx.translate(lx, ly); if (s.rot) ctx.rotate(-s.rot);
    ctx.font = `${SYMBOL_LABEL}px sans-serif`; ctx.textAlign = "center"; ctx.textBaseline = "middle";
    ctx.fillText(s.s, 0, 0);
  }
  ctx.restore();
}
/** A part's label size, in board units (the original's M). */
export const SYMBOL_LABEL = 14;

/** A 3D graph (`dim: 3`): its open box and floor grid, the surface as shaded quads far to near, ticks, and the formulas. */
function paintGraph3(ctx: CanvasRenderingContext2D, g: BoardGraph, ink: string) {
  const c = colourOf(g.c, ink), fs = 11, P = surface3(g, fs);
  ctx.save();
  ctx.strokeStyle = ctx.fillStyle = c; ctx.lineWidth = 1;
  ctx.globalAlpha = 0.25; ctx.strokeRect(g.x, g.y, g.w, g.h);
  const lines = (ls: number[][]) => { ctx.beginPath(); for (const [a, b, d, e] of ls) { ctx.moveTo(a!, b!); ctx.lineTo(d!, e!); } ctx.stroke(); };
  if (P) {
    ctx.globalAlpha = 0.14; lines(P.grid);
    ctx.globalAlpha = 0.6; lines(P.edges);
    ctx.globalAlpha = 1; ctx.lineWidth = 0.5; ctx.lineJoin = "round";
    for (const q of P.quads) { ctx.beginPath(); ctx.moveTo(q.pts[0]!, q.pts[1]!); for (let i = 2; i < 8; i += 2) ctx.lineTo(q.pts[i]!, q.pts[i + 1]!); ctx.closePath(); ctx.fillStyle = q.fill; ctx.fill(); ctx.strokeStyle = q.stroke; ctx.stroke(); }
    ctx.fillStyle = c; ctx.font = `${fs - 1}px sans-serif`; ctx.textBaseline = "alphabetic";
    for (const l of P.labels) { ctx.textAlign = l.align; ctx.fillText(l.text, l.x, l.y); }
    ctx.font = `italic 600 ${fs}px sans-serif`; ctx.textAlign = "center";
    for (const a of P.axes) ctx.fillText(a.text, a.x, a.y);
  }
  ctx.textAlign = "left"; ctx.textBaseline = "top"; ctx.font = `600 ${fs}px sans-serif`;
  g.fns.forEach((f, k) => { ctx.fillStyle = CURVES[k % CURVES.length]!; ctx.fillText(`z = ${f.replace(/^\s*z\s*=\s*/i, "")}`, g.x + fs * 0.8, g.y + fs * (0.6 + k * 1.35)); });
  ctx.restore();
}

function paintGraph(ctx: CanvasRenderingContext2D, g: BoardGraph, ink: string) {
  if (g.dim === 3) { paintGraph3(ctx, g, ink); return; }
  const c = colourOf(g.c, ink), P = GRAPH_PAD;
  const [px, py, pw, ph] = [g.x + P.l, g.y + P.t, Math.max(10, g.w - P.l - P.r), Math.max(10, g.h - P.t - P.b)];
  const { curves, y0, y1 } = sampleGraph(g);
  const X = (x: number) => px + ((x - g.x0) / (g.x1 - g.x0)) * pw, Y = (y: number) => py + ph - ((y - y0) / (y1 - y0)) * ph;
  ctx.strokeStyle = ctx.fillStyle = c;
  ctx.lineWidth = 1;
  ctx.strokeRect(px, py, pw, ph);
  ctx.font = "10px sans-serif";
  ctx.globalAlpha = 0.14;
  ctx.beginPath();
  const xt = niceTicks(g.x0, g.x1), yt = niceTicks(y0, y1);
  for (const x of xt) { ctx.moveTo(X(x), py); ctx.lineTo(X(x), py + ph); }
  for (const y of yt) { ctx.moveTo(px, Y(y)); ctx.lineTo(px + pw, Y(y)); }
  ctx.stroke();
  ctx.globalAlpha = 0.6;
  ctx.beginPath(); // the axes, where x = 0 and y = 0 are in view
  if (y0 < 0 && y1 > 0) { ctx.moveTo(px, Y(0)); ctx.lineTo(px + pw, Y(0)); }
  if (g.x0 < 0 && g.x1 > 0) { ctx.moveTo(X(0), py); ctx.lineTo(X(0), py + ph); }
  ctx.stroke();
  ctx.globalAlpha = 1;
  ctx.textBaseline = "top";
  ctx.textAlign = "center";
  for (const x of xt) ctx.fillText(String(x), X(x), py + ph + 4);
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  for (const y of yt) ctx.fillText(String(y), px - 4, Y(y));
  ctx.save();
  ctx.beginPath();
  ctx.rect(px, py, pw, ph);
  ctx.clip();
  curves.forEach((cv, k) => {
    ctx.strokeStyle = CURVES[k % CURVES.length]!;
    ctx.lineWidth = 2;
    ctx.beginPath();
    let pen = false, last = NaN;
    for (let i = 0; i + 1 < cv.length; i += 2) {
      const y = cv[i + 1]!;
      // A gap where it is not a number, or where it jumps across the whole plot (an asymptote).
      if (!Number.isFinite(y) || (pen && Math.abs(y - last) > (y1 - y0) * 1.5)) { pen = false; last = y; continue; }
      if (pen) ctx.lineTo(X(cv[i]!), Y(y)); else ctx.moveTo(X(cv[i]!), Y(y));
      pen = true;
      last = y;
    }
    ctx.stroke();
  });
  ctx.restore();
  ctx.textAlign = "left";
  ctx.textBaseline = "top";
  g.fns.forEach((f, k) => { ctx.fillStyle = CURVES[k % CURVES.length]!; ctx.fillText(`y = ${f}`, px + 6, py + 4 + k * 13); });
}

/** A frame: a faint sheet with soft corners and a quiet outline, and its name above the top-left corner. */
/** How far over a frame its name can reach from far out (inkBox leaves that much for it). */
const FRAME_NAME = 46;
/** The smallest a frame's name and a note's words are drawn on screen: as much bigger as the rest of the app is. */
let namePx = 12;
export const setNamePx = (px: number) => { namePx = px; };
/** That size in board units, from where the board is seen. 0 in an SVG or a PDF, which have no screen. */
const farUnits = (ctx: CanvasRenderingContext2D) => ((ctx.canvas as HTMLCanvasElement | undefined)?.getContext ? (detail.saved ? 12 : namePx * (window.devicePixelRatio || 1)) / ctx.getTransform().a : 0);
function paintFrame(ctx: CanvasRenderingContext2D, it: Extract<BoardItem, { t: "frame" }>, ink: string) {
  ctx.save();
  ctx.fillStyle = ctx.strokeStyle = ink;
  ctx.beginPath();
  ctx.roundRect(it.x, it.y, it.w, it.h, Math.min(12, it.w / 6, it.h / 6));
  ctx.globalAlpha = 0.04;
  ctx.fill();
  ctx.globalAlpha = 0.3;
  ctx.lineWidth = 1.25;
  ctx.stroke();
  if (it.rule) { // the sheet's ruling, clipped to it
    ctx.save(); ctx.beginPath(); ctx.rect(it.x, it.y, it.w, it.h); ctx.clip(); ctx.globalAlpha = 0.18; ctx.lineWidth = 1; ctx.beginPath();
    if (it.rule === "dots") for (let y = it.y + PAPER_STEP; y < it.y + it.h; y += PAPER_STEP) for (let x = it.x + PAPER_STEP; x < it.x + it.w; x += PAPER_STEP) ctx.rect(x - 1, y - 1, 2, 2);
    else { for (let y = it.y + PAPER_STEP; y < it.y + it.h; y += PAPER_STEP) { ctx.moveTo(it.x, y); ctx.lineTo(it.x + it.w, y); } if (it.rule === "grid") for (let x = it.x + PAPER_STEP; x < it.x + it.w; x += PAPER_STEP) { ctx.moveTo(x, it.y); ctx.lineTo(x, it.y + it.h); } }
    if (it.rule === "dots") ctx.fill(); else ctx.stroke();
    ctx.restore();
  }
  ctx.globalAlpha = 0.72;
  const name = cut(it.s || "Frame", 80), far = farUnits(ctx); // from far out it stays namePx on screen, as far as its frame is wide and FRAME_NAME high
  ctx.font = `600 ${Math.max(13, Math.min(far, FRAME_NAME - 10, (it.w - 8) / (name.length * 0.6)))}px Inter, system-ui, sans-serif`;
  ctx.textBaseline = "alphabetic";
  say(ctx, name, it.x + 4, it.y - 8, Math.max(40, it.w - 4));
  ctx.restore();
}

export function paintItem(ctx: CanvasRenderingContext2D, it: BoardItem, ink: string, units: Units = PX) {
  const o = (it.t === "shape" || (it.t === "stroke" && !it.e)) ? it.o : undefined;
  if (o !== undefined && o < 1) { ctx.save(); ctx.globalAlpha = Math.max(0.1, o); paintOne(ctx, it, ink, units); ctx.restore(); }
  else paintOne(ctx, it, ink, units);
}

function paintOne(ctx: CanvasRenderingContext2D, it: BoardItem, ink: string, units: Units) {
  if (it.t === "stroke") paint(ctx, it, ink);
  else if (it.t === "frame") paintFrame(ctx, it, ink);
  else if (it.t === "shape" && it.rot) { // turned about its middle
    const [cx, cy] = [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2];
    ctx.save(); ctx.translate(cx, cy); ctx.rotate(it.rot); ctx.translate(-cx, -cy); paintShape(ctx, it, ink); ctx.restore();
  }
  else if (it.t === "shape") paintShape(ctx, it, ink);
  else if (it.t === "note") paintNote(ctx, it);
  else if (it.t === "text") paintText(ctx, it, ink);
  else if (it.t === "dim") paintDim(ctx, it, ink, units);
  else if (it.t === "ruler") paintRuler(ctx, it, ink, units);
  else if (it.t === "angle") paintAngle(ctx, it, ink);
  else if (it.t === "symbol") paintSymbol(ctx, it, ink);
  else if (it.t === "graph") paintGraph(ctx, it, ink);
  else if (it.t === "chat") paintChat(ctx, it, ink);
  else if (it.t === "goal" || it.t === "auto") paintGoal(ctx, it, ink);
  else if (it.t === "widget" || it.t === "window" || it.t === "notebook") paintUnder(ctx, it, ink); // the window lays the widget, window or notebook over it
  else if (it.t === "math") { ctx.fillStyle = colourOf(it.c, ink); ctx.font = `italic ${it.size}px serif`; ctx.textBaseline = "top"; it.s.split("\n").forEach((l, i) => ctx.fillText(l, it.x, it.y + i * it.size * 1.25)); } // the page typesets it over the canvas; a picture of the board shows its TeX
  else paintImage(ctx, it, isLight(ink) === true);
}

let gauge: CanvasRenderingContext2D | null = null; // measures words, paints nothing
/** The size of these words as they are painted, wrapped to `width` when there is one. */
function wordsAt(s: string, font: string, size: number, width?: number): [number, number] {
  gauge ??= document.createElement("canvas").getContext("2d")!;
  gauge.font = font;
  const g = gauge, lines = width ? wrap(g, s, width) : s.split("\n");
  return [Math.max(0, ...lines.map((l) => g.measureText(l).width)), lines.length * size * 1.25];
}
const inked = new WeakMap<BoardItem, Box>();
/**
 * All the board an item's paint may touch: its box, and what runs past it (words wider than their box, a label, an arrow's
 * head, a nib). What is kept painted in tiles is laid down and cleared by this, so a paint* function that reaches further
 * must say so here. `box`: its own box, when it is known already.
 */
export function inkBox(it: BoardItem, box?: Box): Box {
  if (it.t === "stroke") { const b = box ?? bounds(it), m = it.w * 2 + 1; return [b[0] - m, b[1] - m, b[2] + m, b[3] + m]; }
  let b = inked.get(it);
  if (!b) inked.set(it, (b = reachOf(it, box ?? bounds(it))));
  return b;
}
const oneLine = (s?: string) => s?.replace(/\n/g, " ") ?? ""; // a canvas draws a line break as a space
function reachOf(it: Exclude<BoardItem, { t: "stroke" }>, b: Box): Box {
  const out: Box = [...b], by = (m: number) => { out[0] -= m; out[1] -= m; out[2] += m; out[3] += m; };
  const also = (x0: number, y0: number, x1: number, y1: number) => { out[0] = Math.min(out[0], x0); out[1] = Math.min(out[1], y0); out[2] = Math.max(out[2], x1); out[3] = Math.max(out[3], y1); };
  const round = (x: number, y: number, r: number) => also(x - r, y - r, x + r, y + r);
  if (it.t === "shape") {
    const wire = it.k === "line" || it.k === "arrow", size = it.size ?? 15, [x, y] = labelPoint(it);
    if (wire) { // turned about its middle, as it is drawn
      const p = connectorPath(it), [cx, cy, c, s] = [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, Math.cos(it.rot ?? 0), Math.sin(it.rot ?? 0)];
      for (let i = 0; i < p.length; i += 2) { const [dx, dy] = [p[i] - cx, p[i + 1] - cy]; round(cx + dx * c - dy * s, cy + dx * s + dy * c, it.w); }
      by((12 + it.w * 3) * Math.max(1, it.hz ?? 1));
    }
    if (it.s) { // centred on its middle; a turned shape's turns with it
      const wide = Math.abs(it.x2 - it.x1), [w, h] = wordsAt(it.s, `${size}px sans-serif`, size, wire ? 160 : wide * (it.k === "rect" ? 0.94 : it.k === "diamond" ? 0.62 : 0.8) || 1);
      const [hw, hh] = [wire ? w + 8 : w / 2, h / 2 + size];
      if (it.rot) round((it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, Math.hypot(hw, hh) + Math.hypot(x - (it.x1 + it.x2) / 2, y - (it.y1 + it.y2) / 2)); else also(x - hw, y - hh, x + hw, y + hh);
    }
  } else if (it.t === "text") {
    const f = `${it.size}px ${it.font === "hand" ? HAND_FONT : "sans-serif"}`;
    if (it.calc) { // each sum with its answer after it
      const lines = calcLines(it.s).map((r) => r.src + (r.err ? "  ?" : r.out ? `  = ${r.out}` : "")).join("\n"), [w, h] = wordsAt(lines, f, it.size);
      also(it.x, it.y, it.x + w, it.y + h);
    } else { const [w, h] = wordsAt(it.s, f, it.size, it.w); also(it.x - (it.al ? Math.max(0, w - (it.w ?? w)) : 0), it.y, it.x + w, it.y + h); }
    by(it.size * 0.3); // a slanted or accented letter past its own measure
  } else if (it.t === "dim" || it.t === "ruler") { // labels step aside for each other, up to eight lines of words
    const size = it.t === "dim" ? Math.max(10, 12 + it.w) : 12, [w] = wordsAt((it.t === "dim" && oneLine(it.s)) || "\u00d8 0000000.000 mm", `${size}px sans-serif`, size), g = it.t === "dim" ? dimGeometry(it) : null, r = rulerGeometry(it), l = it.t === "dim" && it.k ? dimLeader(it) : null;
    const [p, q] = g ? [g.p, g.q] : [r.c, r.d];
    by(16);
    if (l) also(Math.min(l.s[0], l.s[0] + l.side * (w + 3)), l.t[1] - size, Math.max(l.s[0], l.s[0] + l.side * (w + 3)), l.t[1] + size); else round((p[0] + q[0]) / 2, (p[1] + q[1]) / 2, Math.hypot(w / 2 + 4, 4 + 9 * (size + 2)));
    if (it.t === "ruler") by(20);
  } else if (it.t === "angle") round(it.x, it.y, Math.min(Math.hypot(it.x1 - it.x, it.y1 - it.y), Math.hypot(it.x2 - it.x, it.y2 - it.y)) * 0.4 + 18 + 32);
  else if (it.t === "symbol") { if (it.s) { const [lx, ly] = labelAt(it, SYMBOL_LABEL), [w] = wordsAt(oneLine(it.s), `${SYMBOL_LABEL}px sans-serif`, SYMBOL_LABEL), [cx, cy, c, s] = [it.x + it.w / 2, it.y + it.h / 2, Math.cos(it.rot ?? 0), Math.sin(it.rot ?? 0)], [x, y] = [cx + (lx - cx) * c - (ly - cy) * s, cy + (lx - cx) * s + (ly - cy) * c]; also(x - w / 2, y - SYMBOL_LABEL, x + w / 2, y + SYMBOL_LABEL); } by(4); }
  else if (it.t === "graph") { const [w, h] = wordsAt(it.fns.map((f) => `y = ${f}`).join("\n"), "600 11px sans-serif", 12); also(it.x, it.y, it.x + 12 + w, it.y + 12 + h); by(60); } // the numbers along its sides
  else { by(it.t === "note" ? 10 : 4); if (it.t === "frame") also(it.x, it.y - FRAME_NAME, it.x, it.y); }
  return out;
}

/** The box a picture of `items` has to hold: their boxes, and their words where those run past them. */
export function printBox(items: BoardItem[]): Box | null {
  const l = items.map((it) => { const b = bounds(it); return (it.t === "text" || it.t === "shape" || it.t === "symbol" || it.t === "dim") && it.s ? inkBox(it, b) : b; });
  return l.length ? l.reduce((a, b) => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]) : null;
}

const dotsOf = new WeakMap<BoardItem[], [number, number][]>(); // worked out once a list: every tile of the board asks
export const dotsFor = (items: BoardItem[]) => { let d = dotsOf.get(items); if (!d) dotsOf.set(items, (d = items.some(isWire) ? junctions(items) : [])); return d; };
export const dotColour = (items: BoardItem[]) => items.find(isWire)?.c ?? "ink";
/** The dots where three or more wires (and part leads) meet, in the first wire's colour. */
export function paintJunctions(ctx: CanvasRenderingContext2D, items: BoardItem[], ink: string) {
  const dots = dotsFor(items);
  if (!dots.length) return;
  ctx.fillStyle = colourOf(dotColour(items), ink);
  for (const [x, y] of dots) { ctx.beginPath(); ctx.arc(x, y, 3.5, 0, 2 * Math.PI); ctx.fill(); }
}

