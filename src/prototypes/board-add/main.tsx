// The design page for the board's Add menu: today's right-click menu beside three slimmer ways, on a stand-in board.
// Built into one file by scripts/build-prototype.mjs; the menu is the app's own BoardMenu, the panel the AddPanel that would ship.
import "../../styles.css";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import type { LucideIcon } from "lucide-react";
import { Circle, Eraser, Hand, Highlighter, MessageSquarePlus, MousePointer2, Pen, Plus, Ruler, Sigma, StickyNote, Type, ArrowUpRight, Crosshair } from "lucide-react";
import { BoardMenu } from "../../components/Board/BoardMenu";
import { AddPanel } from "./AddPanel";
import { ADD_GROUPS, countMain, menuFor, type AddCard, type Variant } from "./models";

const WAYS: { v: Variant; name: string; says: string }[] = [
  { v: "today", name: "Today", says: "Every Grid item is its own row, after the tools, pen setups, measuring and the board's commands." },
  { v: "a", name: "A · One Add row", says: "The menu keeps paste, the tools and pen setups. Everything that puts something on the board sits behind one Add here… row, grouped. Measuring and the board's own commands get a row each." },
  { v: "b", name: "B · Add on the toolbar", says: "A new Add button at the end of the toolbar opens a card grid. The menu's Add here… row opens the same grid, and things land where you clicked." },
  { v: "c", name: "C · Add panel at the side", says: "Add opens a panel at the side (a sheet from the bottom on a phone), with a search. You drag cards onto the board, the way n8n adds steps. Most room to grow when automations get their own steps." },
];

interface Placed { id: number; x: number; y: number; title: string; kind: string; Icon: LucideIcon }
const KIND: Record<string, string> = { "new-chat": "Chat", chat: "Chat", goal: "Goal", auto: "Automation", fill: "Filling frame", window: "Window", "w-chats": "Widget", "w-needs": "Widget", "w-spend": "Widget", "w-week": "Widget", calc: "Calc block", graph: "Graph", page: "Page", frame: "Frame" };
const cardOf = (k: string) => ADD_GROUPS.flatMap((g) => g.cards).find((c) => c.key === k);

function useHostTheme() { // the artifact viewer's theme: its data-theme when set, else the system's
  useEffect(() => {
    const html = document.documentElement, mq = matchMedia("(prefers-color-scheme: dark)");
    const set = () => { const t = html.getAttribute("data-theme"); html.classList.toggle("light", t ? t === "light" : !mq.matches); };
    set(); mq.addEventListener("change", set);
    const ob = new MutationObserver(set); ob.observe(html, { attributes: true, attributeFilter: ["data-theme"] });
    return () => { mq.removeEventListener("change", set); ob.disconnect(); };
  }, []);
}

