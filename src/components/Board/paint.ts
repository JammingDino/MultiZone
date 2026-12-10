import { connectorPath, labelPoint, toBoard, widthAt, type View } from "@/lib/board";
import { PAPER_STEP } from "@/lib/ink";
import type { BoardItem, BoardNote, BoardPaper, BoardShape, BoardStroke, BoardText } from "@/lib/types";

function paintShape(ctx: CanvasRenderingContext2D, s: BoardShape, ink: string) {
  ctx.strokeStyle = s.c === "ink" ? ink : s.c;
  ctx.lineWidth = s.w;
  ctx.beginPath();
  const [x0, y0, x1, y1] = [Math.min(s.x1, s.x2), Math.min(s.y1, s.y2), Math.max(s.x1, s.x2), Math.max(s.y1, s.y2)];
  if (s.k === "rect") ctx.rect(x0, y0, x1 - x0, y1 - y0);
  else if (s.k === "ellipse") ctx.ellipse((x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2, (y1 - y0) / 2, 0, 0, 2 * Math.PI);
  else if (s.k === "diamond") {
    const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
    ctx.moveTo(cx, y0); ctx.lineTo(x1, cy); ctx.lineTo(cx, y1); ctx.lineTo(x0, cy); ctx.closePath();
  } else {
    const p = connectorPath(s);
    ctx.moveTo(p[0], p[1]);
    for (let i = 2; i < p.length; i += 2) ctx.lineTo(p[i], p[i + 1]);
    if (s.k === "arrow") {
      const [px, py, qx, qy] = p.slice(-4);
      const a = Math.atan2(qy - py, qx - px), h = Math.min(Math.hypot(s.x2 - s.x1, s.y2 - s.y1) * 0.3, 12 + s.w * 3);
      for (const d of [-0.5, 0.5]) { ctx.moveTo(qx, qy); ctx.lineTo(qx - h * Math.cos(a + d), qy - h * Math.sin(a + d)); }
    }
  }
  ctx.stroke();
  if (s.s) {
    // A closed shape's label is centred in it (a diamond's room is its middle half); a connector's sits at its middle.
    const closed = s.k !== "line" && s.k !== "arrow", size = s.size ?? 15, [lx, ly] = labelPoint(s);
    ctx.fillStyle = ctx.strokeStyle;
    ctx.font = `${size}px sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    const room = closed ? (x1 - x0) * (s.k === "rect" ? 0.94 : s.k === "diamond" ? 0.62 : 0.8) : 160;
    const lines = wrap(ctx, s.s, room);
    lines.forEach((l, i) => ctx.fillText(l, lx, ly + (i - (lines.length - 1) / 2) * size * 1.25 - (closed ? 0 : size * 0.8)));
    ctx.textAlign = "start";
  }
}

export function paint(ctx: CanvasRenderingContext2D, s: BoardStroke, ink: string) {
  const p = s.p;
  const colour = s.c === "ink" ? ink : s.c;
  ctx.strokeStyle = ctx.fillStyle = colour;
  if (s.e) {
    // One path at one width, so the see-through ink does not darken where segments meet.
    ctx.globalAlpha = 0.35;
    ctx.lineWidth = s.w;
    ctx.beginPath();
    ctx.moveTo(p[0], p[1]);
    for (let i = 3; i + 2 < p.length; i += 3) ctx.lineTo(p[i], p[i + 1]);
    if (p.length < 6) ctx.lineTo(p[0] + 0.01, p[1]);
    ctx.stroke();
    ctx.globalAlpha = 1;
    return;
  }
  if (p.length < 6) {
    ctx.beginPath();
    ctx.arc(p[0], p[1], widthAt(s.w, p[2]) / 2, 0, 2 * Math.PI);
    ctx.fill();
    return;
  }
  // Curves through the midpoints of the samples, each bent toward its sample, so far-apart samples do not show as corners.
  const n = p.length / 3;
  const mx = (k: number) => (p[k * 3] + p[k * 3 + 3]) / 2, my = (k: number) => (p[k * 3 + 1] + p[k * 3 + 4]) / 2;
  const piece = (k: number, draw: () => void) => {
    ctx.lineWidth = widthAt(s.w, p[k * 3 + 2]);
    ctx.beginPath();
    draw();
    ctx.stroke();
  };
  piece(0, () => { ctx.moveTo(p[0], p[1]); ctx.lineTo(mx(0), my(0)); });
  for (let k = 1; k < n - 1; k++) piece(k, () => { ctx.moveTo(mx(k - 1), my(k - 1)); ctx.quadraticCurveTo(p[k * 3], p[k * 3 + 1], mx(k), my(k)); });
  piece(n - 1, () => { ctx.moveTo(mx(n - 2), my(n - 2)); ctx.lineTo(p[(n - 1) * 3], p[(n - 1) * 3 + 1]); });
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

export const NOTE_PAD = 8;
export const NOTE_FONT = 16;
export const NOTE_LINE = 20;
export const NOTE_INK = "#1f2937"; // a note's colour is a pastel in both themes, so its text is always dark

/** `s` broken into lines no wider than `width`, at the context's current font. */
export function wrap(ctx: CanvasRenderingContext2D, s: string, width: number): string[] {
  const out: string[] = [];
  for (const para of s.split("\n")) {
    let line = "";
    for (const word of para.split(/(?<= )/)) {
      if (line && ctx.measureText(line + word).width > width) { out.push(line.trimEnd()); line = word; } else line += word;
    }
    out.push(line.trimEnd());
  }
  return out;
}

/** shortcut: pictures are decoded once and kept for the life of the page; a board of many large photos would want eviction. */
const images = new Map<string, HTMLImageElement>();
let onImage: () => void = () => {};
export const setImageLoaded = (f: () => void) => { onImage = f; };

function paintImage(ctx: CanvasRenderingContext2D, it: Extract<BoardItem, { t: "image" }>) {
  let img = images.get(it.src);
  if (!img) {
    img = new Image();
    img.onload = () => onImage();
    img.src = it.src;
    images.set(it.src, img);
  }
  if (img.complete && img.naturalWidth) ctx.drawImage(img, it.x, it.y, it.w, it.h);
  else { ctx.strokeStyle = "#888"; ctx.strokeRect(it.x, it.y, it.w, it.h); }
}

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
  wrap(ctx, it.s, it.w - 2 * NOTE_PAD).forEach((l, i) => ctx.fillText(l, it.x + NOTE_PAD, it.y + NOTE_PAD + i * NOTE_LINE));
  ctx.restore();
}

function paintText(ctx: CanvasRenderingContext2D, it: BoardText, ink: string) {
  ctx.fillStyle = it.c === "ink" ? ink : it.c;
  ctx.font = `${it.size}px sans-serif`;
  ctx.textBaseline = "top";
  it.s.split("\n").forEach((l, i) => ctx.fillText(l, it.x, it.y + i * it.size * 1.25));
}

export function paintItem(ctx: CanvasRenderingContext2D, it: BoardItem, ink: string) {
  if (it.t === "stroke") paint(ctx, it, ink);
  else if (it.t === "shape") paintShape(ctx, it, ink);
  else if (it.t === "note") paintNote(ctx, it);
  else if (it.t === "text") paintText(ctx, it, ink);
  else paintImage(ctx, it);
}
