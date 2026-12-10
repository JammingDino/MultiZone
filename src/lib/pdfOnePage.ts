export interface PdfPage { jpeg: Uint8Array; pxW: number; pxH: number; wPt: number; hPt: number }

/**
 * A PDF with one JPEG a page, each page the size of its picture (in points). Enough to hand a board, or a frame of it, to
 * a printer or a colleague; the text in it is a picture, not selectable.
 */
export function pdfPages(pages: PdfPage[]): Uint8Array {
  const enc = new TextEncoder(), parts: Uint8Array[] = [], offs: number[] = [];
  let len = 0;
  const push = (b: Uint8Array | string) => { const u = typeof b === "string" ? enc.encode(b) : b; parts.push(u); len += u.length; };
  const obj = (n: number, body: string | Uint8Array[]) => { offs[n] = len; push(`${n} 0 obj\n`); if (typeof body === "string") push(body); else body.forEach(push); push("\nendobj\n"); };
  // objects: 1 catalog, 2 pages, then per page: page, image, contents
  const first = (i: number) => 3 + i * 3;
  push("%PDF-1.4\n");
  obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
  obj(2, `<< /Type /Pages /Kids [${pages.map((_, i) => `${first(i)} 0 R`).join(" ")}] /Count ${pages.length} >>`);
  pages.forEach((p, i) => {
    const content = `q ${p.wPt} 0 0 ${p.hPt} 0 0 cm /Im0 Do Q`;
    obj(first(i), `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${p.wPt} ${p.hPt}] /Resources << /XObject << /Im0 ${first(i) + 1} 0 R >> >> /Contents ${first(i) + 2} 0 R >>`);
    obj(first(i) + 1, [enc.encode(`<< /Type /XObject /Subtype /Image /Width ${p.pxW} /Height ${p.pxH} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${p.jpeg.length} >>\nstream\n`), p.jpeg, enc.encode("\nendstream")]);
    obj(first(i) + 2, `<< /Length ${content.length} >>\nstream\n${content}\nendstream`);
  });
  const n = 3 + pages.length * 3, xref = len;
  push(`xref\n0 ${n}\n0000000000 65535 f \n${Array.from({ length: n - 1 }, (_, k) => String(offs[k + 1]).padStart(10, "0") + " 00000 n \n").join("")}trailer\n<< /Size ${n} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`);
  const out = new Uint8Array(len);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

/** One picture on one page. */
export const pdfWithJpeg = (jpeg: Uint8Array, pxW: number, pxH: number, wPt: number, hPt: number) => pdfPages([{ jpeg, pxW, pxH, wPt, hPt }]);
