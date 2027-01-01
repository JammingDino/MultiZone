import { useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, GripVertical, LayoutList, MoveLeft, MoveRight, Pencil, Plus, Trash2 } from "lucide-react";
import { rovingKeyDown } from "@/lib/keyboard";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { useDialogFocus } from "@/lib/useDialogFocus";
import { dropIndex, pageName, type BoardPage } from "@/lib/boardPages";

const btn = "rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40";

/** The page strip under a board: previous and next, one tab a page, and add, rename, move and delete for the one in front;
 *  the Pages list (the original's) shows each page small, and a page dragged by its grip moves to where it is let go. */
export function PageStrip({ pages, cur, hasItems, onGo, onAdd, onRename, onMove, onReorder, onDelete, thumb, brief, down }: {
  pages: BoardPage[]; cur: number; hasItems: boolean; /** little room: the tabs stand in for previous and next, and the list moves pages */ brief?: boolean; /** at the top of the board: the list opens downwards */ down?: boolean;
  onGo: (i: number) => void; onAdd: () => void; onRename: (name: string) => void; onMove: (by: -1 | 1) => void; onDelete: () => void;
  onReorder: (from: number, to: number) => void; /** page i as a small picture's URL (revoked when the list closes) */ thumb: (i: number) => Promise<string | null>;
}) {
  const many = pages.length > 1; // one page has nowhere to go and nothing to move
  const [list, setList] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [sure, setSure] = useState(false);
  useEffect(() => { setRenaming(false); setSure(false); }, [cur, pages.length]);
  const tabs = useRef<HTMLDivElement>(null);
  const [cut, setCut] = useState(""); // which ends of the tabs run past the bar: those ends fade, so a name reads as "more this way", not as cut off
  const measure = () => { const t = tabs.current; if (t) setCut(`${t.scrollLeft > 1 ? "l" : ""}${t.scrollLeft + t.clientWidth < t.scrollWidth - 1 ? "r" : ""}`); };
  useEffect(() => { const t = tabs.current; if (!t) return; measure(); const ro = new ResizeObserver(measure); ro.observe(t); return () => ro.disconnect(); }, [pages]);
  useEffect(() => { tabs.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" }); }, [cur, brief]); // the page in front is in sight
  const done = (v: string) => { setRenaming(false); if (v.trim() !== pages[cur].name) onRename(v.trim()); };
  return (
    <div className="relative min-w-0 max-w-full" onKeyDown={(e) => e.stopPropagation()}>
      {list && <PagesList down={down} pages={pages} cur={cur} thumb={thumb} onReorder={onReorder} onGo={(i) => { setList(false); onGo(i); }} onClose={() => setList(false)} />}
    <div role="group" aria-label="Pages" className="mz-board-bar mz-ink-bare pointer-events-auto flex items-center gap-0.5 text-xs">
      <button type="button" aria-label="Pages list" title="All pages: click to go, drag to move" aria-expanded={list} onClick={() => setList((o) => !o)} className={btn}><LayoutList /></button>
      {many && !brief && <button type="button" aria-label="Previous page" title="Previous page" disabled={cur === 0} onClick={() => onGo(cur - 1)} className={btn}><ChevronLeft /></button>}
      <div ref={tabs} data-ring-in="" role="tablist" aria-label="Board pages" onScroll={measure} onKeyDown={(e) => rovingKeyDown(e, '[role="tab"]', { orientation: "horizontal", select: true })}
        style={cut ? { maskImage: `linear-gradient(to right, ${cut.includes("l") ? "transparent, black 20px" : "black"}, ${cut.includes("r") ? "black calc(100% - 20px), transparent" : "black"})` } : undefined}
        className="flex min-w-0 gap-0.5 overflow-x-auto [scrollbar-width:none]">
        {pages.map((p, i) => i === cur && renaming ? (
          <input key={p.id} autoFocus onFocus={(e) => e.target.select()} aria-label="Page name" defaultValue={p.name} placeholder={`Page ${i + 1}`} maxLength={100}
            onBlur={(e) => done(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); if (e.key === "Escape") { e.currentTarget.value = p.name; e.currentTarget.blur(); } }}
            className="w-28 rounded border border-[var(--color-accent)] bg-[var(--color-bg)] px-1.5 outline-none" />
        ) : (
          <button key={p.id} type="button" role="tab" aria-selected={i === cur} tabIndex={i === cur ? 0 : -1} onClick={() => onGo(i)} onDoubleClick={() => i === cur && setRenaming(true)}
            className={`max-w-32 shrink-0 rounded ${brief ? "px-1.5" : "px-2.5"} ${i === cur ? "bg-[color-mix(in_srgb,var(--color-text)_8%,transparent)] font-semibold text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><span className="truncate">{pageName(p, i)}</span></button>
        ))}
      </div>
      {many && !brief && <button type="button" aria-label="Next page" title="Next page" disabled={cur === pages.length - 1} onClick={() => onGo(cur + 1)} className={btn}><ChevronRight /></button>}
      <button type="button" aria-label="Add a page" title="Add a page after this one" onClick={onAdd} className={btn}><Plus /></button>
      {!brief && <span className="mx-0.5 h-4 w-px bg-[var(--color-border)]" aria-hidden />}
      <button type="button" aria-label="Rename page" title="Rename (or double-click the name)" onClick={() => setRenaming(true)} className={btn}><Pencil /></button>
      {many && <>
      {!brief && <>
      <button type="button" aria-label="Move page earlier" title="Move this page earlier" disabled={cur === 0} onClick={() => onMove(-1)} className={btn}><MoveLeft /></button>
      <button type="button" aria-label="Move page later" title="Move this page later" disabled={cur === pages.length - 1} onClick={() => onMove(1)} className={btn}><MoveRight /></button>
      </>}
      {sure ? (
        <button type="button" aria-label="Delete page for sure" onClick={onDelete} className="rounded whitespace-nowrap bg-[var(--color-danger,#e5484d)] px-1.5 text-white">Delete page and its items</button>
      ) : (
        <button type="button" aria-label="Delete page" title="Delete this page" disabled={pages.length < 2} onClick={() => (hasItems ? setSure(true) : onDelete())} className={btn}><Trash2 /></button>
      )}
      </>}
    </div>
    </div>
  );
}

function PagesList({ pages, cur, thumb, onGo, onReorder, onClose, down }: { down?: boolean; pages: BoardPage[]; cur: number; thumb: (i: number) => Promise<string | null>; onGo: (i: number) => void; onReorder: (from: number, to: number) => void; onClose: () => void }) {
  const [pics, setPics] = useState<(string | null)[]>([]);
  const [drag, setDrag] = useState<{ from: number; y: number; to: number } | null>(null);
  const rows = useRef<(HTMLLIElement | null)[]>([]);
  const box = useRef<HTMLDivElement>(null);
  useDialogFocus(box);
  useBackDismiss(true, onClose);
  const key = pages.map((p) => p.id).join();
  useEffect(() => {
    let gone = false;
    const made: string[] = [];
    void Promise.all(pages.map((_, i) => thumb(i).catch(() => null))).then((u) => { made.push(...u.filter((x): x is string => !!x)); if (!gone) setPics(u); else made.forEach((x) => URL.revokeObjectURL(x)); });
    return () => { gone = true; made.forEach((x) => URL.revokeObjectURL(x)); };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps -- a new order or page draws them again
  useEffect(() => {
    const away = (e: PointerEvent) => { if (box.current && !box.current.contains(e.target as Node) && !(e.target as HTMLElement).closest?.('[aria-label="Pages list"]')) onClose(); };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  }, [onClose]);
  const mids = () => rows.current.slice(0, pages.length).map((r) => { const b = r?.getBoundingClientRect(); return b ? b.top + b.height / 2 : 0; });
  return (
    <div ref={box} role="dialog" aria-label="Pages" onKeyDown={(e) => { if (e.key === "Escape") onClose(); }}
      style={{ "--pop-from": down ? "0 0" : "0 100%" } as React.CSSProperties}
      className={`mz-ink mz-ink-pop pointer-events-auto absolute left-0 z-20 flex max-h-[60vh] w-64 flex-col gap-1 overflow-y-auto rounded-2xl bg-[var(--color-panel)] p-2 ${down ? "top-full mt-2" : "bottom-full mb-2"}`}>
      <div className="flex items-baseline justify-between px-1 text-[var(--color-text-muted)]"><span>{pages.length} page{pages.length === 1 ? "" : "s"}</span>{pages.length > 1 && <small>drag the grip to reorder</small>}</div>
      <ol aria-label="Board pages, in order" className="flex flex-col gap-1">
        {pages.map((p, i) => (
          <li key={p.id} ref={(el) => { rows.current[i] = el; }}
            style={drag?.from === i ? { transform: `translateY(${drag.y}px)`, zIndex: 1, position: "relative" } : undefined}
            className={`flex items-center gap-2 rounded-xl border px-1.5 py-1 ${i === cur ? "border-[var(--color-accent)]" : "border-transparent"} ${drag && drag.to === i && drag.from !== i ? "bg-[color-mix(in_srgb,var(--color-accent)_12%,transparent)]" : "bg-[var(--color-panel)]"}`}>
            <button type="button" aria-current={i === cur || undefined} onClick={() => onGo(i)} className="flex min-w-0 flex-1 items-center gap-2 text-left">
              <b className="w-4 shrink-0 text-right tabular-nums text-[var(--color-text-muted)]">{i + 1}</b>
              <span className="grid h-10 w-14 shrink-0 place-items-center overflow-hidden rounded-md bg-[var(--color-bg)] shadow-[0_0_0_1px_var(--color-border)]">{pics[i] ? <img src={pics[i]!} alt="" className="max-h-full max-w-full" /> : null}</span>
              <span className="min-w-0 flex-1 truncate">{pageName(p, i)}</span>
            </button>
            {pages.length > 1 && (
              <span role="button" tabIndex={0} aria-label={`Move page ${i + 1}`} title="Drag to move (or Alt+Up and Alt+Down)" className="cursor-grab touch-none p-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                onKeyDown={(e) => { if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); const to = i + (e.key === "ArrowUp" ? -1 : 1); if (to >= 0 && to < pages.length) onReorder(i, to); } }}
                onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); setDrag({ from: i, y: 0, to: i }); (e.currentTarget as HTMLElement).dataset.y0 = String(e.clientY); }}
                onPointerMove={(e) => { if (drag?.from !== i) return; const y0 = Number((e.currentTarget as HTMLElement).dataset.y0); setDrag({ from: i, y: e.clientY - y0, to: dropIndex(mids(), i, e.clientY) }); }}
                onPointerUp={(e) => { if (drag?.from !== i) return; const to = dropIndex(mids(), i, e.clientY); setDrag(null); if (to !== i) onReorder(i, to); }}
                onPointerCancel={() => setDrag(null)}><GripVertical size={14} /></span>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}
