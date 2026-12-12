// The original's export dialog (exportdlg.js): a look at the export first, with what goes in and the format beside it,
// then Save, which asks where. PDF (a sheet for each page, or one for the area), PNG, or SVG (vector, from the same painting).
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { unionBox, type Box, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { pdfPages } from "@/lib/pdfOnePage";
import { saveBytesFile } from "@/lib/saveFile";
import { plainError } from "@/lib/errors";
import { boardPng } from "./exportPng";
import { boardSvg } from "./svgCtx";

type Format = "pdf" | "png" | "svg";
type Area = "board" | "page" | "selection" | "view";
export interface ExportHost {
  pages: BoardItem[][]; current: number; selection: BoardItem[]; view: Box; title: string;
  paper: BoardPaper; background: string; ink: string; units: Units;
}
const PAD = 24;
const padded = (b: Box): Box => [b[0] - PAD, b[1] - PAD, b[2] + PAD, b[3] + PAD];

/** What an area holds: each sheet's items and the box it covers. */
export function sheetsOf(h: ExportHost, area: Area): { items: BoardItem[]; box: Box }[] {
  const one = (items: BoardItem[], box = unionBox(items)) => (box && items.length ? [{ items, box: area === "view" ? box : padded(box) }] : []);
  if (area === "board") return h.pages.flatMap((p) => one(p));
  if (area === "selection") return one(h.selection);
  if (area === "view") return one(h.pages[h.current]!.filter((it) => { const b = unionBox([it]); return !!b && b[2] >= h.view[0] && b[0] <= h.view[2] && b[3] >= h.view[1] && b[1] <= h.view[3]; }), h.view);
  return one(h.pages[h.current]!);
}

export function ExportDialog({ host, onClose, say }: { host: ExportHost; onClose: () => void; say: (m: string) => void }) {
  const [format, setFormat] = useState<Format>("pdf");
  const [area, setArea] = useState<Area>(host.selection.length ? "selection" : host.pages.length > 1 ? "board" : "page");
  const [clear, setClear] = useState(false);
  const [name, setName] = useState(host.title.replace(/[^\w\- ]+/g, "").trim() || "board");
  const [preview, setPreview] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const usable = area === "board" && format !== "pdf" ? "page" : area; // one picture is one page
  const sheets = sheetsOf(host, usable);
  const bg = clear && format !== "pdf" ? "transparent" : host.background;

  useEffect(() => { // the first sheet as it will come out
    let url: string | null = null, gone = false;
    const s = sheets[0];
    if (!s) { setPreview(null); return; }
    void (format === "svg"
      ? boardSvg(s.items, clear ? null : host.background, host.ink, host.units, s.box).then((t) => t && new Blob([t], { type: "image/svg+xml" }))
      : boardPng(s.items, host.paper, bg, host.ink, host.units, { box: s.box, maxSide: 720 })
    ).then((b) => { if (b && !gone) setPreview((url = URL.createObjectURL(b))); }).catch(() => undefined);
    return () => { gone = true; if (url) URL.revokeObjectURL(url); };
  }, [format, usable, clear]); // eslint-disable-line react-hooks/exhaustive-deps -- the board does not change under the open dialog

  const save = async () => {
    if (!sheets.length) return;
    setBusy(true);
    try {
      let ok = false;
      if (format === "svg") {
        const s = sheets[0]!, svg = await boardSvg(s.items, clear ? null : host.background, host.ink, host.units, s.box);
        ok = !!svg && (await saveBytesFile(`${name}.svg`, new TextEncoder().encode(svg), [{ name: "SVG", extensions: ["svg"] }]));
      } else if (format === "png") {
        const s = sheets[0]!, png = await boardPng(s.items, host.paper, bg, host.ink, host.units, { box: s.box, maxSide: 3200 });
        ok = !!png && (await saveBytesFile(`${name}.png`, new Uint8Array(await png.arrayBuffer()), [{ name: "PNG", extensions: ["png"] }]));
      } else {
        const out = [];
        for (const s of sheets) {
          const png = await boardPng(s.items, host.paper, host.background, host.ink, host.units, { box: s.box, maxSide: 2400 });
          if (!png) continue;
          const bmp = await createImageBitmap(png), c = document.createElement("canvas");
          c.width = bmp.width; c.height = bmp.height;
          const g = c.getContext("2d")!; g.fillStyle = "#fff"; g.fillRect(0, 0, c.width, c.height); g.drawImage(bmp, 0, 0);
          const jpg = await new Promise<Blob | null>((r) => c.toBlob(r, "image/jpeg", 0.9));
          if (jpg) out.push({ jpeg: new Uint8Array(await jpg.arrayBuffer()), pxW: c.width, pxH: c.height, wPt: +((s.box[2] - s.box[0]) * 0.75).toFixed(2), hPt: +((s.box[3] - s.box[1]) * 0.75).toFixed(2) });
        }
        ok = !!out.length && (await saveBytesFile(`${name}.pdf`, pdfPages(out), [{ name: "PDF", extensions: ["pdf"] }]));
      }
      if (ok) { say("Saved"); onClose(); }
    } catch (e) { say(`Could not save: ${plainError(e)}`); } finally { setBusy(false); }
  };

  const seg = (on: boolean) => `rounded px-2 py-0.5 ${on ? "bg-[var(--color-accent)] text-[var(--color-accent-text,#fff)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`;
  const areas: [Area, string, boolean][] = [["board", "Every page", format === "pdf" && host.pages.length > 1], ["page", "This page", true], ["selection", "Selection", host.selection.length > 0], ["view", "On screen", true]];
  return (
    <div role="dialog" aria-label="Export" className="pointer-events-auto absolute inset-0 z-30 flex items-center justify-center bg-black/40 p-4" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); }}>
      <div className="flex max-h-full w-[min(44rem,100%)] flex-col gap-2 overflow-auto rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-3 text-xs shadow-xl sm:flex-row">
        <div className="flex min-h-40 flex-1 items-center justify-center rounded-lg border border-[var(--color-border)] p-2" style={{ background: "repeating-conic-gradient(#8882 0 25%, transparent 0 50%) 0 0 / 16px 16px" }}>
          {preview ? <img src={preview} alt="What will be saved" className="max-h-80 max-w-full object-contain shadow" /> : <span className="text-[var(--color-text-muted)]">{sheets.length ? "Drawing the preview…" : "Nothing to export here."}</span>}
        </div>
        <div className="flex w-full flex-col gap-2 sm:w-56">
          <div className="flex items-center"><h3 className="flex-1 text-sm font-medium">Export</h3><button type="button" aria-label="Close" onClick={onClose} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><X size={14} /></button></div>
          <div role="radiogroup" aria-label="Format" className="flex gap-1">{(["pdf", "png", "svg"] as Format[]).map((f) => <button key={f} type="button" role="radio" aria-checked={format === f} onClick={() => setFormat(f)} className={seg(format === f)}>{f.toUpperCase()}</button>)}</div>
          <div role="radiogroup" aria-label="What goes in" className="flex flex-wrap gap-1">{areas.map(([a, label, on]) => <button key={a} type="button" role="radio" aria-checked={usable === a} disabled={!on} onClick={() => setArea(a)} className={`${seg(usable === a)} disabled:opacity-40`}>{label}</button>)}</div>
          {format !== "pdf" && <label className="flex items-center gap-1.5"><input type="checkbox" checked={clear} onChange={(e) => setClear(e.target.checked)} /> Transparent background</label>}
          <p className="text-[var(--color-text-muted)]">{format === "pdf" ? `${sheets.length} page${sheets.length === 1 ? "" : "s"}, each the size of its drawing` : format === "svg" ? "Vector: lines and words stay sharp at any size" : "A picture, up to 3200 px a side"}</p>
          <label className="flex flex-col gap-0.5">File name
            <input aria-label="File name" value={name} onChange={(e) => setName(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
          </label>
          <button type="button" disabled={busy || !sheets.length || !name.trim()} onClick={() => void save()} className="mt-auto rounded bg-[var(--color-accent)] px-2.5 py-1 text-[var(--color-accent-text,#fff)] disabled:opacity-50">{busy ? "Saving…" : "Save…"}</button>
        </div>
      </div>
    </div>
  );
}
