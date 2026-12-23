// A notebook's transcript: thousands of lines for a long meeting, of which only those in sight are on the page. A board that
// pans or zooms moves the card as a picture and touches none of this; it is laid out again once, for the card's new width.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import { X } from "lucide-react";
import { clock, RowHeights, splitFound, type Said } from "@/lib/notebookCard";
import { placeOf, playState, usePlay } from "@/lib/notebookPlayer";
import type { Notebook, NotebookEntry } from "@/lib/types";
import { lineAt } from "@/lib/notebookCard";
import { hue } from "./strip";
import { Photo, isNote, reading, when } from "./shared";

export type WordRow = ({ k: "line"; ms: number } & Said) | { k: "entry"; ms: number | null; e: NotebookEntry };
/** The transcript with its photos and readings at their moments; with `q`, only what has those words in it. */
export function rowsOf(nb: Notebook, q: string, found: readonly number[]): WordRow[] {
  if (q.trim()) return found.map((i) => ({ k: "line", ms: nb.lines[i]!.start, ...nb.lines[i]! }));
  const by = new Map(nb.entries.map((e) => [e.id, e]));
  return nb.timeline.flatMap((m): WordRow[] => (m.kind === "line" ? [{ k: "line", ms: m.ms, start: m.ms, end: m.end, speaker: m.speaker, name: m.name, text: m.text }] : by.has(m.id) ? [{ k: "entry", ms: m.ms, e: by.get(m.id)! }] : []));
}
const guess = (r: WordRow, w: number) => (r.k === "entry" ? (r.e.photo ? 52 : 32) : 12 + 17 + 19 * Math.max(1, Math.ceil((r.text.length * 6.7) / Math.max(80, w - 80))));
const SPARE = 6;

interface RowProps { r: WordRow; i: number; n: number; top: number; on: boolean; q: string; tab: boolean; hears: boolean; nb: string; pick: (i: number) => void; drop: (e: NotebookEntry) => void }
const Row = memo(function Row({ r, i, n, top, on, q, tab, hears, nb, pick, drop }: RowProps) {
  const at = { transform: `translateY(${top}px)` }, what = hears ? "Hear this moment" : undefined;
  if (r.k === "line") return (
    <div role="listitem" aria-setsize={n} aria-posinset={i + 1} data-i={i} className="nb-line" data-on={on || undefined} style={at}>
      <button type="button" tabIndex={tab ? 0 : -1} aria-current={on || undefined} title={what} onClick={() => pick(i)}>
        <time>{clock(r.ms)}</time><span><b style={{ color: hue(r.speaker, true) }}>{r.name}</b>{q ? splitFound(r.text, q).map((t, k) => (k % 2 ? <mark key={k}>{t}</mark> : t)) : r.text}</span>
      </button>
    </div>
  );
  const e = r.e;
  return (
    <div role="listitem" aria-setsize={n} aria-posinset={i + 1} data-i={i} className="nb-line nb-entry" data-on={on || undefined} style={at}>
      <button type="button" tabIndex={tab ? 0 : -1} title={what} onClick={() => pick(i)}><time>{when(e)}</time><span><i>{e.photo ? "Photo" : isNote(e) ? "Note" : "Reading"}</i> {isNote(e) ? e.text : e.state === "ok" ? reading(e) : e.state === "reading" ? "reading the photo…" : "to check"}</span></button>
      {e.photo && <Photo notebookId={nb} entryId={e.id} />}
      <button type="button" className="nb-icon" title="Remove" aria-label={`Remove: ${isNote(e) ? e.text : reading(e) || "a photo"}`} onClick={() => drop(e)}><X size={12} /></button>
    </div>
  );
});

