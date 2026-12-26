import type * as PdfJs from "pdfjs-dist";
import { findInItems, type PdfMatch } from "./pdfSearch.ts";

/**
 * pdf.js is fetched the first time a PDF is opened, not at startup: most
 * sessions never touch one, and it is ~350 KB of script to parse and hold.
 */
let pdfjsLoad: Promise<typeof PdfJs> | null = null;
function pdfjs(): Promise<typeof PdfJs> {
  pdfjsLoad ??= import("pdfjs-dist").then((lib) => {
    lib.GlobalWorkerOptions.workerSrc = "/pdf.worker.min.mjs";
    return lib;
  });
  return pdfjsLoad;
}

/**
 * Long-edge pixel target for a rasterized page. 1568px is the largest edge the
 * vision models make use of — anything bigger is downscaled on their side, so
 * this is "as sharp as the page can usefully get". Normalizing the *long* edge
 * rather than the width also stops landscape pages and slides from being
 * rendered at roughly half the detail of a portrait page.
 */
const TARGET_LONG_EDGE = 1568;
/**
 * Handwritten annotations and small print are thin, high-contrast strokes —
 * exactly what JPEG ringing eats first — so pages are encoded well above the
 * usual photo quality.
 */
const JPEG_QUALITY = 0.95;

/**
 * Open a PDF for on-screen viewing, by URL (the `mzfile` scheme) rather than by
 * bytes: pdf.js fetches it in ranges, so a long document starts drawing without
 * the whole file being read into the window first.
 *
 * It lives here rather than in the viewer so that the worker configuration at
 * the top of this file stays the one place pdf.js is set up.
 */
export async function openPdf(url: string) {
  // A page on another device holds the whole file as a data URL, which its CSP won't let pdf.js fetch.
  const src = url.startsWith("data:") ? { data: Uint8Array.from(atob(url.slice(url.indexOf(",") + 1)), (c) => c.charCodeAt(0)) } : { url };
  return (await pdfjs()).getDocument(src).promise;
}

/**
 * Draw one page into a canvas at `cssWidth`, sharp on a HiDPI screen. Aborting
 * `signal` cancels the draw and resolves quietly: pdf.js refuses a second draw
 * into a canvas while one is still running, so a redraw (zoom, resize) must
 * cancel the one before it. Drawn aside and put in whole, so a page being drawn
 * again sharper keeps what it showed instead of going white.
 */
export async function drawPdfPage(
  doc: PdfJs.PDFDocumentProxy,
  n: number,
  canvas: HTMLCanvasElement,
  cssWidth: number,
  signal?: AbortSignal,
): Promise<void> {
  const page = await doc.getPage(n);
  try {
    if (signal?.aborted) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const base = page.getViewport({ scale: 1 });
    const viewport = page.getViewport({ scale: (cssWidth * dpr) / base.width });
    const aside = document.createElement("canvas");
    aside.width = Math.ceil(viewport.width);
    aside.height = Math.ceil(viewport.height);
    const ctx = aside.getContext("2d");
    if (!ctx) throw new Error("could not create canvas context");
    const task = page.render({ canvasContext: ctx, viewport } as any);
    const cancel = () => task.cancel();
    signal?.addEventListener("abort", cancel);
    try {
      await task.promise;
      if (signal?.aborted) return;
      canvas.width = aside.width;
      canvas.height = aside.height;
      canvas.style.aspectRatio = `${base.width} / ${base.height}`;
      canvas.getContext("2d")?.drawImage(aside, 0, 0);
    } catch (e) {
      if (!signal?.aborted) throw e;
    } finally {
      signal?.removeEventListener("abort", cancel);
      aside.width = aside.height = 0;
    }
  } finally {
    page.cleanup();
  }
}

export type PdfDoc = PdfJs.PDFDocumentProxy;

export interface PdfRenderProgress {
  page: number;
  total: number;
}

/**
 * Expand a page spec written by the model — "3", "1-4,9", "all" — into real,
 * in-range page numbers, deduped and ordered, capped at `max`.
 *
 * Selection is resolved here rather than in Rust because this is the side that
 * knows `numPages`: "all" and a range that runs off the end of the document need
 * the real length, and the backend would otherwise be guessing at it (see
 * `read_pdf` in tools/filesystem.rs).
 */
export function parsePageSpec(spec: string, total: number, max: number): number[] {
  const raw = spec.trim().toLowerCase();
  const wanted: number[] = [];

  if (!raw || raw === "all" || raw === "*") {
    for (let i = 1; i <= total; i++) wanted.push(i);
  } else {
    for (const chunk of raw.split(",")) {
      const part = chunk.trim();
      if (!part) continue;
      const range = part.match(/^(\d+)\s*[-–]\s*(\d+)$/);
      if (range) {
        const from = Math.max(1, Number(range[1]));
        const to = Math.min(total, Number(range[2]));
        for (let i = from; i <= to; i++) wanted.push(i);
        continue;
      }
      // A trailing open range ("5-") reads as "from here to the end".
      const open = part.match(/^(\d+)\s*[-–]$/);
      if (open) {
        for (let i = Math.max(1, Number(open[1])); i <= total; i++) wanted.push(i);
        continue;
      }
      const single = Number(part);
      if (Number.isInteger(single) && single >= 1 && single <= total) wanted.push(single);
    }
  }

  return [...new Set(wanted)].sort((a, b) => a - b).slice(0, max);
}

