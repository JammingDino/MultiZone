import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, MoveLeft, MoveRight, Pencil, Plus, Trash2 } from "lucide-react";
import { pageName, type BoardPage } from "@/lib/boardPages";

const btn = "rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40";

/** The page strip under a board: previous and next, one tab a page, and add, rename, move and delete for the one in front. */
export function PageStrip({ pages, cur, hasItems, onGo, onAdd, onRename, onMove, onDelete, right }: {
  pages: BoardPage[]; cur: number; hasItems: boolean; /** at the bottom right, out of the zoom bar's way, not centred */ right?: boolean;
  onGo: (i: number) => void; onAdd: () => void; onRename: (name: string) => void; onMove: (by: -1 | 1) => void; onDelete: () => void;
}) {
  const [renaming, setRenaming] = useState(false);
  const [sure, setSure] = useState(false);
  useEffect(() => { setRenaming(false); setSure(false); }, [cur, pages.length]);
  const done = (v: string) => { setRenaming(false); if (v.trim() !== pages[cur].name) onRename(v.trim()); };
  return (
    <div role="group" aria-label="Pages" onKeyDown={(e) => e.stopPropagation()}
      className={`pointer-events-auto absolute bottom-2 ${right ? "right-2 max-w-[calc(100%-26rem)]" : "left-1/2 max-w-[calc(100%-1rem)] -translate-x-1/2"} flex items-center gap-0.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-1 py-0.5 text-xs shadow-sm`}>
      <button type="button" aria-label="Previous page" title="Previous page" disabled={cur === 0} onClick={() => onGo(cur - 1)} className={btn}><ChevronLeft size={14} /></button>
      <div role="tablist" aria-label="Board pages" className="flex min-w-0 gap-0.5 overflow-x-auto">
        {pages.map((p, i) => i === cur && renaming ? (
          <input key={p.id} autoFocus aria-label="Page name" defaultValue={p.name} placeholder={`Page ${i + 1}`} maxLength={100}
            onBlur={(e) => done(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); if (e.key === "Escape") { e.currentTarget.value = p.name; e.currentTarget.blur(); } }}
            className="w-28 rounded border border-[var(--color-accent)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none" />
        ) : (
          <button key={p.id} type="button" role="tab" aria-selected={i === cur} onClick={() => onGo(i)} onDoubleClick={() => i === cur && setRenaming(true)}
            className={`max-w-32 shrink-0 truncate rounded px-2 py-0.5 ${i === cur ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>{pageName(p, i)}</button>
        ))}
      </div>
      <button type="button" aria-label="Next page" title="Next page" disabled={cur === pages.length - 1} onClick={() => onGo(cur + 1)} className={btn}><ChevronRight size={14} /></button>
      <button type="button" aria-label="Add a page" title="Add a page after this one" onClick={onAdd} className={btn}><Plus size={14} /></button>
      <span className="mx-0.5 h-4 w-px bg-[var(--color-border)]" aria-hidden />
      <button type="button" aria-label="Rename page" title="Rename this page (or double-click its name)" onClick={() => setRenaming(true)} className={btn}><Pencil size={13} /></button>
      <button type="button" aria-label="Move page earlier" title="Move this page earlier" disabled={cur === 0} onClick={() => onMove(-1)} className={btn}><MoveLeft size={13} /></button>
      <button type="button" aria-label="Move page later" title="Move this page later" disabled={cur === pages.length - 1} onClick={() => onMove(1)} className={btn}><MoveRight size={13} /></button>
      {sure ? (
        <button type="button" aria-label="Delete page for sure" onClick={onDelete} className="rounded bg-[var(--color-danger,#e5484d)] px-1.5 py-0.5 text-white">Delete page and its items</button>
      ) : (
        <button type="button" aria-label="Delete page" title="Delete this page" disabled={pages.length < 2} onClick={() => (hasItems ? setSure(true) : onDelete())} className={btn}><Trash2 size={13} /></button>
      )}
    </div>
  );
}
