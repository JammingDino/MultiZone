// The original's export dialog (exportdlg.js): a look at the export first, with what goes in and the format beside it,
// then Save, which asks where. PDF (vector: a sheet for each page, or one for the area, at its size or fitted to paper), PNG,
// or SVG (vector, from the same painting). The choices (margin, theme, paper, PNG scale, PDF dpi, background) are app
// settings (`boardExport…`), kept as the original keeps them in Settings → Export; a region is a box dragged out on the
// board with the dialog out of the way, remembered while the app is open.
import { fileBase } from "@/lib/exportText";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { type Box, type Units } from "@/lib/board";
import { inkBox, printBox } from "./paint";
import type { BoardChat, BoardItem, BoardPaper } from "@/lib/types";
import { saveBytesFile } from "@/lib/saveFile";
import { useApp } from "@/store/app";
import { isLight } from "@/lib/ink";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { radioKeys } from "@/components/Settings/controls";
import { reportError } from "@/lib/reportError";
import { boardPng, pngZoom } from "./exportPng";
import { boardSvg } from "./svgCtx";
import { boardPdf, pageFit, PAPER_PT } from "./pdfCtx";

type Format = "pdf" | "png" | "svg";
type Area = "board" | "frames" | "page" | "selection" | "view" | "region";
type Theme = "auto" | "light" | "dark";
type Paper = "actual" | "a4" | "a3" | "letter";
export interface ExportHost {
  pages: BoardItem[][]; current: number; selection: BoardItem[]; view: Box; title: string;
  paper: BoardPaper; background: string; ink: string; units: Units;
  /** drag out a box on the board; null when let go of */
  pickRegion?: () => Promise<Box | null>;
  /** a chat card with its name, state and the end that shows, for an export that includes the chats (else each is "Private chat") */
  dress?: (it: BoardChat) => BoardChat;
}
const MARGINS: [number, string][] = [[0, "None"], [24, "Small"], [48, "Medium"], [96, "Large"]];
const PAPERS: [Paper, string][] = [["actual", "Actual size"], ["a4", "A4"], ["a3", "A3"], ["letter", "Letter"]];
const SCALES: [number, string][] = [[1, "1×"], [2, "2×"], [3, "3×"], [4, "4×"]];
const DPIS: [number, string][] = [[150, "150 dpi"], [200, "200 dpi"], [300, "300 dpi"]];
const THEMES: [Theme, string][] = [["auto", "As the app"], ["light", "Light"], ["dark", "Dark"]];
const SHOWN = 24; // a long document previews its first pages, and says how many more
const BIG_PX = 40e6; // a picture past this many pixels takes a while
const LOOKS = { light: { background: "#ffffff", ink: "#111827" }, dark: { background: "#16181d", ink: "#e5e7eb" } }; // the board's own light and dark ink
const MM = 25.4 / 96; // mm in a board unit
const kept = { region: null as Box | null }; // the region, for this run of the app, as the original's
const grown = (b: Box, m: number): Box => [b[0] - m, b[1] - m, b[2] + m, b[3] + m];
const touches = (it: BoardItem, r: Box) => { const b = inkBox(it); return b[2] >= r[0] && b[0] <= r[2] && b[3] >= r[1] && b[1] <= r[3]; };

type Frame = Extract<BoardItem, { t: "frame" }>;
export interface Sheet { items: BoardItem[]; box: Box; /** under its picture in the preview */ name?: string }

