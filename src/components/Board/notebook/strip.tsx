// The strip along a notebook's card: who spoke when, the photos and readings, and where you are. Sliding along it says who
// said what there; a press plays from there. While it records, how loud the room is.
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Camera, Gauge } from "lucide-react";
import * as api from "@/lib/tauri";
import { barsIn, clock, lineAt, momentAt, pinsOf, stripPaths, type Bar, type Said } from "@/lib/notebookCard";
import { placeOf, usePlay } from "@/lib/notebookPlayer";
import { usePageRecs } from "@/lib/notebookRec";
import { usePoll } from "@/lib/usePoll";
import type { NotebookEntry } from "@/lib/types";
import { isNote, reading } from "./shared";

export const STRIP_H = 30;
/** A speaker's colour, on the strip and as words. */
export const hue = (who: number, ink?: boolean) => (who < 0 ? "var(--nb-mute)" : `var(--sp${who % 6}${ink ? "-ink" : ""})`);

const Bars = memo(function Bars({ bars, w }: { bars: readonly Bar[]; w: number }) {
  return <svg width={w} height={STRIP_H} aria-hidden>{[...stripPaths(bars, STRIP_H)].map(([who, d]) => <path key={who} d={d} stroke={hue(who)} strokeWidth={3} strokeLinecap="round" opacity={who < 0 ? 0.5 : 1} />)}</svg>;
});

export interface StripProps {
  id: string; w: number; ms: number; bars: readonly Bar[]; lines: readonly Said[]; entries: readonly NotebookEntry[];
  /** Moments found by a search, marked instead of the photos. */ found: number[] | null;
  /** It can be heard; else a press only goes to the line. */ sound: boolean;
  /** To this moment; `hear`: pressed, not slid or stepped to. */ onPick: (ms: number, hear: boolean) => void;
  /** To press Space on. */ onToggle: () => void;
  /** The board has this press (Space held, presenting): it is not a slide. */ taken: (e: PointerEvent) => boolean;
  /** Something elsewhere asked to see this moment (a to-do, a search): the words show there without a pointer. */ show?: { ms: number } | null;
}
export function Strip({ id, w, ms, bars, lines, entries, found, sound, onPick, onToggle, taken, show }: StripProps) {
  const box = useRef<HTMLDivElement>(null), held = useRef<{ x: number; slid: boolean } | null>(null), [tip, setTip] = useState<{ ms: number; touch?: boolean; still?: boolean } | null>(null);
  const share = usePlay(() => { const at = placeOf(id); return at === null || !ms ? null : Math.round(Math.min(1, at / ms) * w); }); // drawn again a pixel at a time, not at each tick of the player
  const at = usePlay(() => { const p = placeOf(id); return p === null ? null : Math.floor(p / 1000) * 1000; });
  const pins = useMemo(() => (found ? [] : pinsOf(entries, ms, w)), [found, entries, ms, w]);
  useEffect(() => { if (show) setTip({ ms: show.ms, still: true }); }, [show]);
  useEffect(() => { // left up by a finger or a jump: gone in a while, or with a press anywhere else
    if (!tip?.touch && !tip?.still) return; // still: put there by a key or a found line, not a pointer
    const off = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setTip(null); };
    const t = window.setTimeout(() => { if (!held.current) setTip(null); }, 6000);
    window.addEventListener("pointerdown", off, true);
    return () => { window.clearTimeout(t); window.removeEventListener("pointerdown", off, true); };
  }, [tip]);
  const moment = (e: { clientX: number }) => { const r = box.current!.getBoundingClientRect(); return momentAt(e.clientX - r.left, r.width, ms); };
  const now = lines[lineAt(lines, at ?? 0)];
  const step = (to: number) => { const t = Math.max(0, Math.min(ms, to)); setTip({ ms: t, still: true }); onPick(t, false); };
  return (
    <div ref={box} className="nb-strip" data-live="" style={{ height: STRIP_H }} role="slider" tabIndex={0} aria-label="Slide along the recording" aria-orientation="horizontal"
      aria-valuemin={0} aria-valuemax={Math.round(ms / 1000)} aria-valuenow={Math.round((at ?? 0) / 1000)} aria-valuetext={`${clock(at ?? 0)}${now ? `, ${now.name}: ${now.text.slice(0, 160)}` : ""}`}
      onPointerDown={(e) => {
        if (taken(e.nativeEvent)) return;
        e.stopPropagation(); held.current = { x: e.clientX, slid: false };
        e.currentTarget.setPointerCapture(e.pointerId);
        setTip({ ms: moment(e), touch: e.pointerType !== "mouse" });
      }}
      onPointerMove={(e) => { if (held.current && Math.abs(e.clientX - held.current.x) > 4) held.current.slid = true; if (e.pointerType === "mouse" || e.pointerType === "pen" || held.current) setTip({ ms: moment(e), touch: e.pointerType === "touch" || (e.pointerType === "pen" && !!held.current) }); }}
      onPointerUp={(e) => { const h = held.current; if (!h) return; held.current = null; onPick(moment(e), !h.slid); }}
      onPointerCancel={() => { held.current = null; setTip(null); }}
      onPointerLeave={(e) => { if (!held.current && e.pointerType !== "touch") setTip(null); }}
      onBlur={() => setTip(null)}
      onKeyDown={(e) => {
        const cur = placeOf(id) ?? 0, i = lineAt(lines, cur);
        const to = e.key === "ArrowRight" || e.key === "ArrowUp" ? (lines[i + 1]?.start ?? ms) : e.key === "ArrowLeft" || e.key === "ArrowDown" ? (lines[Math.max(0, i - (cur - (lines[i]?.start ?? 0) > 1500 ? 0 : 1))]?.start ?? 0)
          : e.key === "PageUp" ? cur + ms / 10 : e.key === "PageDown" ? cur - ms / 10 : e.key === "Home" ? 0 : e.key === "End" ? ms : null;
        if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onToggle(); }
        else if (to !== null) { e.preventDefault(); step(to); }
      }}>
      <div className="nb-bars" data-dim={share !== null || undefined}><Bars bars={bars} w={w} /></div>
      {share !== null && <div className="nb-bars nb-said" style={{ clipPath: `inset(0 ${w - share}px 0 0)` }}><Bars bars={bars} w={w} /></div>}
      {pins.map((p) => { const what = entries.filter((e) => p.ids.includes(e.id)).map((e) => (isNote(e) ? e.text : reading(e) || "a photo")).join(", "); return <span key={p.ids[0]} className="nb-pin" title={what} style={{ left: p.x }}>{p.photo ? <Camera size={9} /> : <Gauge size={9} />}</span>; })}
      {found?.map((t) => <i key={t} className="nb-hit" style={{ left: (t / Math.max(1, ms)) * w }} />)}
      {share !== null && <i className="nb-head-line" style={{ transform: `translateX(${share}px)` }} />}
      {tip && <Tip of={box.current} ms={tip.ms} x={(tip.ms / Math.max(1, ms)) * w} line={lines[lineAt(lines, tip.ms)]} pin={entries.find((e) => e.ms !== null && Math.abs(e.ms - tip.ms) < (ms / Math.max(1, w)) * 6)} sound={sound} touch={!!tip.touch} />}
    </div>
  );
}

