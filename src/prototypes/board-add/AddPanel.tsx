import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronLeft, PanelRight, PanelBottom, Search, X } from "lucide-react";
import type { AddCard, AddGroup } from "./models";

/**
 * Everything that can be put on a board, in one place.
 * `pop`: a card grid over the toolbar, opened by its Add button (or the menu's "Add here…").
 * `side`: a panel at the side with a search, whose cards drag onto the board (a tap puts one in the middle of the view).
 * A card that needs a choice first (which chat, which goal) shows its list in the same panel.
 * `onDock`: the pop-up's button that keeps it at the side (and the side panel's that lets it go back), when given.
 */
export function AddPanel({ groups, mode, onPick, onClose, onDock }: {
  groups: AddGroup[]; mode: "pop" | "side";
  onPick: (card: AddCard, row?: string, at?: { x: number; y: number }) => void; onClose: () => void; onDock?: () => void;
}) {
  const [open, setOpen] = useState<AddCard | null>(null), [q, setQ] = useState("");
  const ref = useRef<HTMLDivElement>(null), qRef = useRef<HTMLInputElement>(null);
  useEffect(() => { (mode === "side" ? qRef.current : ref.current)?.focus({ preventScroll: true }); }, [mode]);
  const shown = useMemo(() => {
    const s = q.trim().toLowerCase();
    if (!s) return groups;
    // A search also finds the things inside a card: "release" finds the chat of that name.
    return groups.map((g) => ({ ...g, cards: g.cards.filter((c) => `${c.label} ${c.blurb} ${c.pick?.rows.map((r) => r.label).join(" ") ?? ""}`.toLowerCase().includes(s)) })).filter((g) => g.cards.length);
  }, [groups, q]);
  const pick = (c: AddCard) => (c.pick ? setOpen(c) : onPick(c));
  const keys = (e: React.KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); if (open) setOpen(null); else onClose(); } };
  const side = mode === "side";

  const card = (c: AddCard) => (
    <button key={c.key} type="button" onClick={() => pick(c)} draggable={side && !c.pick}
      onDragStart={(e) => { e.dataTransfer.setData("text/x-mz-add", c.key); e.dataTransfer.effectAllowed = "copy"; }}
      className={`group flex min-w-0 rounded-xl text-left transition-colors hover:bg-[var(--color-panel-hover)] ${side ? "items-center gap-2.5 px-2 py-2 coarse:min-h-12" : "flex-col gap-1.5 border border-[var(--color-border)] p-2.5 coarse:min-h-24"}`}>
      <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-panel-hover)] text-[var(--color-text)] group-hover:bg-[var(--color-bg)]"><c.Icon size={17} strokeWidth={1.75} /></span>
      <span className="min-w-0">
        <span className="block truncate text-xs font-medium text-[var(--color-text)]">{c.label}{c.pick ? "…" : ""}</span>
        <span className={`block text-2xs leading-snug text-[var(--color-text-muted)] ${side ? "truncate" : "line-clamp-2"}`}>{c.blurb}</span>
      </span>
    </button>
  );

  return (
    <div ref={ref} role="dialog" aria-label="Add to the board" tabIndex={-1} onKeyDown={keys} onPointerDown={(e) => e.stopPropagation()}
      className={`mz-ink mz-ink-pop pointer-events-auto absolute z-40 flex flex-col bg-[var(--color-panel)] text-xs outline-none ${side
        ? "bottom-0 right-0 top-0 w-[19rem] max-w-full border-l border-[var(--color-border)] narrow:top-auto narrow:h-[62%] narrow:w-full narrow:rounded-t-2xl narrow:border-l-0 narrow:border-t"
        : "bottom-[4.25rem] left-1/2 max-h-[min(30rem,calc(100%-5.5rem))] w-[min(34rem,calc(100%-16px))] -translate-x-1/2 rounded-2xl"}`}>
      <div className="flex items-center gap-1 px-2 pt-2">
        {open ? <button type="button" onClick={() => setOpen(null)} className="flex items-center gap-1 rounded-lg px-1.5 py-1 font-medium hover:bg-[var(--color-panel-hover)]"><ChevronLeft size={15} />{open.pick!.title}</button>
          : side || onDock ? <label className="flex min-w-0 flex-1 items-center gap-1.5 rounded-lg bg-[var(--color-panel-hover)] px-2 py-1.5"><Search size={14} className="shrink-0 text-[var(--color-text-muted)]" />
            <input ref={qRef} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find something to add" aria-label="Find something to add" className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-[var(--color-text-muted)]" /></label>
          : <span className="px-1.5 py-1 font-medium">Add to the board</span>}
        {(open || !(side || onDock)) && <span className="flex-1" />}
        {onDock && <button type="button" aria-label={side ? "Back to a pop-up" : "Keep it at the side"} title={side ? "Back to a pop-up" : "Keep it at the side, to drag from"} onClick={onDock} className="rounded-lg p-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]">{side ? <PanelBottom size={15} /> : <PanelRight size={15} />}</button>}
        <button type="button" aria-label="Close" onClick={onClose} className="rounded-lg p-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"><X size={15} /></button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-2">
        {open ? (
          <div className="flex flex-col gap-0.5">
            {open.pick!.rows.map((r) => (
              <button key={r.label} type="button" draggable={side} onDragStart={(e) => { e.dataTransfer.setData("text/x-mz-add", `${open.key}\n${r.label}`); }}
                onClick={() => onPick(open, r.label)} className="flex items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-[var(--color-panel-hover)] coarse:min-h-11">
                <open.Icon size={15} className="shrink-0 text-[var(--color-text-muted)]" /><span className="min-w-0 flex-1 truncate">{r.label}</span>
                {r.hint && <span className="text-2xs text-[var(--color-text-muted)]">{r.hint}</span>}
              </button>
            ))}
          </div>
        ) : shown.length ? shown.map((g) => (
          <section key={g.title} className="mb-2 last:mb-0">
            <h3 className="px-1 pb-1 text-2xs font-medium text-[var(--color-text-muted)]">{g.title}</h3>
            <div className={side ? "flex flex-col gap-0.5" : "grid grid-cols-3 gap-1.5 narrow:grid-cols-2"}>{g.cards.map(card)}</div>
          </section>
        )) : <p className="px-2 py-6 text-center text-[var(--color-text-muted)]">Nothing called "{q}"</p>}
      </div>
      {side && !open && <p className="border-t border-[var(--color-border)] px-3 py-2 text-2xs text-[var(--color-text-muted)]">Drag a card onto the board, or tap it to put it in the middle.</p>}
    </div>
  );
}