export function Words({ nb, rows, w, q, hears, onPick, onDrop, show }: { nb: Notebook; rows: WordRow[]; w: number; q: string; /** its audio is here to be heard */ hears: boolean; onPick: (ms: number) => void; onDrop: (e: NotebookEntry) => void; show?: { ms: number } | null }) {
  const box = useRef<HTMLDivElement>(null), [, again] = useReducer((n: number) => n + 1, 0), [span, setSpan] = useState<[number, number]>([0, 30]);
  const first = useRef({ i: 0, off: 0 }), tall = useRef(0), free = useRef(false), [away, setAway] = useState(false), [active, setActive] = useState(0), typing = useRef(false);
  const last = useRef<{ w: number; rows: WordRow[]; hs: RowHeights } | null>(null);
  const hs = useMemo(() => {
    const l = last.current, same = l && l.w === w && l.rows.length === rows.length; // named again, not other rows: their heights stand
    return new RowHeights(rows.map((r, i) => (same ? l.hs.top(i + 1) - l.hs.top(i) : guess(r, w))));
  }, [rows, w]);
  // Where it is: the row of the line being said. Told only when that is another line.
  const starts = useMemo(() => rows.flatMap((r, i) => (r.k === "line" ? [{ start: r.ms, end: r.end, i }] : [])), [rows]);
  const cur = usePlay(() => { const at = placeOf(nb.id), l = at === null ? undefined : starts[lineAt(starts, at)]; return !l || (q && at! > l.end + 1500) ? -1 : l.i; });
  const playing = usePlay(() => playState(nb.id) === "playing");

  const see = useCallback(() => {
    const b = box.current;
    if (!b) return;
    const top = b.scrollTop, a = hs.at(top), z = hs.at(top + tall.current);
    first.current = { i: a, off: top - hs.top(a) };
    setSpan((s) => (a < s[0] + 2 && s[0] > 0) || (z > s[1] - 3 && s[1] < hs.n) || s[1] - s[0] > z - a + 6 * SPARE ? [Math.max(0, a - SPARE), Math.min(hs.n, z + 1 + SPARE)] : s);
    setAway(free.current && cur >= 0 && (cur < a || cur > z));
  }, [hs, cur]);
  /** Row `i` into sight: a little way down, so what comes next shows too. */
  const bring = useCallback((i: number, calm?: boolean) => {
    const b = box.current;
    if (!b || i < 0) return;
    const top = hs.top(i), end = hs.top(i + 1);
    if (top >= b.scrollTop + 4 && end <= b.scrollTop + tall.current - 24) return;
    const to = Math.max(0, Math.min(top - tall.current * 0.25, hs.total - tall.current)), far = Math.abs(to - b.scrollTop) > tall.current * 2;
    b.scrollTo({ top: to, behavior: calm || far || matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  }, [hs]);

  useLayoutEffect(() => { // other rows, or another width: the first row in sight stays first (other rows start at the top, or at the line it is at)
    const b = box.current!, was = last.current;
    last.current = { w, rows, hs };
    tall.current = b.clientHeight;
    if (was && was.rows.length !== rows.length) { first.current = { i: 0, off: 0 }; setActive(0); b.scrollTop = 0; if (!q) bring(cur, true); }
    else if (was) b.scrollTop = hs.top(first.current.i) + first.current.off;
    see();
  }, [hs]); // eslint-disable-line react-hooks/exhaustive-deps -- only when the rows or the width changed
  useEffect(() => { const b = box.current!, o = new ResizeObserver(() => { tall.current = b.clientHeight; see(); }); o.observe(b); return () => o.disconnect(); }, [see]);
  useLayoutEffect(() => { // the rows drawn say how high they really are: what is under the eye stays where it is
    const b = box.current!; let news = false;
    for (const e of b.firstElementChild!.children) if (hs.set(Number((e as HTMLElement).dataset.i), (e as HTMLElement).offsetHeight)) news = true;
    if (!news) return;
    const to = hs.top(first.current.i) + first.current.off;
    if (Math.abs(to - b.scrollTop) > 1) b.scrollTop = to;
    again();
  });
  useEffect(() => { if (cur >= 0 && !free.current) bring(cur); see(); }, [cur]); // eslint-disable-line react-hooks/exhaustive-deps -- it follows what plays, until you scroll away
  useEffect(() => { if (show) { free.current = false; const l = starts[lineAt(starts, show.ms)]; if (l) { bring(l.i, true); setActive(l.i); } } }, [show]); // eslint-disable-line react-hooks/exhaustive-deps -- once for each time it is asked
  useEffect(() => { if (typing.current) box.current?.querySelector<HTMLElement>(`[data-i="${active}"] > button`)?.focus({ preventScroll: true }); }, [active, span]);

  const pick = useCallback((i: number) => { const r = rows[i]!; free.current = false; setAway(false); setActive(i); if (r.ms !== null) onPick(r.ms); }, [rows, onPick]);
  const loose = () => { free.current = true; };
  const shown = Array.from({ length: Math.max(0, Math.min(span[1], hs.n) - span[0]) }, (_, k) => span[0] + k);
  if (active < hs.n && !shown.includes(active)) shown.push(active); // the one with the keys stays on the page
  return (
    <div className="nb-words" onPointerDown={() => { typing.current = false; }}>
      <div ref={box} className="nb-scroll" data-live="" role="list" aria-label={nb.lines.length ? "Transcript" : "Timeline"} onScroll={see} onWheel={loose} onTouchMove={loose}
        onFocus={() => { typing.current = true; }} onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) typing.current = false; }}
        onKeyDown={(e) => {
          const page = Math.max(1, Math.round(tall.current / 60)), to = ({ ArrowDown: active + 1, ArrowUp: active - 1, PageDown: active + page, PageUp: active - page, Home: 0, End: hs.n - 1 } as Record<string, number>)[e.key];
          if (to === undefined) return;
          e.preventDefault(); loose(); typing.current = true;
          const i = Math.max(0, Math.min(hs.n - 1, to)); setActive(i); bring(i, true);
        }}>
        <div style={{ height: hs.total, position: "relative" }}>
          {shown.map((i) => <Row key={i} r={rows[i]!} i={i} n={hs.n} top={hs.top(i)} on={i === cur} q={q} tab={i === active} hears={hears} nb={nb.id} pick={pick} drop={onDrop} />)}
        </div>
      </div>
      {away && <button type="button" className="nb-back" data-live="" onClick={() => { free.current = false; setAway(false); bring(cur); }}>{playing ? "Follow along" : `Back to ${clock(rows[cur]?.ms ?? 0)}`}</button>}
    </div>
  );
}
