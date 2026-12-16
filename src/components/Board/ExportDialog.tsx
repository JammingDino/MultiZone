// The original's export dialog (exportdlg.js): a look at the export first, with what goes in and the format beside it,
// then Save, which asks where. PDF (vector: a sheet for each page, or one for the area, at its size or fitted to paper), PNG,
// or SVG (vector, from the same painting). The choices (margin, theme, paper, PNG scale, PDF dpi, background) are app
// settings (`boardExport…`), kept as the original keeps them in Settings → Export; a region is a box dragged out on the
// board with the dialog out of the way, remembered while the app is open.
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { type Box, type Units } from "@/lib/board";
import { inkBox, printBox } from "./paint";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { saveBytesFile } from "@/lib/saveFile";
import { useApp } from "@/store/app";
import { reportError } from "@/lib/reportError";
import { boardPng, pngZoom } from "./exportPng";
import { boardSvg } from "./svgCtx";
import { boardPdf, PAPER_PT } from "./pdfCtx";

type Format = "pdf" | "png" | "svg";
type Area = "board" | "page" | "selection" | "view" | "region";
type Theme = "auto" | "light" | "dark";
type Paper = "actual" | "a4" | "a3" | "letter";
export interface ExportHost {
  pages: BoardItem[][]; current: number; selection: BoardItem[]; view: Box; title: string;
  paper: BoardPaper; background: string; ink: string; units: Units;
  /** drag out a box on the board; null when let go of */
  pickRegion?: () => Promise<Box | null>;
}
const MARGINS: [number, string][] = [[0, "None"], [24, "S"], [48, "M"], [96, "L"]];
const PAPERS: [Paper, string][] = [["actual", "Actual size"], ["a4", "A4"], ["a3", "A3"], ["letter", "Letter"]];
const SCALES: [number, string][] = [[1, "1×"], [2, "2×"], [3, "3×"], [4, "4×"]];
const DPIS: [number, string][] = [[150, "150 dpi"], [200, "200 dpi"], [300, "300 dpi"]];
const LOOKS = { light: { background: "#ffffff", ink: "#111827" }, dark: { background: "#16181d", ink: "#e5e7eb" } }; // the board's own light and dark ink
const MM = 25.4 / 96; // mm in a board unit
const kept = { region: null as Box | null }; // the region, for this run of the app, as the original's
const grown = (b: Box, m: number): Box => [b[0] - m, b[1] - m, b[2] + m, b[3] + m];
const touches = (it: BoardItem, r: Box) => { const b = inkBox(it); return b[2] >= r[0] && b[0] <= r[2] && b[3] >= r[1] && b[1] <= r[3]; };

/** What an area holds: each sheet's items and the box it covers. The view and a region are exactly that box; the rest grow by `margin`. */
export function sheetsOf(h: ExportHost, area: Area, margin = 24, region: Box | null = null): { items: BoardItem[]; box: Box }[] {
  const one = (items: BoardItem[], box = printBox(items), exact = false) => (box && items.length ? [{ items, box: exact ? box : grown(box, margin) }] : []);
  if (area === "board") return h.pages.flatMap((p) => one(p));
  if (area === "selection") return one(h.selection);
  if (area === "view") return one(h.pages[h.current]!.filter((it) => touches(it, h.view)), h.view, true);
  if (area === "region") return region ? one(h.pages[h.current]!.filter((it) => touches(it, region)), region, true) : [];
  return one(h.pages[h.current]!);
}

/** A sheet's paper in points: none at actual size; otherwise the paper turned to the sheet's way round. */
export function paperFor(box: Box, paper: Paper): [number, number] | undefined {
  const p = PAPER_PT[paper];
  if (!p) return undefined;
  return box[2] - box[0] > box[3] - box[1] ? [p[1], p[0]] : p;
}

/** A PNG's size in pixels at `scale`, as the original's line under the choices. */
function pngInfo(b: Box | undefined, scale: number) {
  if (!b) return "A picture";
  const [w, h] = [b[2] - b[0], b[3] - b[1]], z = pngZoom(w, h, 0, scale);
  return `${Math.round(w * z).toLocaleString()} × ${Math.round(h * z).toLocaleString()} px, ${scale}×, ${scale * 96} dpi at the board's size${z < scale - 1e-6 ? " (as big as a picture can be here)" : ""}`;
}

