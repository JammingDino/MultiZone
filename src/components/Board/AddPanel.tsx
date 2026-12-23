import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { LucideIcon } from "lucide-react";
import { ChevronLeft, ChevronRight, PanelBottom, PanelRight, Search, X } from "lucide-react";
import { followDrag } from "@/lib/followDrag";
import { GRIP, findAdds, findRows, type AddCard, type AddGroup, type AddRow } from "./addMenu";

/** The most rows drawn at once; a search reaches the rest. */
const MOST = 80;
const iconBtn = "grid h-7 w-7 shrink-0 place-items-center rounded-lg text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:h-11 coarse:w-11";

/**
 * Everything that can be put on a board, in one place, with a search.
 * `pop`: a short list over the toolbar, opened by its Add button.
 * `side`: a panel beside the board, whose cards drag onto it by mouse, pen or finger (a tap puts one in the middle of the view).
 * `sheet`: the same along the bottom, where the board has no room for a panel beside it (a phone).
 * Beside the board each says what it is for; in the other two that is said along the bottom, of the one pointed at.
 * A card that needs a choice first (which chat, which goal) shows its list in the same panel.
 * `sizeOf`: how big a thing will be on screen, for the outline that is dragged; `focus`: opened by hand, so it takes the keys.
 */
export function AddPanel({ groups, mode, focus = true, onPick, onClose, onDock, sizeOf, style }: {
  groups: AddGroup[]; mode: "pop" | "side" | "sheet"; focus?: boolean; style?: React.CSSProperties;
  onPick: (card: AddCard, row?: AddRow, at?: { x: number; y: number }) => void; onClose: () => void; onDock?: () => void;
  sizeOf?: (card: AddCard, row?: AddRow) => { w: number; h: number; zoom: number } | null;
}) {
  const [openKey, setOpenKey] = useState<string | null>(null), [q, setQ] = useState(""), [about, setAbout] = useState("");
  const open = openKey ? groups.flatMap((g) => g.cards).find((c) => c.key === openKey && c.pick) : undefined;
  const ref = useRef<HTMLDivElement>(null), qRef = useRef<HTMLInputElement>(null);
  const pop = mode === "pop", short = mode !== "side";
  // The search takes the keys, except by touch, where that would bring up a keyboard over half the panel.
  const toSearch = () => (matchMedia("(pointer: coarse)").matches ? ref.current : qRef.current)?.focus({ preventScroll: true });
  useEffect(() => { if (focus) toSearch(); }, [mode]); // eslint-disable-line react-hooks/exhaustive-deps -- as it opens
  const found = useMemo(() => (open ? { groups: [], rows: findRows(open.pick!.rows, q).map((row) => ({ card: open, row })) } : findAdds(groups, q)), [groups, open, q]);

  const enter = (key: string | null) => { setOpenKey(key); setQ(""); setAbout(""); toSearch(); };
  const pick = (c: AddCard, r?: AddRow) => (c.pick && !r ? enter(c.key) : onPick(c, r));

  // ── The keys: Esc a step back, then closed; arrows between the cards; Enter in the search takes the first one found ──
  const items = () => [...(ref.current?.querySelectorAll<HTMLElement>("[data-add-item]") ?? [])];
  const keys = (e: React.KeyboardEvent) => {
    if (!e.ctrlKey && !e.metaKey) e.stopPropagation(); // a letter here is not a tool of the board's
    if (e.key === "Escape") { e.preventDefault(); if (open) enter(null); else onClose(); return; }
    const inQ = e.target === qRef.current, all = items(), i = all.indexOf(document.activeElement as HTMLElement);
    if (inQ && e.key === "Enter") { e.preventDefault(); if (q.trim() || open) all[0]?.click(); return; }
    if (!e.key.startsWith("Arrow") || !all.length) return;
    if (inQ && (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "ArrowUp")) return; // the caret's
    e.preventDefault();
    if (i < 0) { all[0]!.focus(); return; }
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") { all[i + (e.key === "ArrowRight" ? 1 : -1)]?.focus(); return; }
    // Up and down: the nearest across in the next row, wherever the groups' edges fall.
    const down = e.key === "ArrowDown", at = all[i]!.getBoundingClientRect(), mid = at.left + at.width / 2;
    const rows = all.map((el) => ({ el, b: el.getBoundingClientRect() })).filter(({ b }) => (down ? b.top > at.top + 2 : b.top < at.top - 2));
    if (!rows.length) { if (!down) qRef.current?.focus(); return; }
    const next = down ? Math.min(...rows.map((r) => r.b.top)) : Math.max(...rows.map((r) => r.b.top));
    rows.filter((r) => Math.abs(r.b.top - next) < 2).sort((a, b) => Math.abs(a.b.left + a.b.width / 2 - mid) - Math.abs(b.b.left + b.b.width / 2 - mid))[0]!.el.focus();
  };

  // ── Dragging ── pointer events, as every drag in the app: the browser's own drag-and-drop is off here, and a finger has none.
  const dragged = useRef(false), ghost = useRef<HTMLDivElement>(null), outline = useRef<HTMLSpanElement>(null), hand = useRef({ x: 0, y: 0, over: false });
  const [drag, setDrag] = useState<{ card: AddCard; row?: AddRow; size: { w: number; h: number; zoom: number } | null; /** the board in sight, which the outline stays inside */ clip: { left: number; top: number; width: number; height: number } } | null>(null);
  const follow = useRef(() => {});
  follow.current = () => {
    const el = ghost.current, { x, y, over } = hand.current;
    if (!el) return;
    el.style.transform = `translate(${x}px, ${y}px)`;
    el.toggleAttribute("data-over", over);
    const o = outline.current;
    if (!o || !drag?.size) return;
    o.style.visibility = over ? "visible" : "hidden";
    o.style.transform = `translate(${x - drag.clip.left - drag.size.w / 2}px, ${y - drag.clip.top - Math.min(GRIP * drag.size.zoom, drag.size.h / 2)}px)`;
  };
  const start = (e: React.PointerEvent<HTMLElement>, card: AddCard, row?: AddRow) => {
    dragged.current = false; // a finger's drag ends without a click to clear it
    if (pop || (e.pointerType === "mouse" && e.button !== 0) || (card.pick && !row)) return;
    const board = ref.current?.parentElement?.closest("[data-board-tab]") ?? ref.current?.parentElement?.querySelector("[data-board-tab]"); // the sheet lies in the board, the side panel beside it
    followDrag(e, (x, y, phase) => {
      const under = phase === "cancel" ? null : document.elementFromPoint(x, y), over = !!under && !!board?.contains(under) && !under.closest("[data-board-add]");
      hand.current = { x, y, over };
      if (phase === "move") { follow.current(); return; }
      setDrag(null);
      if (phase === "drop" && over) onPick(card, row, { x, y });
    }, dragged, () => {
      const b = board?.getBoundingClientRect() ?? new DOMRect(), end = mode === "sheet" ? ref.current!.getBoundingClientRect().top : b.bottom;
      setDrag({ card, row, size: sizeOf?.(card, row) ?? null, clip: { left: b.left, top: b.top, width: b.width, height: end - b.top } });
    }, true);
  };
  const press = (card: AddCard, row?: AddRow) => ({
    "data-add-item": "", onPointerDown: (e: React.PointerEvent<HTMLElement>) => start(e, card, row),
    onClick: (e: React.MouseEvent) => { if (e.detail && dragged.current) { dragged.current = false; return; } pick(card, row); }, // the click that ends a drag is not a tap
  });

  const card = (c: AddCard) => (
    <button key={c.key} type="button" {...press(c)} {...(short && { "aria-description": c.blurb, onPointerEnter: () => setAbout(c.blurb), onFocus: () => setAbout(c.blurb) })}
      className={`group flex min-w-0 items-center text-left transition-colors hover:bg-[var(--color-panel-hover)] ${short ? "gap-2 rounded-lg px-2 py-1.5 coarse:min-h-11" : "gap-2.5 rounded-xl px-2 py-1.5 coarse:min-h-12"} ${pop ? "" : `touch-pan-y ${c.pick ? "" : "cursor-grab"}`}`}>
      {short ? <c.Icon size={16} strokeWidth={1.75} className="shrink-0 text-[var(--color-text-muted)] group-hover:text-[var(--color-text)]" />
        : <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--color-panel-hover)] text-[var(--color-text)] group-hover:bg-[var(--color-bg)]"><c.Icon size={17} strokeWidth={1.75} /></span>}
      <span className="min-w-0 flex-1">
        <span className="block truncate text-xs font-medium text-[var(--color-text)]">{c.label}{c.pick ? "…" : ""}</span>
        {!short && <span className="block truncate text-2xs coarse:text-xs leading-snug text-[var(--color-text-muted)]">{c.blurb}</span>}
      </span>
      {!pop && c.pick && <ChevronRight size={14} className="shrink-0 text-[var(--color-text-muted)]" />}
    </button>
  );
  const row = (c: AddCard, r: AddRow, from?: string) => {
    const Icon: LucideIcon = r.Icon ?? c.Icon;
    return (
      <button key={`${c.key} ${r.id}`} type="button" title={r.label} {...press(c, r)}
        className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-[var(--color-panel-hover)] coarse:min-h-11 ${pop ? "" : "cursor-grab touch-pan-y"}`}>
        <Icon size={15} className="shrink-0 text-[var(--color-text-muted)]" /><span className="min-w-0 flex-1 truncate">{r.label}</span>
        {(from ?? r.hint) && <span className="shrink-0 text-2xs coarse:text-xs text-[var(--color-text-muted)]">{from ?? r.hint}</span>}
      </button>
    );
  };
  const shown = found.rows.slice(0, MOST), dockSays = pop ? (onDock ? "Keep it open, to drag from" : "") : "Back to a pop-up";
  const InHand = drag?.row?.Icon ?? drag?.card.Icon ?? Search;
  const nothing = !found.groups.length && !found.rows.length;

  return (
    <div ref={ref} role="dialog" aria-label="Add to the board" data-board-add={mode} tabIndex={-1} onKeyDown={keys} onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => { if (e.target !== qRef.current) e.preventDefault(); }}
      style={style}
      className={`pointer-events-auto flex select-none flex-col bg-[var(--color-panel)] text-xs outline-none ${mode === "side" ? "mz-own-scale w-[272px] shrink-0 border-l border-[var(--color-border)]"
        : `mz-ink mz-ink-pop absolute z-40 ${pop ? "inset-x-2 mx-auto max-w-[544px] rounded-2xl" : "inset-x-0 bottom-0 rounded-t-2xl"}`}`}>
      <div className="flex items-center gap-1 px-2 pt-2">
        {open && <button type="button" aria-label="Back to everything" title="Back to everything" onClick={() => enter(null)} className={iconBtn}><ChevronLeft size={16} /></button>}
        <label className="flex min-w-0 flex-1 items-center gap-1.5 rounded-lg bg-[var(--color-panel-hover)] px-2 py-1.5 coarse:h-11 coarse:py-0"><Search size={14} className="shrink-0 text-[var(--color-text-muted)]" />
          <input ref={qRef} value={q} onChange={(e) => setQ(e.target.value)} placeholder={open ? `${open.pick!.title}?` : "Find something to add"} aria-label="Find something to add" className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-[var(--color-text-muted)]" /></label>
        {onDock && <button type="button" aria-label={dockSays} title={dockSays} onClick={onDock} className={iconBtn}>{pop ? <PanelRight size={15} /> : <PanelBottom size={15} />}</button>}
        <button type="button" aria-label="Close" title="Close (Esc)" onClick={onClose} className={iconBtn}><X size={15} /></button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-2">
        {found.groups.map((g) => (
          <section key={g.title} className="mb-2 last:mb-0">
            <h3 className="px-1 pb-1 text-2xs coarse:text-xs font-medium text-[var(--color-text-muted)]">{g.title}</h3>
            <div className={pop ? "grid grid-cols-[repeat(auto-fill,minmax(148px,1fr))] gap-x-1.5" : mode === "sheet" ? "grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-x-1.5" : "flex flex-col gap-0.5"}>{g.cards.map(card)}</div>
          </section>
        ))}
        {shown.length > 0 && (
          <section>
            <h3 className="px-1 pb-1 text-2xs coarse:text-xs font-medium text-[var(--color-text-muted)]">{open ? open.pick!.title : "Yours"}</h3>
            {shown.map((r) => row(r.card, r.row, open ? undefined : r.card.label.replace(/^An? /, "").replace(/^./, (l) => l.toUpperCase())))}
            {found.rows.length > MOST && <p className="px-2 py-1.5 text-2xs coarse:text-xs text-[var(--color-text-muted)]">{found.rows.length - MOST} more: type to find one</p>}
          </section>
        )}
        {nothing && <p className="px-2 py-6 text-center text-[var(--color-text-muted)]">{q.trim() ? `Nothing called "${q.trim()}"` : open?.pick!.none}</p>}
        {open?.pick!.note && <p className="px-2 pt-2 text-2xs coarse:text-xs text-[var(--color-text-muted)]">{open.pick!.note}</p>}
      </div>
      {pop && found.groups.length > 0 && <p aria-hidden className="h-7 shrink-0 truncate border-t border-[var(--color-border)] px-3 pt-1 text-2xs text-[var(--color-text-muted)] coarse:hidden">{about}</p>} {/* what the pointer is over; a finger has no hover, and the line read as a stray item */}
      {!pop && sizeOf && <p className="border-t border-[var(--color-border)] px-3 py-2 text-2xs coarse:text-xs text-[var(--color-text-muted)]">{about || <><span className="coarse:hidden">Drag onto the board, or click to put it in the middle.</span><span className="hidden coarse:inline">Hold, then drag onto the board. Or tap to put it in the middle.</span></>}</p>}
      {drag && createPortal( // what is in the hand: its name, and over the board the outline of where it lands, at its size there
        <div ref={(el) => { if (el) follow.current(); }} className="pointer-events-none">
          {drag.size && <div className="fixed z-[90] overflow-hidden" style={drag.clip}><span ref={outline} style={{ width: drag.size.w, height: drag.size.h, visibility: "hidden" }} className="absolute left-0 top-0 rounded-xl border-2 border-dashed border-[var(--color-accent)] bg-[color-mix(in_srgb,var(--color-accent)_10%,transparent)]" /></div>}
          <div ref={ghost} className="fixed left-0 top-0 z-[91] opacity-70 data-[over]:opacity-100">
            <span className="absolute left-3 top-3 flex w-max max-w-56 items-center gap-2 rounded-full bg-[var(--color-panel)] px-3 py-1.5 text-xs font-medium text-[var(--color-text)] shadow-lg"><InHand size={15} className="shrink-0" /><span className="truncate">{drag.row?.label ?? drag.card.label}</span></span>
          </div>
        </div>, document.body)}
    </div>
  );
}
