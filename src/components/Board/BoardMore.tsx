import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, ChevronDown, Maximize2, Minus, MoreHorizontal, Pencil, Plus, X, type LucideIcon } from "lucide-react";
import { useDeadline, waitText } from "@/lib/approvalClock";
import { APPROVAL_ATTR } from "@/lib/approvalHere";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { useApp } from "@/store/app";
import type { BoardPanels } from "@/lib/boardPanels";

/** Something the bars have no room for: its name in words, never a mark alone. `on`: it is out now. */
export interface More { label: string; Icon: LucideIcon; run: () => void; on?: boolean; hint?: string; disabled?: boolean }
export type { BoardPanels };

const NONE = {};
/** For the button that takes you to these chats: the approvals they wait on, so the top bar does not ask the same thing a second time. */
export function useAsks(chats: string[]): Record<string, string> {
  const keys = useApp((s) => chats.flatMap((c) => (s.pendingApprovalByChat[c] ?? []).map((a) => (a.zoneId ? `${c}::${a.zoneId}` : c))).join("\n"));
  return keys ? { [APPROVAL_ATTR]: keys } : NONE;
}

/** "2 need you", and how long is left before the first of them is refused by itself; `short`, in whole minutes. */
export function NeedCount({ n, asks, short }: { n: number; asks: Record<string, string>; short?: boolean }) {
  const at = useDeadline(asks[APPROVAL_ATTR] ?? ""), [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (typeof at !== "number") return;
    setNow(Date.now());
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [at]);
  const left = typeof at === "number" ? waitText(at, now) : "";
  return <>{n === 1 ? "1 needs you" : `${n} need you`}{left && <span aria-hidden className="mz-gc-left">{short ? left.replace(/( \d+s)? left$/, "") : left}</span>}</>;
}

/** A bar's "More": what it has no room for, by name, in a list over or under the button (`up`). */
export function MoreMenu({ items, up, onClose }: { items: More[]; up?: boolean; onClose: () => void }) {
  const me = useRef<HTMLDivElement>(null);
  useEffect(() => { me.current?.querySelector("button")?.focus({ preventScroll: true }); }, []);
  const step = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Escape" || e.key === "Tab") { onClose(); return; }
    const all = [...me.current!.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")], at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = e.key === "ArrowDown" ? at + 1 : e.key === "ArrowUp" ? at - 1 : e.key === "Home" ? 0 : e.key === "End" ? -1 : null;
    if (to !== null) { e.preventDefault(); all.at(to % all.length)?.focus(); }
  };
  return (
    <div ref={me} role="menu" aria-label="More" data-board-more className="mz-more mz-ink mz-ink-pop" data-up={up || undefined} onKeyDown={step} onPointerDown={(e) => e.stopPropagation()}>
      {items.map(({ label, Icon, run, on, hint, disabled }) => (
        <button key={label} type="button" role={on === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={on} disabled={disabled} onClick={() => { onClose(); run(); }}><Icon size={16} aria-hidden /><span>{label}</span>{hint && <kbd>{hint}</kbd>}</button>
      ))}
    </div>
  );
}

/** A phone's "More": the zoom, the pages, and everything else the board does, by name, in a sheet over its lower part. */
export function MoreSheet({ zoom, onZoom, onFit, pages, groups, onClose }: { zoom: number; onZoom: (k: number) => void; onFit: () => void; pages: ReactNode; groups: [string, More[]][]; onClose: () => void }) {
  useBackDismiss(true, onClose);
  return (
    <div role="dialog" aria-label="More" data-board-more className="mz-ph-sheet mz-ink pointer-events-auto" onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); }}>
      <div className="mz-ph-zoom" role="group" aria-label="Zoom">
        <button type="button" aria-label="Zoom out" onClick={() => onZoom(0.8)}><Minus size={20} /></button>
        <button type="button" aria-label="Zoom to 100%" onClick={() => onZoom(100 / zoom)}>{zoom}%</button>
        <button type="button" aria-label="Zoom in" onClick={() => onZoom(1.25)}><Plus size={20} /></button>
        <button type="button" onClick={() => { onClose(); onFit(); }}><Maximize2 size={17} />Fit</button>
        <button type="button" aria-label="Close" onClick={onClose}><X size={20} /></button>
      </div>
      <div className="mz-ph-pages">{pages}</div>
      {groups.map(([name, g]) => (
        <div key={name} role="group" aria-label={name} className="mz-ph-grid">
          {groups.length > 1 && <div aria-hidden className="mz-ph-h">{name}</div>}
          {g.map(({ label, Icon, run, on, disabled }) => <button key={label} type="button" aria-pressed={on} disabled={disabled} onClick={() => { onClose(); run(); }}><Icon size={20} aria-hidden /><span>{label}</span></button>)}
        </div>
      ))}
    </div>
  );
}

/**
 * A phone's one bar, along the bottom. While you look: from thing to thing (its name opens the list), all of the board, and into
 * drawing, adding and the rest. While you draw: `tools` instead, and Done.
 */
export function LookBar({ at, n, name, needs, asks, list, onHop, onList, onAll, onDraw, onAdd, onMore, more }: {
  at: number; n: number; name: string; needs: number; asks: Record<string, string>; /** its list is open */ list: boolean; more: boolean;
  onHop: (d: number) => void; onList: () => void; onAll: () => void; onDraw: () => void; onAdd: () => void; onMore: () => void;
}) {
  return (
    <>
      {n > 0 && <div role="group" aria-label="Move between the things on this board" className="mz-ph-hop">
        {n > 1 && <button type="button" aria-label="Previous" onClick={() => onHop(-1)}><ChevronLeft size={20} /></button>}
        <button type="button" className="mz-ph-name" {...asks} aria-expanded={list} aria-label={`${name}, ${at + 1} of ${n}${needs ? `, ${needs} ${needs === 1 ? "needs" : "need"} you` : ""}. Show the list`} onClick={onList}>
          <b>{name}</b><i data-needs={needs ? "" : undefined}>{needs ? <NeedCount n={needs} asks={asks} short /> : `${at + 1} of ${n}`}<ChevronDown size={12} aria-hidden /></i>
        </button>
        {n > 1 && <button type="button" aria-label="Next" onClick={() => onHop(1)}><ChevronRight size={20} /></button>}
      </div>}
      <button type="button" aria-label="Show the whole board" className={n ? "" : "mz-ph-wide"} onClick={onAll}><Maximize2 size={18} />{!n && "Fit"}</button>
      <button type="button" aria-label="Draw" className={n ? "" : "mz-ph-wide"} onClick={onDraw}><Pencil size={18} />{!n && "Draw"}</button>
      <button type="button" aria-label="Add to the board" aria-haspopup="dialog" className="mz-ph-add" onClick={onAdd}><Plus size={20} /></button>
      <button type="button" aria-label="More" aria-expanded={more} onClick={onMore}><MoreHorizontal size={20} /></button>
    </>
  );
}
