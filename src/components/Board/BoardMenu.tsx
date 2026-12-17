import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { LucideIcon } from "lucide-react";
import { ChevronRight } from "lucide-react";

/** One thing the board's right-click menu can do. `sub` opens that sub-menu instead of running. */
export interface MenuItem { label: string; Icon?: LucideIcon; run?: () => void; sub?: string; off?: boolean; danger?: boolean; on?: boolean; hint?: string; /** a small picture beside the row (a frame's), as an object URL made on demand */ pic?: () => Promise<string | null> }
export type MenuSection =
  | { k: "tiles"; items: MenuItem[] }
  | { k: "rows"; items: MenuItem[] }
  | { k: "title"; text: string }
  | { k: "swatches"; label: string; colours: string[]; value?: string; pick: (c: string) => void }
  | { k: "sizes"; label: string; value?: number; pick: (i: number) => void; /** how many to choose from, when not three */ of?: number; thinner?: () => void; thicker?: () => void };
export interface MenuModel { title: string; main: MenuSection[]; subs?: Record<string, MenuSection[]> }

const itemCls = "flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-[var(--color-panel-hover)] disabled:opacity-40";

/**
 * The board's right-click menu (the original's press menu): a row of tiles, then what suits what is under the pointer.
 * Opened by a right click, a pen's barrel button, or a long press. It closes after one action.
 * `held`: opened by a press that is still down, which slides to an item and lets go on it (BoardTab lights it, `data-hot`),
 * so it opens round the pointer, its tools one short slide away. `big`: for a finger.
 */