/** Who said what at the moment under the pointer: under the card, or over it with no room below, in front of everything on the board. */
function Tip({ of, ms, x, line, pin, sound, touch }: { of: HTMLElement | null; ms: number; x: number; line?: Said; pin?: NotebookEntry; sound: boolean; touch: boolean }) {
  const card = of?.closest<HTMLElement>(".mz-nb, .nb-in[data-sheet]"), open = !!of?.closest('[data-tier="2"]');
  if (!of || !card || (!line && !pin)) return null;
  // Placed from boxes read once a move: under the strip where the card is open, else under the card.
  const r = card.getBoundingClientRect(), s = of.getBoundingClientRect(), k = r.width / card.offsetWidth || 1, room = (card.closest("[data-board-tab]") ?? document.body).getBoundingClientRect();
  const low = open ? s.bottom : r.bottom, up = low + 150 * k > room.bottom, wide = Math.min(290, room.width / k - 16);
  const left = Math.max((room.left - r.left) / k + 8, Math.min((s.left - r.left) / k + x - 40, (room.right - r.left) / k - wide - 8));
  return createPortal(
    <div className="nb-tip" role="presentation" style={{ width: wide, left, ...(up ? { bottom: (r.bottom - (open ? s.top : r.top)) / k + 10 } : { top: (low - r.top) / k + 10 }) }}>
      {line && <><div><b style={{ color: hue(line.speaker, true) }}>{line.name}</b><time>{clock(ms)}</time></div><p>{line.text}</p></>}
      {pin && <p className="nb-quiet">{pin.photo ? "Photo" : isNote(pin) ? "Note" : "Reading"}{isNote(pin) ? `: ${pin.text}` : reading(pin) ? `: ${reading(pin)}` : ""}</p>}
      <p className="nb-quiet">{sound ? `${touch ? "Tap" : "Click"} to play from here` : open ? `${touch ? "Tap" : "Click"} to go to it` : "The audio was deleted"}</p>
    </div>, card);
}

/** While it records: how loud it was over the last while, newest at the right. */
export function Levels({ id, w }: { id: string; w: number }) {
  const recs = usePageRecs(), n = barsIn(w), said = useRef<number[]>([]), path = useRef<SVGPathElement>(null);
  const draw = () => { const l = said.current.slice(-n); path.current?.setAttribute("d", l.map((v, i) => `M${5.5 + i * 5} ${STRIP_H - 2}v${-(3 + Math.min(1, v) * (STRIP_H - 8)).toFixed(1)}`).join("")); };
  useEffect(draw); // a new width, or drawn again
  usePoll(async () => {
    const rec = recs.get(id)?.rec, v = rec ? rec.level() : await api.notebookRecordingLevel(id).catch(() => 0);
    said.current.push(Math.sqrt(Math.max(0, v))); if (said.current.length > 400) said.current.splice(0, 200);
    draw();
  }, 250);
  return <div className="nb-strip nb-levels" style={{ height: STRIP_H }}><svg width={w} height={STRIP_H} aria-hidden><path ref={path} stroke="var(--nb-rec)" strokeWidth={3} strokeLinecap="round" /></svg></div>;
}
