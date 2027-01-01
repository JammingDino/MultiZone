// A board as SVG (the original's SVG export): the same painting code that draws the canvas draws into this stand-in for a
// canvas 2D context, which writes each filled or stroked path, word and picture as an SVG element. Points are taken
// through the current transform, so curves come out as many short lines, not as SVG arcs.
import { pictureItems } from "@/lib/gridCards";
import { inlineTex, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { mathImage } from "./mathImage";
import { breather, givenUp, paintItem, paintJunctions, paintPaper, paperFill, picturesIn, printBox, startLabels } from "./paint";

type M = [number, number, number, number, number, number]; // a, b, c, d, e, f as DOMMatrix
const mul = (m: M, n: M): M => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const n2 = (v: number) => +v.toFixed(2);

interface State { m: M; fillStyle: string; strokeStyle: string; lineWidth: number; globalAlpha: number; font: string; textAlign: CanvasTextAlign; textBaseline: CanvasTextBaseline; dash: number[]; lineCap: string; lineJoin: string; clip: string; filter: string }

export class SvgCtx {
  out: string[] = [];
  defs: string[] = [];
  s: State = { m: [1, 0, 0, 1, 0, 0], fillStyle: "#000", strokeStyle: "#000", lineWidth: 1, globalAlpha: 1, font: "10px sans-serif", textAlign: "start", textBaseline: "alphabetic", dash: [], lineCap: "butt", lineJoin: "miter", clip: "", filter: "none" };
  stack: State[] = [];
  d = "";
  at: [number, number] | null = null;
  measure = document.createElement("canvas").getContext("2d")!;
  // what the painting code sets and this ignores
  shadowColor = ""; shadowBlur = 0; shadowOffsetY = 0; imageSmoothingQuality = "high";
  canvas = { width: 0, height: 0 };
  direction: CanvasDirection = "ltr"; // paint.ts `say` sets it for one line and puts it back

  get filter() { return this.s.filter; } set filter(v: string) { this.s.filter = v; }
  get fillStyle() { return this.s.fillStyle; } set fillStyle(v: string) { this.s.fillStyle = v; }
  get strokeStyle() { return this.s.strokeStyle; } set strokeStyle(v: string) { this.s.strokeStyle = v; }
  get lineWidth() { return this.s.lineWidth; } set lineWidth(v: number) { this.s.lineWidth = v; }
  get globalAlpha() { return this.s.globalAlpha; } set globalAlpha(v: number) { this.s.globalAlpha = v; }
  get font() { return this.s.font; } set font(v: string) { this.s.font = v; }
  get textAlign() { return this.s.textAlign; } set textAlign(v: CanvasTextAlign) { this.s.textAlign = v; }
  get textBaseline() { return this.s.textBaseline; } set textBaseline(v: CanvasTextBaseline) { this.s.textBaseline = v; }
  get lineCap() { return this.s.lineCap; } set lineCap(v: string) { this.s.lineCap = v; }
  get lineJoin() { return this.s.lineJoin; } set lineJoin(v: string) { this.s.lineJoin = v; }

  save() { this.stack.push({ ...this.s, dash: [...this.s.dash] }); }
  restore() { const s = this.stack.pop(); if (s) this.s = s; }
  setTransform(a: number | DOMMatrix, b = 0, c = 0, d = 1, e = 0, f = 0) { this.s.m = typeof a === "number" ? [a, b, c, d, e, f] : [a.a, a.b, a.c, a.d, a.e, a.f]; }
  getTransform() { const [a, b, c, d, e, f] = this.s.m; return new DOMMatrix([a, b, c, d, e, f]); }
  transform(a: number, b: number, c: number, d: number, e: number, f: number) { this.s.m = mul(this.s.m, [a, b, c, d, e, f]); }
  translate(x: number, y: number) { this.transform(1, 0, 0, 1, x, y); }
  scale(x: number, y: number) { this.transform(x, 0, 0, y, 0, 0); }
  rotate(a: number) { const [c, s] = [Math.cos(a), Math.sin(a)]; this.transform(c, s, -s, c, 0, 0); }
  setLineDash(d: number[]) { this.s.dash = [...d]; }
  getLineDash() { return this.s.dash; }
  measureText(t: string) { this.measure.font = this.s.font; return this.measure.measureText(t); }

  protected pt(x: number, y: number): [number, number] { const m = this.s.m; return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]; }
  protected get k() { const m = this.s.m; return Math.sqrt(Math.abs(m[0] * m[3] - m[1] * m[2])) || 1; }
  beginPath() { this.d = ""; this.at = null; }
  moveTo(x: number, y: number) { const [a, b] = this.pt(x, y); this.d += `M${n2(a)} ${n2(b)}`; this.at = [x, y]; }
  lineTo(x: number, y: number) { if (!this.at) { this.moveTo(x, y); return; } const [a, b] = this.pt(x, y); this.d += `L${n2(a)} ${n2(b)}`; this.at = [x, y]; }
  closePath() { this.d += "Z"; }
  quadraticCurveTo(cx: number, cy: number, x: number, y: number) {
    const [x0, y0] = this.at ?? [cx, cy];
    for (let i = 1; i <= 12; i++) { const t = i / 12, u = 1 - t; this.lineTo(u * u * x0 + 2 * u * t * cx + t * t * x, u * u * y0 + 2 * u * t * cy + t * t * y); }
  }
  bezierCurveTo(c1x: number, c1y: number, c2x: number, c2y: number, x: number, y: number) {
    const [x0, y0] = this.at ?? [c1x, c1y];
    for (let i = 1; i <= 16; i++) { const t = i / 16, u = 1 - t; this.lineTo(u ** 3 * x0 + 3 * u * u * t * c1x + 3 * u * t * t * c2x + t ** 3 * x, u ** 3 * y0 + 3 * u * u * t * c1y + 3 * u * t * t * c2y + t ** 3 * y); }
  }
  ellipse(cx: number, cy: number, rx: number, ry: number, rot: number, a0: number, a1: number, ccw = false) {
    let sweep = a1 - a0;
    if (!ccw && sweep < 0) sweep += 2 * Math.PI; if (ccw && sweep > 0) sweep -= 2 * Math.PI;
    if (Math.abs(a1 - a0) >= 2 * Math.PI - 1e-9) sweep = ccw ? -2 * Math.PI : 2 * Math.PI;
    const n = Math.max(16, Math.ceil((Math.abs(sweep) * Math.max(rx, ry) * this.k) / 3)), [c, s] = [Math.cos(rot), Math.sin(rot)];
    for (let i = 0; i <= Math.min(n, 720); i++) {
      const t = a0 + (sweep * i) / Math.min(n, 720), [ex, ey] = [rx * Math.cos(t), ry * Math.sin(t)];
      this.lineTo(cx + ex * c - ey * s, cy + ex * s + ey * c);
    }
  }
  arc(cx: number, cy: number, r: number, a0: number, a1: number, ccw = false) { this.ellipse(cx, cy, r, r, 0, a0, a1, ccw); }
  rect(x: number, y: number, w: number, h: number) { this.moveTo(x, y); this.lineTo(x + w, y); this.lineTo(x + w, y + h); this.lineTo(x, y + h); this.closePath(); }
  roundRect(x: number, y: number, w: number, h: number, r: number | number[] = 0) {
    const q = Math.min(Math.abs(Array.isArray(r) ? r[0] ?? 0 : r), Math.abs(w) / 2, Math.abs(h) / 2);
    if (!q) { this.rect(x, y, w, h); return; }
    this.moveTo(x + q, y); this.lineTo(x + w - q, y); this.arc(x + w - q, y + q, q, -Math.PI / 2, 0); this.lineTo(x + w, y + h - q); this.arc(x + w - q, y + h - q, q, 0, Math.PI / 2);
    this.lineTo(x + q, y + h); this.arc(x + q, y + h - q, q, Math.PI / 2, Math.PI); this.lineTo(x, y + q); this.arc(x + q, y + q, q, Math.PI, Math.PI * 1.5); this.closePath();
  }
  private get faint() { return this.s.globalAlpha < 1 ? ` opacity="${n2(this.s.globalAlpha)}"` : ""; }
  private attrs() { return `${this.faint}${this.s.clip ? ` clip-path="url(#${this.s.clip})"` : ""}`; }
  /** An element with a transform of its own, clipped: the clip goes round it, or it would be moved by that transform as well. */
  private clipped(el: string) { this.out.push(this.s.clip ? `<g clip-path="url(#${this.s.clip})">${el}</g>` : el); }
  fill() {
    if (!this.d) return;
    const shadow = this.shadowColor && this.shadowColor !== "transparent" ? ` style="filter:drop-shadow(0 ${n2(this.shadowOffsetY)}px ${n2(this.shadowBlur / 2)}px ${esc(this.shadowColor)})"` : ""; // a sticky note's
    this.out.push(`<path d="${this.d}" fill="${esc(this.s.fillStyle)}"${shadow}${this.attrs()}/>`);
  }
  stroke() {
    if (!this.d) return;
    const k = this.k, dash = this.s.dash.length ? ` stroke-dasharray="${this.s.dash.map((v) => n2(v * k)).join(" ")}"` : "";
    this.out.push(`<path d="${this.d}" fill="none" stroke="${esc(this.s.strokeStyle)}" stroke-width="${n2(this.s.lineWidth * k)}" stroke-linecap="${this.s.lineCap}" stroke-linejoin="${this.s.lineJoin}"${dash}${this.attrs()}/>`);
  }
  clip() { const id = `c${this.defs.length}`; this.defs.push(`<clipPath id="${id}"><path d="${this.d}"/></clipPath>`); this.s.clip = id; }
  fillRect(x: number, y: number, w: number, h: number) { const d = this.d; this.beginPath(); this.rect(x, y, w, h); this.fill(); this.d = d; }
  strokeRect(x: number, y: number, w: number, h: number) { const d = this.d; this.beginPath(); this.rect(x, y, w, h); this.stroke(); this.d = d; }
  clearRect() { /* an export starts empty */ }
  fillText(t: string, x: number, y: number) {
    const up = (base: CanvasTextBaseline) => { this.measure.font = this.s.font; this.measure.textBaseline = base; return this.measure.measureText("x").fontBoundingBoxAscent; };
    const [a, b, c, d, e, f] = mul(this.s.m, [1, 0, 0, 1, x, y + up("alphabetic") - up(this.s.textBaseline)]); // set on its letters' baseline: what "top" means differs between a canvas and SVG
    const rtl = this.direction === "rtl", right = this.s.textAlign === "right" || this.s.textAlign === "end";
    const anchor = this.s.textAlign === "center" ? "middle" : right !== rtl ? "end" : "start"; // a line that runs right to left starts at its right
    this.clipped(`<text transform="matrix(${[a, b, c, d, e, f].map((v) => +v.toFixed(4)).join(" ")})" style="font:${esc(this.s.font)}" text-anchor="${anchor}"${rtl ? ' direction="rtl"' : ""} fill="${esc(this.s.fillStyle)}"${this.faint} xml:space="preserve">${esc(t)}</text>`);
  }
  drawImage(img: CanvasImageSource, ...v: number[]) {
    const [x, y, w, h] = v.length >= 8 ? v.slice(4, 8) : v.length >= 4 ? v : [v[0]!, v[1]!, (img as HTMLImageElement).width, (img as HTMLImageElement).height];
    const filtered = this.s.filter !== "none"; // a PDF page on a dark board: turned dark in its own pixels, as SVG viewers differ on filters
    let href = img instanceof HTMLImageElement && !filtered ? img.src : "";
    if (!href || v.length >= 8) { // a canvas, part of a picture (a crop) or a filtered one: as a PNG of what is drawn
      const c = document.createElement("canvas"), g = c.getContext("2d")!;
      const own = img as HTMLImageElement, [sw, sh] = !filtered ? [w! * this.k, h! * this.k] : v.length >= 8 ? [v[2]!, v[3]!] : [own.naturalWidth || own.width, own.naturalHeight || own.height];
      c.width = Math.max(1, Math.round(Math.abs(sw))); c.height = Math.max(1, Math.round(Math.abs(sh)));
      g.filter = this.s.filter;
      try { if (v.length >= 8) g.drawImage(img, v[0]!, v[1]!, v[2]!, v[3]!, 0, 0, c.width, c.height); else g.drawImage(img, 0, 0, c.width, c.height); href = c.toDataURL("image/png"); } catch { return; }
    }
    const [a, b, c, d, e, f] = this.s.m;
    this.clipped(`<image transform="matrix(${[a, b, c, d, e, f].map((q) => +q.toFixed(4)).join(" ")})" x="${n2(x!)}" y="${n2(y!)}" width="${n2(w!)}" height="${n2(h!)}" href="${esc(href)}" preserveAspectRatio="none"${this.faint}/>`);
  }
}