function Page() {
  useHostTheme();
  const [v, setV] = useState<Variant>("today");
  const [menu, setMenu] = useState<{ x: number; y: number; big: boolean } | null>(null);
  const [add, setAdd] = useState<{ x: number; y: number } | null>(null); // the Add panel, and where its things land
  const [placed, setPlaced] = useState<Placed[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const board = useRef<HTMLDivElement>(null), hold = useRef(0), seq = useRef(1);
  useEffect(() => { if (!note) return; const t = setTimeout(() => setNote(null), 1600); return () => clearTimeout(t); }, [note]);
  useEffect(() => { setMenu(null); setAdd(null); }, [v]);

  const middle = () => { const b = board.current!; return { x: b.clientWidth / 2, y: b.clientHeight / 2 - 40 }; };
  const put = (kind: string, title: string, Icon: LucideIcon, at = add ?? (menu ? { x: menu.x, y: menu.y } : middle())) => {
    setPlaced((p) => [...p, { id: seq.current++, x: at.x, y: at.y, title, kind, Icon }]); setAdd(null); setNote(`Added: ${title}`);
  };
  const model = menuFor(v, { place: (k, t, I) => put(k, t, I), note: setNote, openAdd: () => setAdd(menu ? { x: menu.x, y: menu.y } : middle()) });
  const openMenu = (x: number, y: number, big: boolean) => { setAdd(null); setMenu({ x, y, big }); };
  const local = (e: { clientX: number; clientY: number }) => { const r = board.current!.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  const way = WAYS.find((w) => w.v === v)!;

  const tool = (Icon: LucideIcon, label: string, on = false) => (
    <button type="button" aria-label={label} title={label} aria-pressed={on} onClick={() => setNote(label)}
      className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-full ${on ? "mz-ink-on" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}><Icon size={20} strokeWidth={1.75} /></button>
  );
  const gap = <span aria-hidden className="mx-1 h-6 w-px shrink-0 bg-[var(--color-border)]" />;

  return (
    <div className="flex h-dvh flex-col bg-[var(--color-bg)] text-[var(--color-text)]">
      <header className="flex flex-col gap-2 border-b border-[var(--color-border)] px-4 pb-3 pt-3">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h1 className="text-base font-semibold">Board menu: three slimmer ways</h1>
          <span className="text-xs text-[var(--color-text-muted)]">Right-click the board (or press and hold). Add a few things.</span>
        </div>
        <div role="tablist" aria-label="Which way" className="flex gap-1 overflow-x-auto">
          {WAYS.map((w) => (
            <button key={w.v} role="tab" type="button" aria-selected={v === w.v} onClick={() => setV(w.v)}
              className={`shrink-0 rounded-full px-3 py-1.5 text-xs ${v === w.v ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-panel)] hover:bg-[var(--color-panel-hover)]"}`}>{w.name}</button>
          ))}
        </div>
        <p className="max-w-[46rem] text-xs leading-relaxed text-[var(--color-text-muted)]">{way.says} <span className="whitespace-nowrap font-medium text-[var(--color-text)]">{countMain(model)} things on the menu's first screen.</span></p>
      </header>

      <div ref={board} data-board-tab="proto" tabIndex={0} className="relative min-h-0 flex-1 overflow-hidden outline-none"
        style={{ backgroundImage: "radial-gradient(color-mix(in srgb, var(--color-text) 16%, transparent) 1px, transparent 1px)", backgroundSize: "22px 22px", "--ink-now": "var(--color-text)", "--on-ink": "var(--color-bg)", touchAction: "none" } as React.CSSProperties}
        onContextMenu={(e) => { e.preventDefault(); const p = local(e); openMenu(p.x, p.y, false); }}
        onPointerDown={(e) => {
          setMenu(null); if (v !== "c") setAdd(null);
          if (e.pointerType !== "mouse") { const p = local(e); window.clearTimeout(hold.current); hold.current = window.setTimeout(() => openMenu(p.x, p.y, true), 450); }
        }}
        onPointerUp={() => window.clearTimeout(hold.current)} onPointerMove={() => window.clearTimeout(hold.current)}
        onDragOver={(e) => { if (e.dataTransfer.types.includes("text/x-mz-add")) e.preventDefault(); }}
        onDrop={(e) => { const [k, row] = e.dataTransfer.getData("text/x-mz-add").split("\n"); const c = cardOf(k!); if (c) { e.preventDefault(); put(k!, row ?? c.label, c.Icon, local(e)); } }}>

        {placed.length === 0 && <p className="pointer-events-none absolute inset-x-0 top-[38%] text-center text-sm text-[var(--color-text-muted)]">An empty board. Right-click anywhere.</p>}
        {placed.map((p) => (
          <div key={p.id} className="mz-ink absolute flex w-52 -translate-x-1/2 -translate-y-1/2 flex-col gap-1 rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-2.5 text-xs" style={{ left: p.x, top: p.y }}>
            <span className="flex items-center gap-1.5 text-2xs text-[var(--color-text-muted)]"><p.Icon size={13} />{KIND[p.kind] ?? p.kind}</span>
            <span className="truncate font-medium">{p.title}</span>
          </div>
        ))}

        {menu && <BoardMenu x={menu.x} y={menu.y} big={menu.big} model={model} onClose={() => setMenu(null)} />}
        {add && v !== "today" && v !== "a" && (
          <AddPanel groups={ADD_GROUPS} mode={v === "c" ? "side" : "pop"} onClose={() => setAdd(null)}
            onPick={(c: AddCard, row?: string) => put(c.key, row ?? c.label, c.Icon)} />
        )}

        <div className={`pointer-events-none absolute inset-x-0 bottom-3 flex justify-center px-2 ${add && v === "c" ? "pr-[19.5rem] narrow:pr-2" : ""}`}>
          <div role="toolbar" aria-label="Board tools" className="mz-ink pointer-events-auto flex min-w-0 max-w-full items-center rounded-full bg-[var(--color-panel)] p-1.5">
            <div className="flex min-w-0 items-center gap-1 overflow-x-auto">
              {tool(MousePointer2, "Select")}{tool(Pen, "Pen", true)}{tool(Highlighter, "Highlighter")}{tool(Eraser, "Eraser")}{gap}
              {tool(Circle, "Shapes and arrows")}{tool(Type, "Text")}{tool(StickyNote, "Sticky note")}{tool(MessageSquarePlus, "Chat")}{tool(ArrowUpRight, "Connectors")}{tool(Ruler, "Measuring")}{tool(Sigma, "Graphs, maths, symbols and frames")}{gap}
              {tool(Crosshair, "Laser pointer")}{tool(Hand, "Pan")}
              {(v === "b" || v === "c") && <>{gap}
                <button type="button" aria-label="Add to the board" aria-expanded={!!add} onPointerDown={(e) => e.stopPropagation()} onClick={() => setAdd(add ? null : middle())}
                  className={`flex h-11 shrink-0 items-center gap-1.5 rounded-full px-3.5 text-xs font-medium ${add ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}><Plus size={18} strokeWidth={2} />Add</button></>}
            </div>
          </div>
        </div>
        {note && <div role="status" className="mz-ink pointer-events-none absolute left-1/2 top-3 -translate-x-1/2 rounded-full bg-[var(--color-panel)] px-3 py-1.5 text-xs">{note}</div>}
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Page />);