export function BoardMenu({ x, y, model, onClose, held, big }: { x: number; y: number; model: MenuModel; onClose: () => void; held?: boolean; big?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const [sub, setSub] = useState<string | null>(null);
  const [at, setAt] = useState({ left: x, top: y });
  // Keyboard: the menu takes focus when it opens (so Escape and the arrows work) and gives it back to the board when it closes.
  useEffect(() => {
    const back = document.activeElement as HTMLElement | null, board = ref.current?.closest<HTMLElement>("[data-board-tab]");
    ref.current?.focus({ preventScroll: true });
    return () => { (board ?? back)?.focus({ preventScroll: true }); };
  }, []);
  const arrow = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") return;
    const items = [...(ref.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled), [data-mg] button") ?? [])], i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (i + 1) % items.length : (i <= 0 ? items.length - 1 : i - 1);
    e.preventDefault(); e.stopPropagation(); items[next]?.focus();
  };
  // Kept wholly inside the board: measured once it is drawn, and again when a sub-menu changes its size.
  useLayoutEffect(() => {
    const el = ref.current, parent = el?.offsetParent as HTMLElement | null;
    if (!el || !parent) return;
    const [w, h, W, H] = [el.offsetWidth, el.offsetHeight, parent.clientWidth, parent.clientHeight];
    const near = held && !sub ? (el.children[1] as HTMLElement | undefined) : undefined; // the line between the menu's first two blocks goes under the pointer
    const [l, t] = near ? [x - w / 2, y - near.offsetTop - (near.tagName === "P" ? near.offsetHeight / 2 : -2)] : [x, y];
    setAt({ left: Math.max(4, Math.min(l, W - w - 4)), top: Math.max(4, Math.min(t, H - h - 4)) });
  }, [x, y, sub, model, held]);
  const sections = sub ? (model.subs?.[sub] ?? []) : model.main;
  const bare = !!held && !sub; // the quick menu's colours and sizes speak for themselves
  const go = (it: MenuItem) => { if (it.sub) setSub(it.sub); else if (it.run) { onClose(); it.run(); } };
  return (
    <div ref={ref} role="menu" aria-label="Board menu" data-board-menu style={{ left: at.left, top: at.top, maxHeight: "calc(100% - 8px)" }}
      onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.preventDefault()}
      tabIndex={-1}
      onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); if (sub) setSub(null); else onClose(); } else arrow(e); }}
      className={`pointer-events-auto absolute z-40 flex select-none ${big ? "w-[18rem] [&_button]:min-h-11" : "w-[15.5rem]"} outline-none max-w-[calc(100%-8px)] flex-col gap-1 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-1.5 text-xs shadow-lg`}>
      {sub && <button type="button" onClick={() => setSub(null)} className={`${itemCls} font-medium`}>← {model.title}</button>}
      {sections.map((s, n) => {
        if (s.k === "title") return <p key={n} className="px-2 pt-1 text-2xs uppercase tracking-wide text-[var(--color-text-muted)]">{s.text}</p>;
        if (s.k === "tiles") return (
          <div key={n} className="grid grid-cols-4 gap-1">
            {s.items.map((it) => (
              <button key={it.label} type="button" role="menuitem" disabled={it.off} title={it.hint} onClick={() => go(it)}
                className={`flex flex-col items-center gap-0.5 rounded px-1 py-1.5 hover:bg-[var(--color-panel-hover)] disabled:opacity-40 ${it.danger ? "text-[var(--color-danger,#e5484d)]" : ""} ${it.on ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : ""}`}>
                {it.Icon && <it.Icon size={16} />}<span className="text-2xs leading-tight">{it.label}</span>
              </button>
            ))}
          </div>
        );
        if (s.k === "rows") return (
          <div key={n} className="flex flex-col">
            {s.items.map((it) => (
              <button key={it.label} type="button" role="menuitem" aria-haspopup={it.sub ? "menu" : undefined} disabled={it.off} onClick={() => go(it)}
                className={`${itemCls} ${it.danger ? "text-[var(--color-danger,#e5484d)]" : ""} ${it.on ? "text-[var(--color-accent)]" : ""}`}>
                {it.pic ? <Pic make={it.pic} /> : it.Icon ? <it.Icon size={14} className="shrink-0" /> : <span className="w-3.5 shrink-0" />}
                <span className="min-w-0 flex-1 truncate">{it.label}</span>
                {it.hint && <span className="text-2xs text-[var(--color-text-muted)]">{it.hint}</span>}
                {it.sub && <ChevronRight size={13} className="text-[var(--color-text-muted)]" />}
              </button>
            ))}
          </div>
        );
        if (s.k === "swatches") return (
          <div key={n} role="group" data-mg aria-label={s.label} className="flex items-center px-1 py-0.5">
            <span className={`w-12 shrink-0 pl-1 text-[var(--color-text-muted)] ${bare ? "sr-only" : ""}`}>{s.label}</span>
            {s.colours.map((c) => (
              <button key={c} type="button" aria-label={`${s.label} ${c === "ink" ? "ink" : c}`} aria-pressed={s.value === c} onClick={() => { onClose(); s.pick(c); }}
                className="grid h-7 min-w-0 flex-1 place-items-center rounded-md">
                <span className={`h-5 w-5 max-w-full rounded-full border-2 ${s.value === c ? "border-[var(--color-accent)] ring-1 ring-[var(--color-accent)]" : "border-[var(--color-border)]"}`} style={{ background: c === "ink" ? "var(--color-text)" : c }} />
              </button>
            ))}
          </div>
        );
        return (
          <div key={n} role="group" data-mg aria-label={s.label} className="flex items-center gap-1 px-2 py-1">
            <span className={`w-12 shrink-0 text-[var(--color-text-muted)] ${bare ? "sr-only" : ""}`}>{s.label}</span>
            {s.thinner && <button type="button" aria-label="Thinner" title="Thinner" onClick={() => { onClose(); s.thinner?.(); }} className="rounded px-1.5 py-0.5 hover:bg-[var(--color-panel-hover)]">−</button>}
            {Array.from({ length: s.of ?? 3 }, (_, i) => (
              <button key={i} type="button" aria-label={s.of ? `Size ${i + 1}` : ["Thin", "Medium", "Thick"][i]} aria-pressed={s.value === i} onClick={() => { onClose(); s.pick(i); }}
                className={`flex h-7 min-w-6 flex-1 items-center justify-center rounded-md ${s.value === i ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)]" : "hover:bg-[var(--color-panel-hover)]"}`}>
                <span className="rounded-full bg-[var(--color-text)]" style={{ width: 3 + i * 2.5, height: 3 + i * 2.5 }} />
              </button>
            ))}
            {s.thicker && <button type="button" aria-label="Thicker" title="Thicker" onClick={() => { onClose(); s.thicker?.(); }} className="rounded px-1.5 py-0.5 hover:bg-[var(--color-panel-hover)]">+</button>}
          </div>
        );
      })}
    </div>
  );
}

/** A row's picture, made when the row shows and let go when it goes. */
function Pic({ make }: { make: () => Promise<string | null> }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let gone = false, made: string | null = null;
    void make().then((u) => { made = u; if (!gone) setUrl(u); else if (u) URL.revokeObjectURL(u); }).catch(() => undefined);
    return () => { gone = true; if (made) URL.revokeObjectURL(made); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps -- made once a row: the menu builds a new closure on each render
  return <span className="grid h-9 w-14 shrink-0 place-items-center overflow-hidden rounded border border-[var(--color-border)]">{url && <img src={url} alt="" className="max-h-full max-w-full" />}</span>;
}
