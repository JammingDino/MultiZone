// A board as a vector PDF (the original's exportpdf.js): the same painting code draws into this stand-in for a canvas,
// which writes PDF path, text and image operators. Paths come from SvgCtx (curves as short lines); words are set in the
// PDF's own Helvetica or Times, so they stay sharp and can be selected; pictures and typeset maths are embedded images.
import { pictureItems } from "@/lib/gridCards";
import { inlineTex, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { mathImage } from "./mathImage";
import { breather, givenUp, paintItem, paintJunctions, paintPaper, paperFill, picturesIn, startLabels } from "./paint";
import { SvgCtx } from "./svgCtx";

const f2 = (v: number) => +v.toFixed(2);
const PT = 0.75; // points in a board unit (a CSS px)
type M = [number, number, number, number, number, number];
const mul = (m: M, n: M): M => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
const FOREIGN = /[^\x20-\x7e\xa0-\xff\u2212\u2013\u2018\u2019\u201c\u201d\u2026]/; // what the PDF's own fonts have no letter for
/** A word in the PDF's WinAnsi encoding: Latin-1 as it is, a few signs swapped (the rest is drawn as a picture, see `fillText`). */
const winAnsi = (t: string) => t.replace(/[−–]/g, "-").replace(/[‘’]/g, "'").replace(/[“”]/g, '"').replace(/…/g, "...").replace(/[^\x20-\x7e\xa0-\xff]/g, "?").replace(/[\\()]/g, (c) => `\\${c}`).replace(/[\xa0-\xff]/g, (c) => `\\${c.charCodeAt(0).toString(8)}`);

interface Img { w: number; h: number; rgb: Uint8Array; alpha: Uint8Array | null }

class PdfCtx extends SvgCtx {
  ops: string[] = [];
  imgs: Img[] = [];
  alphas = new Map<string, string>();
  fonts = new Set<string>();
  path = "";
  rgb = document.createElement("canvas").getContext("2d")!;
  constructor(private H: number, private dpi = 200) { super(); }

  override save() { super.save(); this.ops.push("q"); }
  override restore() { super.restore(); this.ops.push("Q"); }
  override beginPath() { super.beginPath(); this.path = ""; }
  private dev(x: number, y: number) { const [a, b] = this.pt(x, y); return `${f2(a)} ${f2(this.H - b)}`; }
  override moveTo(x: number, y: number) { super.moveTo(x, y); this.path += `${this.dev(x, y)} m `; }
  override lineTo(x: number, y: number) { if (!this.at) { this.moveTo(x, y); return; } super.lineTo(x, y); this.path += `${this.dev(x, y)} l `; }
  override closePath() { super.closePath(); this.path += "h "; }
  /** A CSS colour as PDF r g b and its alpha. */
  private colour(c: string): [string, number] | null {
    this.rgb.fillStyle = "#000"; this.rgb.fillStyle = c;
    const v = String(this.rgb.fillStyle);
    if (v.startsWith("#")) return [[1, 3, 5].map((i) => f2(parseInt(v.slice(i, i + 2), 16) / 255)).join(" "), 1];
    const m = /rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/.exec(v);
    return m ? [[m[1], m[2], m[3]].map((n) => f2(+n! / 255)).join(" "), m[4] === undefined ? 1 : +m[4]] : null;
  }
  private gs(a: number) { // opacity, as an ExtGState
    const k = f2(Math.max(0, Math.min(1, a)));
    if (k >= 1) return "";
    if (!this.alphas.has(String(k))) this.alphas.set(String(k), `/GS${this.alphas.size}`);
    return `${this.alphas.get(String(k))} gs `;
  }
  override fill() {
    const c = this.colour(this.s.fillStyle);
    if (!this.path || !c || c[1] * this.s.globalAlpha <= 0) return;
    this.ops.push(`q ${this.gs(c[1] * this.s.globalAlpha)}${c[0]} rg ${this.path}f Q`);
  }
  override stroke() {
    const c = this.colour(this.s.strokeStyle);
    if (!this.path || !c || c[1] * this.s.globalAlpha <= 0) return;
    const k = this.k, cap = { butt: 0, round: 1, square: 2 }[this.s.lineCap] ?? 0, join = { miter: 0, round: 1, bevel: 2 }[this.s.lineJoin] ?? 0;
    const dash = this.s.dash.length ? `[${this.s.dash.map((v) => f2(v * k)).join(" ")}] 0 d ` : "";
    this.ops.push(`q ${this.gs(c[1] * this.s.globalAlpha)}${c[0]} RG ${f2(this.s.lineWidth * k)} w ${cap} J ${join} j ${dash}${this.path}S Q`);
  }
  override fillRect(x: number, y: number, w: number, h: number) { const p = this.path; super.fillRect(x, y, w, h); this.path = p; }
  override strokeRect(x: number, y: number, w: number, h: number) { const p = this.path; super.strokeRect(x, y, w, h); this.path = p; }
  override clip() { if (this.path) this.ops.push(`${this.path}W n`); }
  override fillText(t: string, x: number, y: number) {
    const c = this.colour(this.s.fillStyle);
    if (!c || !t) return;
    const size = +(/([\d.]+)px/.exec(this.s.font)?.[1] ?? 10), serif = /\bserif\b/.test(this.s.font) && !/sans-serif/.test(this.s.font);
    const bold = /\b(bold|[6-9]00)\b/.test(this.s.font), italic = /\bitalic\b/.test(this.s.font);
    const font = serif ? (bold ? (italic ? "Times-BoldItalic" : "Times-Bold") : italic ? "Times-Italic" : "Times-Roman") : bold ? (italic ? "Helvetica-BoldOblique" : "Helvetica-Bold") : italic ? "Helvetica-Oblique" : "Helvetica";
    this.fonts.add(font);
    const w = this.measureText(t).width, al = this.s.textAlign, bl = this.s.textBaseline;
    const dx = al === "center" ? -w / 2 : al === "right" || al === "end" ? -w : 0;
    const dy = bl === "top" || bl === "hanging" ? size * 0.8 : bl === "middle" ? size * 0.32 : bl === "bottom" || bl === "ideographic" ? -size * 0.22 : 0;
    if (FOREIGN.test(t)) { // 漢字, Ω, an emoji: set by the window's own fonts and put in as a picture, as it is on the board
      const k = (this.k * this.dpi) / 72, pad = size * 0.3, W = w + 2 * pad, H = size * 1.8, p = document.createElement("canvas"), g = p.getContext("2d")!;
      p.width = Math.max(1, Math.min(4096, Math.ceil(W * k))); p.height = Math.max(1, Math.min(4096, Math.ceil(H * k)));
      g.scale(p.width / W, p.height / H); g.font = this.s.font; g.fillStyle = this.s.fillStyle; g.textAlign = "left"; g.direction = this.direction; g.fillText(t, pad, size * 1.3);
      this.drawImage(p, x + dx - pad, y + dy - size * 1.3, W, H);
      return;
    }
    const m = mul(mul([1, 0, 0, -1, 0, this.H], this.s.m as M), [size, 0, 0, -size, x + dx, y + dy]);
    this.ops.push(`q ${this.gs(c[1] * this.s.globalAlpha)}${c[0]} rg BT /${font.replace(/-/g, "")} 1 Tf ${m.map((v) => +v.toFixed(4)).join(" ")} Tm (${winAnsi(t)}) Tj ET Q`);
  }
  override drawImage(img: CanvasImageSource, ...v: number[]) {
    const [x, y, w, h] = v.length >= 8 ? v.slice(4, 8) : v.length >= 4 ? v : [v[0]!, v[1]!, (img as HTMLImageElement).width, (img as HTMLImageElement).height];
    const k = (this.k * this.dpi) / 72; // the export's dpi on the page
    const c = document.createElement("canvas"), g = c.getContext("2d")!;
    c.width = Math.max(1, Math.min(4096, Math.round(Math.abs(w! * k)))); c.height = Math.max(1, Math.min(4096, Math.round(Math.abs(h! * k))));
    try { if (v.length >= 8) g.drawImage(img, v[0]!, v[1]!, v[2]!, v[3]!, 0, 0, c.width, c.height); else g.drawImage(img, 0, 0, c.width, c.height); } catch { return; }
    let data: Uint8ClampedArray;
    try { data = g.getImageData(0, 0, c.width, c.height).data; } catch { return; } // a picture from elsewhere that taints the canvas
    const n = c.width * c.height, rgb = new Uint8Array(n * 3), alpha = new Uint8Array(n);
    let clear = false;
    for (let i = 0; i < n; i++) { rgb[i * 3] = data[i * 4]!; rgb[i * 3 + 1] = data[i * 4 + 1]!; rgb[i * 3 + 2] = data[i * 4 + 2]!; alpha[i] = data[i * 4 + 3]!; if (alpha[i]! < 255) clear = true; }
    this.imgs.push({ w: c.width, h: c.height, rgb, alpha: clear ? alpha : null });
    const m = mul(mul([1, 0, 0, -1, 0, this.H], this.s.m as M), [w!, 0, 0, -h!, x!, y! + h!]);
    this.ops.push(`q ${this.gs(this.s.globalAlpha)}${m.map((q) => +q.toFixed(4)).join(" ")} cm /Im${this.imgs.length - 1} Do Q`);
  }
}

const squeeze = async (s: ReadableStream) => new Uint8Array(await new Response(s.pipeThrough(new CompressionStream("deflate"))).arrayBuffer());
const deflate = (b: Uint8Array) => squeeze(new Blob([b as BlobPart]).stream());
/** A page's operators, compressed four million letters at a time (smaller pieces were far slower) with a turn for the screen between: a big board's are hundreds of megabytes. */
function deflateLines(lines: string[], stop?: () => boolean) {
  const enc = new TextEncoder();
  let i = 0;
  return squeeze(new ReadableStream<Uint8Array>({
    async pull(c) {
      await new Promise((ok) => setTimeout(ok));
      givenUp(stop);
      let s = "";
      while (i < lines.length && s.length < 1 << 22) s += `${lines[i++]}\n`;
      c.enqueue(enc.encode(s));
      if (i >= lines.length) c.close();
    },
  }));
}

export interface PdfSheet { items: BoardItem[]; box: [number, number, number, number]; /** the page in points, when fitted to paper; the box at its own size when absent */ paper?: [number, number] }

/** Where a sheet's box lands on its page, in points: the page's size, the box's scale and its corner (centred; a fitted one keeps half an inch round it). */
export function pageFit({ box, paper }: Pick<PdfSheet, "box" | "paper">) {
  const [bw, bh] = [(box[2] - box[0]) * PT, (box[3] - box[1]) * PT], [W, H] = paper ?? [bw, bh], z = paper ? Math.min((W - 36) / bw, (H - 36) / bh) : 1;
  return { W, H, z, x: (W - bw * z) / 2, y: (H - bh * z) / 2 };
}

/** The sheets as one vector PDF: each its own page, the drawing at actual size (1 px = 0.75 pt) or fitted to `paper`, centred. */
export async function boardPdf(sheets: PdfSheet[], look: { paper: BoardPaper; background: string; ink: string; units: Units; dpi?: number; stop?: () => boolean }): Promise<Uint8Array> {
  sheets = sheets.map((s) => ({ ...s, items: pictureItems(s.items) }));
  const enc = new TextEncoder(), objs: (string | Uint8Array[])[] = [], add = (o: string | Uint8Array[]) => (objs.push(o), objs.length);
  const pagesId = 2, kids: number[] = [];
  objs.push("<< /Type /Catalog /Pages 2 0 R >>", ""); // 1, and 2 filled in at the end
  for (const s of sheets) {
    givenUp(look.stop);
    await picturesIn(s.items);
    const { W, H, z, x: ox, y: oy } = pageFit(s);
    const ctx = new PdfCtx(H, look.dpi ?? 200), c = ctx as unknown as CanvasRenderingContext2D, k = PT * z;
    paperFill.c = look.background === "transparent" ? "" : look.background;
    if (look.background && look.background !== "transparent") { ctx.fillStyle = look.background; ctx.fillRect(0, 0, W, H); }
    ctx.setTransform(k, 0, 0, k, ox - s.box[0] * k, oy - s.box[1] * k);
    ctx.lineCap = ctx.lineJoin = "round";
    ctx.save(); ctx.beginPath(); ctx.rect(s.box[0], s.box[1], s.box[2] - s.box[0], s.box[3] - s.box[1]); ctx.clip();
    paintPaper(c, look.paper, { x: ox - s.box[0] * k, y: oy - s.box[1] * k, z: k }, W, H, look.ink);
    const breathe = breather(look.stop);
    const maths = s.items.flatMap((it) => { const t = it.t === "math" ? it : inlineTex(it); return t ? [[it, t] as const] : []; }), typeset = new Set(maths.map(([it]) => it));
    startLabels(true);
    try {
      for (const it of s.items) if (it.t === "stroke" && it.e) { paintItem(c, it, look.ink, look.units); await breathe(); }
      for (const it of s.items) if (!(it.t === "stroke" && it.e) && (it.t === "note" || !typeset.has(it))) { paintItem(c, it, look.ink, look.units); await breathe(); }
      paintJunctions(c, s.items, look.ink);
    } finally { startLabels(false); }
    for (const [, t] of maths) { givenUp(look.stop); const pic = await mathImage(t, look.ink); if (pic) ctx.drawImage(pic.img, t.x, t.y, pic.w, pic.h); }
    ctx.restore();
    const content = await deflateLines(ctx.ops, look.stop);
    const res: string[] = [];
    const imgIds = [];
    for (const im of ctx.imgs) {
      givenUp(look.stop);
      const smask = im.alpha ? add([enc.encode(`<< /Type /XObject /Subtype /Image /Width ${im.w} /Height ${im.h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length `), ...(await (async () => { const d = await deflate(im.alpha!); return [enc.encode(`${d.length} >>\nstream\n`), d, enc.encode("\nendstream")]; })())]) : 0;
      const d = await deflate(im.rgb);
      imgIds.push(add([enc.encode(`<< /Type /XObject /Subtype /Image /Width ${im.w} /Height ${im.h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode${smask ? ` /SMask ${smask} 0 R` : ""} /Length ${d.length} >>\nstream\n`), d, enc.encode("\nendstream")]));
    }
    if (imgIds.length) res.push(`/XObject << ${imgIds.map((id, i) => `/Im${i} ${id} 0 R`).join(" ")} >>`);
    if (ctx.fonts.size) res.push(`/Font << ${[...ctx.fonts].map((f) => `/${f.replace(/-/g, "")} << /Type /Font /Subtype /Type1 /BaseFont /${f} /Encoding /WinAnsiEncoding >>`).join(" ")} >>`);
    if (ctx.alphas.size) res.push(`/ExtGState << ${[...ctx.alphas].map(([a, n]) => `${n} << /ca ${a} /CA ${a} >>`).join(" ")} >>`);
    const cid = add([enc.encode(`<< /Length ${content.length} /Filter /FlateDecode >>\nstream\n`), content, enc.encode("\nendstream")]);
    kids.push(add(`<< /Type /Page /Parent ${pagesId} 0 R /MediaBox [0 0 ${f2(W)} ${f2(H)}] /Resources << ${res.join(" ")} >> /Contents ${cid} 0 R >>`));
  }
  objs[1] = `<< /Type /Pages /Kids [${kids.map((k) => `${k} 0 R`).join(" ")}] /Count ${kids.length} >>`;
  const parts: Uint8Array[] = [], offs: number[] = [];
  let len = 0;
  const push = (b: Uint8Array | string) => { const u = typeof b === "string" ? enc.encode(b) : b; parts.push(u); len += u.length; };
  push("%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
  objs.forEach((o, i) => { offs[i + 1] = len; push(`${i + 1} 0 obj\n`); if (typeof o === "string") push(o); else o.forEach(push); push("\nendobj\n"); });
  const xref = len, n = objs.length + 1;
  push(`xref\n0 ${n}\n0000000000 65535 f \n${offs.slice(1).map((o) => String(o).padStart(10, "0") + " 00000 n \n").join("")}trailer\n<< /Size ${n} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`);
  const out = new Uint8Array(len);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

/** Paper sizes in points, portrait; a sheet wider than tall turns them. */
export const PAPER_PT: Record<string, [number, number]> = { a4: [595.28, 841.89], a3: [841.89, 1190.55], letter: [612, 792] };