/** The items as an SVG document, `margin` round them (or exactly `box`); null when there is nothing to draw. */
export async function boardSvg(items: BoardItem[], background: string | null, ink: string, units: Units, box?: [number, number, number, number], margin = 24, paper: BoardPaper = "plain", stop?: () => boolean): Promise<string | null> {
  items = pictureItems(items);
  const b = box ?? printBox(items);
  if (!b) return null;
  await picturesIn(items);
  const m = box ? 0 : margin, [x0, y0, w, h] = [b[0] - m, b[1] - m, b[2] - b[0] + 2 * m, b[3] - b[1] + 2 * m];
  const ctx = new SvgCtx(), c = ctx as unknown as CanvasRenderingContext2D;
  paperFill.c = background ?? "";
  ctx.setTransform(1, 0, 0, 1, -x0, -y0);
  ctx.lineCap = ctx.lineJoin = "round";
  if (background) paintPaper(c, paper, { x: -x0, y: -y0, z: 1 }, w, h, ink); // "Background: Paper" brings the paper's lines or dots
  const breathe = breather(stop);
  const maths = items.flatMap((it) => { const t = it.t === "math" ? it : inlineTex(it); return t ? [[it, t] as const] : []; });
  const typeset = new Set(maths.map(([it]) => it));
  startLabels(true);
  try {
    for (const s of items) if (s.t === "stroke" && s.e) { paintItem(c, s, ink, units); await breathe(); }
    for (const s of items) if (!(s.t === "stroke" && s.e) && (s.t === "note" || !typeset.has(s))) { paintItem(c, s, ink, units); await breathe(); }
    paintJunctions(c, items, ink);
  } finally { startLabels(false); }
  for (const [, t] of maths) { givenUp(stop); const pic = await mathImage(t, ink); if (pic) ctx.drawImage(pic.img, t.x, t.y, pic.w, pic.h); }
  givenUp(stop);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${n2(w)}" height="${n2(h)}" viewBox="0 0 ${n2(w)} ${n2(h)}">${ctx.defs.length ? `<defs>${ctx.defs.join("")}</defs>` : ""}${background ? `<rect width="100%" height="100%" fill="${esc(background)}"/>` : ""}${ctx.out.join("")}</svg>`;
}