/** What an area holds: each sheet's items and the box it covers. A frame, the view and a region are exactly that box; the rest grow by `margin`. */
export function sheetsOf(h: ExportHost, area: Area, margin = 24, region: Box | null = null): Sheet[] {
  const one = (items: BoardItem[], box = printBox(items), exact = false, name?: string): Sheet[] => (box && items.length ? [{ items, box: exact ? box : grown(box, margin), name }] : []);
  const page = h.pages[h.current]!;
  // what a frame holds, not its outline: that is the sheet's own edge (a ruled one keeps its lines)
  const framed = (items: BoardItem[], f: Frame) => { const box: Box = [f.x, f.y, f.x + f.w, f.y + f.h]; return one(items.filter((it) => (it.t === "frame" ? it === f && !!f.rule : touches(it, box))), box, true, f.s || undefined); };
  if (area === "board") return h.pages.flatMap((p) => one(p));
  if (area === "frames") return h.pages.flatMap((p) => p.flatMap((it) => (it.t === "frame" ? framed(p, it) : [])));
  if (area === "selection") {
    const only = h.selection.length === 1 && h.selection[0]!.t === "frame" ? (h.selection[0] as Frame) : null;
    return only ? framed(page, only) : one(h.selection);
  }
  if (area === "view") return one(page.filter((it) => touches(it, h.view)), h.view, true);
  if (area === "region") return region ? one(page.filter((it) => touches(it, region)), region, true) : [];
  return one(page);
}

/** A sheet's paper in points: none at actual size; otherwise the paper turned to the sheet's way round. */
export function paperFor(box: Box, paper: Paper): [number, number] | undefined {
  const p = PAPER_PT[paper];
  if (!p) return undefined;
  return box[2] - box[0] > box[3] - box[1] ? [p[1], p[0]] : p;
}

const wide = (b: Box) => b[2] - b[0] > b[3] - b[1];

/** The line under the choices: how big the file comes out. */
function sizeOf(format: Format, sheets: Sheet[], scale: number, paper: Paper): string {
  const n = sheets.length, b = sheets[0]?.box;
  if (!b) return "";
  const [w, h] = [b[2] - b[0], b[3] - b[1]], num = (v: number) => Math.round(v).toLocaleString();
  if (format === "svg") return `${num(w)} × ${num(h)}, sharp at any size`;
  if (format === "png") {
    const z = pngZoom(w, h, 0, scale);
    return `${num(w * z)} × ${num(h * z)} px${z < scale - 1e-6 ? ", as big as a picture can be" : `, ${scale * 96} dpi`}${w * h * z * z > BIG_PX ? ". This may take a while" : ""}`;
  }
  const on = PAPERS.find((p) => p[0] === paper && p[0] !== "actual")?.[1];
  if (n > 1) return `${n} pages, ${on ? `${on}, scaled to fit` : "each the size of its drawing"}`;
  return on ? `One page, ${on} ${wide(b) ? "landscape" : "portrait"}, scaled to fit` : `One page, ${num(w * MM)} × ${num(h * MM)} mm, actual size`;
}

/** A sheet's picture laid on its paper, as the PDF lays it. */
async function onPaper(picture: Blob, box: Box, paper: [number, number]): Promise<Blob | null> {
  const img = await createImageBitmap(picture), { W, H, z, x, y } = pageFit({ box, paper }), k = img.width / ((box[2] - box[0]) * 0.75 * z);
  const cv = document.createElement("canvas"), g = cv.getContext("2d");
  if (!g) return null;
  cv.width = Math.round(W * k); cv.height = Math.round(H * k);
  g.fillStyle = "#ffffff"; g.fillRect(0, 0, cv.width, cv.height); g.drawImage(img, x * k, y * k);
  return new Promise((ok) => cv.toBlob(ok));
}

const EXT = /\.(pdf|png|svg)$/i;