/** Extract plain text from all pages of a PDF. Returns one block per page separated by headers. */
export async function extractPdfText(
  file: File,
  onProgress?: (p: PdfRenderProgress) => void,
): Promise<string> {
  const buf = await file.arrayBuffer();
  const doc = await (await pdfjs()).getDocument({ data: buf }).promise;
  const pages: string[] = [];

  for (let i = 1; i <= doc.numPages; i++) {
    const page = await doc.getPage(i);
    const content = await page.getTextContent();
    const text = (content.items as any[])
      .filter((item) => "str" in item)
      .map((item) => item.str as string)
      .join(" ")
      .replace(/ {2,}/g, " ")
      .trim();
    pages.push(text);
    onProgress?.({ page: i, total: doc.numPages });
    page.cleanup();
  }

  await doc.destroy();
  return pages
    .map((text, i) => `--- Page ${i + 1} ---\n${text}`)
    .join("\n\n");
}

/** Rasterize one already-loaded page to a base64 JPEG at ~1568px on its long edge. */
async function renderPage(page: PdfJs.PDFPageProxy): Promise<string> {
  return (await renderSized(page)).image;
}

/** A page as a JPEG data URL, with its size in PDF points. */
async function renderSized(page: PdfJs.PDFPageProxy): Promise<{ image: string; width: number; height: number }> {
  const base = page.getViewport({ scale: 1.0 });
  const scale = TARGET_LONG_EDGE / Math.max(base.width, base.height);
  const viewport = page.getViewport({ scale });

  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(viewport.width);
  canvas.height = Math.ceil(viewport.height);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("could not create canvas context");

  await page.render({ canvasContext: ctx, viewport } as any).promise;
  return { image: canvas.toDataURL("image/jpeg", JPEG_QUALITY), width: base.width, height: base.height };
}

/** Plain text of one already-loaded page, whitespace-normalized. */
async function pageText(page: PdfJs.PDFPageProxy): Promise<string> {
  const content = await page.getTextContent();
  return (content.items as any[])
    .filter((item) => "str" in item)
    .map((item) => item.str as string)
    .join(" ")
    .replace(/ {2,}/g, " ")
    .trim();
}

/** Render every page of a PDF to base64-encoded JPEGs at ~1568px on the long edge. */
export async function renderPdfToJpegs(
  file: File,
  onProgress?: (p: PdfRenderProgress) => void,
): Promise<string[]> {
  const buf = await file.arrayBuffer();
  const doc = await (await pdfjs()).getDocument({ data: buf }).promise;
  const out: string[] = [];

  for (let i = 1; i <= doc.numPages; i++) {
    const page = await doc.getPage(i);
    out.push(await renderPage(page));
    onProgress?.({ page: i, total: doc.numPages });
    page.cleanup();
  }
  await doc.destroy();
  return out;
}

export interface PdfReadPage {
  page: number;
  /** Data URL, in image mode. */
  image?: string;
  /** The page's size in PDF points, in image mode. */
  width?: number;
  height?: number;
  /** Extracted page text, in text mode. */
  text?: string;
}

export interface PdfReadResult {
  /** Pages in the whole document, not just the ones returned. */
  pageCount: number;
  pages: PdfReadPage[];
  /** True when the selection was cut short by the per-call cap. */
  truncated: boolean;
}

/**
 * Read selected pages of a PDF on behalf of the backend's `read` tool
 * (1.0). The model names the pages it wants and gets images by default; the
 * document's real page count always comes back, so one cheap read tells it how
 * long the document is and what else there is to ask for.
 */
export async function readPdfPages(
  data: Uint8Array,
  spec: string,
  mode: "images" | "text",
  maxPages: number,
): Promise<PdfReadResult> {
  const doc = await (await pdfjs()).getDocument({ data }).promise;
  try {
    const wanted = parsePageSpec(spec, doc.numPages, maxPages);
    const pages: PdfReadPage[] = [];
    for (const n of wanted) {
      const page = await doc.getPage(n);
      try {
        pages.push(
          mode === "text"
            ? { page: n, text: await pageText(page) }
            : { page: n, ...(await renderSized(page)) },
        );
      } finally {
        page.cleanup();
      }
    }
    // `parsePageSpec` clamps to the cap, so a full-length request of a longer
    // document is the truncation the model needs to be told about.
    const requested = parsePageSpec(spec, doc.numPages, Number.MAX_SAFE_INTEGER);
    return { pageCount: doc.numPages, pages, truncated: requested.length > wanted.length };
  } finally {
    await doc.destroy();
  }
}

/** Every hit for `query` on pages 1..`upTo`, in reading order. Aborting `signal` stops it. */
export async function findInPdf(doc: PdfDoc, query: string, upTo: number, signal?: AbortSignal): Promise<PdfMatch[]> {
  const out: PdfMatch[] = [];
  for (let n = 1; n <= Math.min(upTo, doc.numPages); n++) {
    if (signal?.aborted) break;
    const page = await doc.getPage(n);
    try {
      const { width, height } = page.getViewport({ scale: 1 });
      const content = await page.getTextContent();
      out.push(...findInItems(content.items as any[], query, width, height, n));
    } finally {
      page.cleanup();
    }
  }
  return out;
}