export function ExportDialog({ host, onClose, say }: { host: ExportHost; onClose: () => void; say: (m: string) => void }) {
  const [format, setFormat] = useState<Format>("pdf");
  const [area, setArea] = useState<Area>(host.selection.length ? "selection" : host.pages.length > 1 ? "board" : "page");
  const st = useApp((x) => x.appSettings), setSettings = useApp((x) => x.setAppSettings);
  const clear = st.boardExportClear ?? true, margin = st.boardExportMargin ?? 48, theme: Theme = st.boardExportTheme ?? "auto", paper: Paper = st.boardExportPaper ?? "actual";
  const scale = st.boardExportScale || 2, dpi = st.boardExportDpi || 200;
  const setClear = (boardExportClear: boolean) => setSettings({ boardExportClear }), setMargin = (boardExportMargin: number) => setSettings({ boardExportMargin });
  const setTheme = (boardExportTheme: Theme) => setSettings({ boardExportTheme }), setPaper = (boardExportPaper: Paper) => setSettings({ boardExportPaper });
  const [region, setRegion] = useState(kept.region);
  const [picking, setPicking] = useState(false);
  const [name, setName] = useState(host.title.replace(/[^\w\- ]+/g, "").trim() || "board");
  const [preview, setPreview] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const usable = area === "board" && format !== "pdf" ? "page" : area; // one picture is one page
  const sheets = sheetsOf(host, usable, margin, region);
  // a PDF's pages are light, as they print; a picture takes the theme chosen
  const look = format === "pdf" ? LOOKS.light : theme === "auto" ? { background: host.background, ink: host.ink } : LOOKS[theme];
  const bg = clear && format !== "pdf" ? "transparent" : look.background;
  useEffect(() => { kept.region = region; }, [region]);
  const pick = async () => {
    if (!host.pickRegion) return;
    setPicking(true);
    const b = await host.pickRegion();
    setPicking(false);
    if (b) { setRegion(b); setArea("region"); } else if (!region && area === "region") setArea("page");
  };

  useEffect(() => { // the first sheet as it will come out
    let url: string | null = null, gone = false;
    const s = sheets[0];
    if (!s) { setPreview(null); return; }
    void (format === "svg"
      ? boardSvg(s.items, clear ? null : look.background, look.ink, host.units, s.box).then((t) => t && new Blob([t], { type: "image/svg+xml" }))
      : boardPng(s.items, host.paper, bg, look.ink, host.units, { box: s.box, maxSide: 720 })
    ).then((b) => { if (b && !gone) setPreview((url = URL.createObjectURL(b))); }).catch(() => undefined);
    return () => { gone = true; if (url) URL.revokeObjectURL(url); };
  }, [format, usable, clear, margin, theme, region]); // eslint-disable-line react-hooks/exhaustive-deps -- the board does not change under the open dialog

  const save = async () => {
    if (!sheets.length) return;
    setBusy(true);
    try {
      let ok = false;
      if (format === "svg") {
        const s = sheets[0]!, svg = await boardSvg(s.items, clear ? null : look.background, look.ink, host.units, s.box);
        if (!svg) throw new Error("the board could not be drawn");
        ok = await saveBytesFile(`${name}.svg`, new TextEncoder().encode(svg), [{ name: "SVG", extensions: ["svg"] }]);
      } else if (format === "png") {
        const s = sheets[0]!, png = await boardPng(s.items, host.paper, bg, look.ink, host.units, { box: s.box, maxSide: 0, scale });
        if (!png) throw new Error("the board could not be drawn");
        ok = await saveBytesFile(`${name}.png`, new Uint8Array(await png.arrayBuffer()), [{ name: "PNG", extensions: ["png"] }]);
      } else {
        const pdf = await boardPdf(sheets.map((s) => ({ ...s, paper: usable === "board" ? undefined : paperFor(s.box, paper) })), { paper: host.paper, ...look, units: host.units, dpi });
        ok = await saveBytesFile(`${name}.pdf`, pdf, [{ name: "PDF", extensions: ["pdf"] }]);
      }
      if (ok) { say("Saved"); onClose(); }
    } catch (e) { reportError("Couldn't save the board")(e); } finally { setBusy(false); }
  };

  const seg = (on: boolean) => `rounded px-2 py-0.5 ${on ? "bg-[var(--color-accent)] text-[var(--color-accent-text,#fff)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`;
  const areas: [Area, string, boolean][] = [["board", "Every page", format === "pdf" && host.pages.length > 1], ["page", "This page", true], ["selection", "Selection", host.selection.length > 0], ["view", "On screen", true], ["region", "Region", !!host.pickRegion]];
  const row = <T extends string | number>(label: string, opts: [T, string][], v: T, set: (v: T) => void) => (
    <div role="radiogroup" aria-label={label} className="flex flex-wrap items-center gap-1"><span className="w-full text-[var(--color-text-muted)]">{label}</span>{opts.map(([k, l]) => <button key={k} type="button" role="radio" aria-checked={v === k} onClick={() => set(k)} className={seg(v === k)}>{l}</button>)}</div>
  );
  if (picking) return null; // out of the way while a region is drawn
  return (
    <div role="dialog" aria-label="Export" className="pointer-events-auto absolute inset-0 z-30 flex items-center justify-center bg-black/40 p-4" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); }}>
      <div className="flex max-h-full w-[min(44rem,100%)] flex-col gap-2 overflow-auto rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-3 text-xs shadow-xl sm:flex-row">
        <div className="flex min-h-40 flex-1 items-center justify-center rounded-lg border border-[var(--color-border)] p-2" style={{ background: "repeating-conic-gradient(#8882 0 25%, transparent 0 50%) 0 0 / 16px 16px" }}>
          {preview ? <img src={preview} alt="What will be saved" className="max-h-80 max-w-full object-contain shadow" /> : <span className="text-[var(--color-text-muted)]">{sheets.length ? "Drawing the preview…" : "Nothing to export here."}</span>}
        </div>
        <div className="flex w-full flex-col gap-2 sm:w-56">
          <div className="flex items-center"><h3 className="flex-1 text-sm font-medium">Export</h3><button type="button" aria-label="Close" onClick={onClose} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><X size={14} /></button></div>
          <div role="radiogroup" aria-label="Format" className="flex gap-1">{(["pdf", "png", "svg"] as Format[]).map((f) => <button key={f} type="button" role="radio" aria-checked={format === f} onClick={() => setFormat(f)} className={seg(format === f)}>{f.toUpperCase()}</button>)}</div>
          <div role="radiogroup" aria-label="What goes in" className="flex flex-wrap gap-1">{areas.map(([a, label, on]) => <button key={a} type="button" role="radio" aria-checked={usable === a} disabled={!on} onClick={() => (a === "region" && !region ? void pick() : setArea(a))} className={`${seg(usable === a)} disabled:opacity-40`}>{label}</button>)}</div>
          {usable === "region" && region && <div className="flex items-center gap-2 text-[var(--color-text-muted)]">{Math.round((region[2] - region[0]) * MM)} × {Math.round((region[3] - region[1]) * MM)} mm of the board<button type="button" onClick={() => void pick()} className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-[var(--color-text)]">Draw again</button></div>}
          {(usable === "board" || usable === "page" || usable === "selection") && row("Margin", MARGINS, margin, setMargin)}
          {format === "pdf" && usable !== "board" && row("Paper", PAPERS, paper, setPaper)}
          {format === "pdf" && row("Pictures and text boxes, painted at", DPIS, dpi, (boardExportDpi) => setSettings({ boardExportDpi }))}
          {format === "png" && row("Scale", SCALES, scale, (boardExportScale) => setSettings({ boardExportScale }))}
          {format !== "pdf" && row("Theme", [["auto", "Match the app"], ["light", "Light"], ["dark", "Dark"]], theme, setTheme)}
          {format !== "pdf" && row("Background", [["clear", "Transparent"], ["paper", "Paper colour"]], clear ? "clear" : "paper", (v) => setClear(v === "clear"))}
          <p className="text-[var(--color-text-muted)]">{format === "pdf" ? (usable !== "board" && paper !== "actual" ? `One page, ${PAPERS.find((p) => p[0] === paper)![1]} ${sheets[0] && sheets[0].box[2] - sheets[0].box[0] > sheets[0].box[3] - sheets[0].box[1] ? "landscape" : "portrait"}, the area scaled to fit. Light pages, as they print.` : sheets.length === 1 ? `One page, ${Math.round((sheets[0]!.box[2] - sheets[0]!.box[0]) * MM)} × ${Math.round((sheets[0]!.box[3] - sheets[0]!.box[1]) * MM)} mm, the board at its actual size. Light pages, as they print; lines and words stay sharp.` : `${sheets.length} pages, each the size of its drawing. Light pages, as they print; lines and words stay sharp.`) : format === "svg" ? "Vector: lines and words stay sharp at any size" : pngInfo(sheets[0]?.box, scale)}</p>
          <label className="flex flex-col gap-0.5">File name
            <input aria-label="File name" value={name} onChange={(e) => setName(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
          </label>
          <button type="button" disabled={busy || !sheets.length || !name.trim()} onClick={() => void save()} className="mt-auto rounded bg-[var(--color-accent)] px-2.5 py-1 text-[var(--color-accent-text,#fff)] disabled:opacity-50">{busy ? "Saving…" : "Save…"}</button>
        </div>
      </div>
    </div>
  );
}