export function ExportDialog({ host, onClose, say }: { host: ExportHost; onClose: () => void; say: (m: string) => void }) {
  const [format, setFormat] = useState<Format>("pdf");
  const many = host.pages.length > 1, [area, setArea] = useState<Area>(host.selection.length ? "selection" : many ? "board" : "page");
  const st = useApp((x) => x.appSettings), set = useApp((x) => x.setAppSettings);
  const clear = st.boardExportClear ?? true, margin = st.boardExportMargin ?? 48, theme: Theme = st.boardExportTheme ?? "auto", paper: Paper = st.boardExportPaper ?? "actual";
  const scale = st.boardExportScale || 2, dpi = st.boardExportDpi || 200;
  const [region, setRegion] = useState(kept.region);
  const [picking, setPicking] = useState(false);
  const [name, setName] = useState(`${host.title.trim() || "board"}.pdf`);
  const [shots, setShots] = useState<string[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const closed = useRef(false); // Cancel or Escape while a big board is being written: stop, and ask nothing
  useEffect(() => { closed.current = false; return () => { closed.current = true; }; }, []);
  const usable = (area === "board" || area === "frames") && format !== "pdf" ? "page" : area; // one picture is one page
  // Chat cards go out as "Private chat" unless you choose to include what they show.
  const hasChats = useMemo(() => host.pages.some((p) => p.some((it) => it.t === "chat")), [host]);
  const [withChats, setWithChats] = useState(false);
  const chatHost = useMemo<ExportHost>(() => {
    if (!hasChats || !withChats || !host.dress) return host;
    const dress = (it: BoardItem) => (it.t === "chat" && it.chat ? host.dress!(it) : it);
    return { ...host, pages: host.pages.map((p) => p.map(dress)), selection: host.selection.map(dress) };
  }, [host, hasChats, withChats]);
  const sheets = useMemo(() => sheetsOf(chatHost, usable, margin, region), [chatHost, usable, margin, region]); // eslint-disable-line react-hooks/exhaustive-deps -- the board does not change under the open dialog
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

  const fitted = format === "pdf" ? paper : "actual", grid = sheets.length > 1;
  useEffect(() => { // every sheet as it will come out, one after the other; the last look stays until the new one is drawn
    const urls: string[] = [], shown = sheets.slice(0, SHOWN); let gone = false;
    void (async () => {
      setFailed(false);
      if (!shown.length) setShots([]);
      for (const [i, s] of shown.entries()) {
        const on = paperFor(s.box, fitted);
        let b: Blob | null;
        if (format === "svg") { const t = await boardSvg(s.items, clear ? null : look.background, look.ink, host.units, s.box, 0, host.paper, () => gone); b = t ? new Blob([t], { type: "image/svg+xml" }) : null; }
        else b = await boardPng(s.items, host.paper, bg, look.ink, host.units, { box: s.box, maxSide: grid ? 800 : 2000 });
        if (b && on) b = await onPaper(b, s.box, on);
        if (gone) return;
        if (!b) throw new Error("no picture");
        const url = URL.createObjectURL(b); urls.push(url);
        setShots((old) => { const l = [...(old ?? [])]; l[i] = url; return i === shown.length - 1 ? l.slice(0, i + 1) : l; });
      }
    })().catch(() => { if (!gone) setFailed(true); });
    return () => { gone = true; urls.forEach((u) => URL.revokeObjectURL(u)); };
  }, [format, sheets, clear, theme, fitted]); // eslint-disable-line react-hooks/exhaustive-deps -- as above

  const save = async () => {
    const file = name.trim() && fileBase(name.trim().replace(EXT, ""), "board");
    if (busy || !sheets.length || !file) return;
    setBusy(true);
    try {
      const s = sheets[0]!; let bytes: Uint8Array;
      if (format === "pdf") bytes = await boardPdf(sheets.map((x) => ({ ...x, paper: paperFor(x.box, paper) })), { paper: host.paper, ...look, units: host.units, dpi, stop: () => closed.current });
      else {
        const made = format === "svg" ? await boardSvg(s.items, clear ? null : look.background, look.ink, host.units, s.box, 0, host.paper, () => closed.current) : await boardPng(s.items, host.paper, bg, look.ink, host.units, { box: s.box, maxSide: 0, scale });
        if (!made) throw new Error("the board could not be drawn");
        bytes = typeof made === "string" ? new TextEncoder().encode(made) : new Uint8Array(await made.arrayBuffer());
      }
      if (closed.current) return;
      if (await saveBytesFile(`${file}.${format}`, bytes, [{ name: format.toUpperCase(), extensions: [format] }])) { say("Saved"); onClose(); }
    } catch (e) { if (!closed.current) reportError("Couldn't save the board")(e); } finally { setBusy(false); }
  };

  /** One choice of a few, side by side. */
  const seg = <T extends string | number>(label: string, opts: readonly (readonly [T, string, string?])[], v: T, pickOne: (v: T) => void, across = true) => (
    <div role="radiogroup" aria-label={label} onKeyDown={radioKeys} className={`gap-0.5 rounded-lg bg-[var(--color-bg)] p-0.5 ${opts.length > 5 ? "grid grid-cols-3" : "flex flex-wrap"} ${across ? "" : "w-fit"}`}>
      {opts.map(([k, l, off]) => (
        <button key={k} type="button" role="radio" aria-checked={v === k} tabIndex={v === k ? 0 : -1} disabled={!!off} title={off || undefined} onClick={() => pickOne(k)}
          className={`whitespace-nowrap rounded-md py-1 coarse:min-h-11 ${opts.length > 4 ? "flex-auto px-0.5" : across ? "flex-1 px-2" : "px-3"} ${v === k ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] font-medium text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"} disabled:pointer-events-none disabled:opacity-40`}>{l}</button>
      ))}
    </div>
  );
  const row = (label: string, body: ReactNode) => <div className="flex flex-col gap-1.5"><span className="text-[var(--color-text-muted)]">{label}</span>{body}</div>;
  const pdf = format === "pdf", framed = pdf && host.pages.some((p) => p.some((it) => it.t === "frame"));
  const plain = pdf && sheets.some((s) => s.items.some((it) => it.t === "note" || (it.t === "text" && it.font === "hand"))); // what a PDF can't carry over from the preview
  const areas: [Area, string, string?][] = [...(pdf && many ? [["board", "Every page"] as [Area, string]] : []), ...(framed ? [["frames", "Frames"] as [Area, string]] : []), ["page", many ? "This page" : "Whole board"],
    ["selection", "Selection", host.selection.length ? undefined : "Select something on the board first"], ["view", "On screen"], ...(host.pickRegion ? [["region", "Region"] as [Area, string]] : [])];
  const check = isLight(look.ink) ? ["#2b2f37", "#22262d"] : ["#d9dbe0", "#f4f5f7"]; // under a transparent picture: light squares for dark ink, and the other way round
  const sheet = { background: !pdf && clear ? `repeating-conic-gradient(${check[0]} 0 25%, ${check[1]} 0 50%) 0 0 / 16px 16px` : undefined };
  const PIC = "rounded-sm shadow-[0_1px_3px_#0003,0_8px_24px_-8px_#0006]";
  if (picking) return null; // out of the way while a region is drawn
  return (
    <Modal size="fit" onClose={onClose} header={<><ModalTitle>Export</ModalTitle><div className="ml-2 text-xs">{seg<Format>("Format", [["pdf", "PDF"], ["png", "PNG"], ["svg", "SVG"]], format, (f) => { setFormat(f); setName((n) => `${n.replace(EXT, "")}.${f}`); }, false)}</div></>}>
      <form className="flex min-h-0 flex-1 text-xs narrow:flex-col" onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <div aria-label="Preview" role="group" aria-busy={!shots} className={`min-w-0 flex-1 bg-[color-mix(in_srgb,var(--color-text-muted)_12%,var(--color-panel))] p-4 rounded-bl-xl narrow:rounded-none narrow:h-[38vh] narrow:flex-none ${grid ? "overflow-auto" : "flex items-center justify-center"}`}>
          {!sheets.length ? <p className="m-auto text-[var(--color-text-muted)]">{usable === "region" && !region ? "No region drawn yet" : "Nothing to export here"}</p>
            : failed ? <p className="m-auto text-[var(--color-text-muted)]">The preview could not be drawn. Saving may still work.</p>
            : !shots?.length ? <p className="m-auto text-[var(--color-text-muted)]">Drawing the preview…</p>
            : !grid ? <img src={shots[0]} alt="What will be saved" style={sheet} className={`max-h-full min-w-0 max-w-full object-contain max-h-[min(60vh,40rem)] narrow:max-h-full ${PIC}`} />
            : (
              <div className="flex flex-wrap items-end justify-center gap-5">
                {shots.slice(0, sheets.length).map((src, i) => (
                  <figure key={i} className={`flex flex-col items-center gap-1.5 ${sheets.length > 2 ? "max-w-[calc(50%-0.625rem)]" : "max-w-full"}`}>
                    <img src={src} alt={`Page ${i + 1}, as it will be saved`} style={sheet} className={`max-h-[21.25rem] min-[2000px]:max-h-[30rem] max-w-full object-contain narrow:max-h-[26vh] ${PIC}`} />
                    <figcaption className="text-2xs text-[var(--color-text-muted)]">{sheets[i]!.name ?? `Page ${i + 1}`}</figcaption>
                  </figure>
                ))}
                {sheets.length > SHOWN && <p className="w-full text-center text-[var(--color-text-muted)]">and {sheets.length - SHOWN} more</p>}
              </div>
            )}
        </div>
        <div className="flex w-[24rem] shrink-0 flex-col border-l border-[var(--color-border)] narrow:min-h-0 narrow:w-full narrow:flex-1 narrow:border-l-0 narrow:border-t">
          <div className="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto p-4">
            {row("What to export", seg("What to export", areas, usable, (a) => (a === "region" && !region ? void pick() : setArea(a))))}
            {usable === "region" && region && <div className="flex items-center gap-2"><span className="flex-1 tabular-nums">{Math.round((region[2] - region[0]) * MM)} × {Math.round((region[3] - region[1]) * MM)} mm of the board</span><button type="button" onClick={() => void pick()} className="rounded-md border border-[var(--color-border)] px-2 py-1 hover:bg-[var(--color-panel-hover)] coarse:min-h-11">Draw again</button></div>}
            {(usable === "board" || usable === "page" || usable === "selection") && row("Margin", seg("Margin", MARGINS, margin, (boardExportMargin) => set({ boardExportMargin })))}
            {pdf && row("Paper", seg("Paper", PAPERS, paper, (boardExportPaper) => set({ boardExportPaper })))}
            {pdf && row("Picture sharpness", seg("Picture sharpness", DPIS, dpi, (boardExportDpi) => set({ boardExportDpi })))}
            {format === "png" && row("Scale", seg("Scale", SCALES, scale, (boardExportScale) => set({ boardExportScale })))}
            {!pdf && row("Theme", seg("Theme", THEMES, theme, (boardExportTheme) => set({ boardExportTheme })))}
            {!pdf && row("Background", seg("Background", [["clear", "Transparent"], ["paper", "Paper"]], clear ? "clear" : "paper", (v) => set({ boardExportClear: v === "clear" })))}
            {hasChats && host.dress && row("Chat cards", seg("Chat cards", [["private", "Private"], ["shown", "Include what they say"]], withChats ? "shown" : "private", (v) => setWithChats(v === "shown")))}
            {pdf && <p className="leading-relaxed text-[var(--color-text-muted)]">Light pages, as they print. Ink, lines and words stay sharp at any zoom.{plain && " Hand text comes out in a plain font, and notes lose their shadow."}</p>}
            <p aria-live="polite" className="font-medium tabular-nums leading-relaxed">{sizeOf(format, sheets, scale, paper)}</p>
            <label className="mt-auto flex flex-col gap-1.5"><span className="text-[var(--color-text-muted)]">File name</span>
              <input value={name} onChange={(e) => setName(e.target.value)} spellCheck={false} autoComplete="off" className="rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-[var(--color-text)] outline-none focus:border-[var(--color-accent)] coarse:min-h-11" />
            </label>
          </div>
          <div className="flex shrink-0 justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
            <button type="button" onClick={onClose} className="rounded-md px-3 py-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:min-h-11">Cancel</button>
            <button type="submit" disabled={busy || !sheets.length || !name.replace(EXT, "").trim()} className="rounded-md bg-[var(--color-accent-fill)] px-4 py-1.5 font-medium text-[var(--color-on-accent)] disabled:opacity-50 coarse:min-h-11">{busy ? "Saving…" : "Save…"}</button>
          </div>
        </div>
      </form>
    </Modal>
  );
}
