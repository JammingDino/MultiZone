// The board's empty-space right-click menu, today and three slimmer ways, in BoardMenu's own model.
// The chosen way is in the app: buildMenu in BoardTab.tsx, and the Add list in components/Board/addMenu.ts.
import type { LucideIcon } from "lucide-react";
import {
  Activity, AppWindow, Bell, Bookmark, BookmarkPlus, BoxSelect, Calculator, CircleDollarSign, ClipboardPaste, Crosshair, Eraser, Expand,
  FileText, Flag, Frame, Highlighter, History, ImageDown, Info, LayoutGrid, Lasso, List, Maximize2, MessageSquare,
  MessageSquarePlus, Mic, MousePointer2, Package, Pen, Pencil, Presentation, Redo2, Ruler, Search, StickyNote, TerminalSquare, Type, Undo2, Zap,
} from "lucide-react";
import type { MenuItem, MenuModel, MenuSection } from "../../components/Board/BoardMenu";
import { addGroups, addSections } from "../../components/Board/addMenu";

export type Variant = "today" | "all";
export interface Acts { place: (kind: string, title: string, Icon: LucideIcon) => void; note: (text: string) => void; openAdd: () => void }

// Sample names: the prototype has no data of its own. The list itself is the app's (components/Board/addMenu.ts).
const CHATS = ["Sync conflict on the phone", "Release notes for 0.23.10", "Board export as PDF", "Tidy the settings page", "Voice notes trial"];
export const ADD_GROUPS = addGroups({
  chats: CHATS.map((title, i) => ({ id: `c${i}`, title, updatedAt: -i })),
  goals: [["Workings parity", 7, 12], ["Faster start-up", 4, 5], ["Phone polish", 2, 9]].map(([title, itemsMerged, itemsTotal], i) => ({ id: `g${i}`, title: String(title), itemsMerged: Number(itemsMerged), itemsTotal: Number(itemsTotal) })),
  autos: [["Morning summary", true], ["Back up boards", true], ["Watch the release", false]].map(([name, enabled], i) => ({ id: `a${i}`, name: String(name), enabled: !!enabled })),
  projects: ["MultiZone", "House plans", "Electronics bench"].map((name, i) => ({ id: `p${i}`, name, updatedAt: -i })),
  tabs: [], notes: [], front: { title: CHATS[0]! },
});
const cardOf = (k: string) => ADD_GROUPS.flatMap((g) => g.cards).find((c) => c.key === k)!;

const A = (label: string, Icon: LucideIcon, run: () => void, o: Partial<MenuItem> = {}): MenuItem => ({ label, Icon, run, ...o });

export function menuFor(v: Variant, acts: Acts): MenuModel {
  const n = (t: string) => () => acts.note(t);
  const top: MenuSection = { k: "tiles", items: [A("Paste here", ClipboardPaste, n("Pasted")), A("Select all", BoxSelect, n("Selected all")), A("Fit view", Maximize2, n("Fitted")), A("Frame here", Frame, () => acts.place("frame", "Frame", Frame))] };
  const tools: MenuSection[] = [
    { k: "title", text: "Tool" },
    { k: "tiles", items: [A("Pen", Pen, n("Pen")), A("Highlight", Highlighter, n("Highlighter")), A("Eraser", Eraser, n("Eraser")), A("Select", MousePointer2, n("Select"))] },
    { k: "tiles", items: [A("Laser", Crosshair, n("Laser")), A("Lasso", Lasso, n("Lasso")), A("Text", Type, n("Text")), A("Note", StickyNote, n("Note"))] },
  ];
  const pens: MenuSection[] = [{ k: "title", text: "Pen setups" }, { k: "rows", items: [A("Fine black", Bookmark, n("Fine black"), { hint: "Alt+1" }), A("Red marker", Bookmark, n("Red marker"), { hint: "Alt+2" }), A("Keep this pen as a setup", BookmarkPlus, n("Kept"))] }];
  const undo: MenuSection = { k: "tiles", items: [A("Undo", Undo2, n("Undone")), A("Redo", Redo2, n("Redone"), { off: true })] };
  const boardRows = [
    A("Search the board", Search, n("Search"), { hint: "Ctrl+F" }), A("Export…", ImageDown, n("Export")), A("Save the board as PDF…", ImageDown, n("PDF")),
    A("Present", Presentation, n("Present"), { hint: "F5" }), A("Clear the board of panels", Expand, n("Panels hidden"), { hint: "Ctrl+\\" }),
    A("Board history…", History, n("History"), { hint: "Ctrl+Shift+H" }), A("Board info…", Info, n("Info")),
    A("Record a meeting (notebook)", Mic, n("Notebook")), A("Share as a pack…", Package, n("Share")), A("Chisel nib", Pencil, n("Chisel nib")),
  ];
  const measureRows = [A("Calculator", Calculator, n("Calculator"), { hint: "Ctrl+Shift+K" }), A("Measure from here", Ruler, n("Measure")), A("Set drawing scale…", Ruler, n("Scale"))];
  const add = addSections(ADD_GROUPS, (key, row) => { const c = cardOf(key); acts.place(key, c.pick?.rows.find((r) => r.id === row)?.label ?? c.label, c.Icon); });

  if (v === "today") {
    // Today's list, in today's order (BoardTab.tsx buildMenu): every Grid item is its own row.
    const chat = add.subs.chat!, goal = add.subs.goal!, auto = add.subs.auto!, fill = add.subs.fill!, win = add.subs.window!;
    return { title: "Board", subs: { chat, goal, auto, fill, window: win, widgets: add.main.slice(2, 4) }, main: [top, ...tools, ...pens,
      { k: "rows", items: [
        A("Calculator", Calculator, n("Calculator"), { hint: "Ctrl+Shift+K" }), A("Measure from here", Ruler, n("Measure")),
        A("New calc block here", Calculator, () => acts.place("calc", "Calc block", Calculator)), A("Set drawing scale…", Ruler, n("Scale")),
        A("New chat here", MessageSquarePlus, () => acts.place("new-chat", "New chat", MessageSquarePlus), { hint: "J" }),
        { label: "Put a chat here…", Icon: MessageSquare, sub: "chat" }, { label: "Put a goal here…", Icon: Flag, sub: "goal" },
        { label: "Put an automation here…", Icon: Zap, sub: "auto" }, { label: "A frame that fills itself…", Icon: LayoutGrid, sub: "fill" },
        { label: "Put a widget here…", Icon: Bell, sub: "widgets" }, { label: "Put a window here…", Icon: TerminalSquare, sub: "window" },
        A("New graph here", Activity, () => acts.place("graph", "Graph", Activity)), A("New page here", FileText, () => acts.place("page", "Page", FileText)),
        ...boardRows,
      ] }, undo] };
  }
  // Together: everything that puts something on the board behind one "Add here…" row (grouped sub-menus, landing where you
  // clicked), measuring and the board's own commands behind a row each. The toolbar's Add button opens the same list as cards.
  return { title: "Board", subs: { add: add.main, board: [{ k: "rows", items: boardRows }], measure: [{ k: "rows", items: measureRows }], ...add.subs }, main: [top, ...tools,
    { k: "rows", items: [{ label: "Add here…", Icon: LayoutGrid, sub: "add" }, { label: "Measure…", Icon: Ruler, sub: "measure" }, { label: "Board…", Icon: Info, sub: "board" }] },
    ...pens, undo] };
}

/** How many rows and tiles a model shows before any sub-menu: the "how full is it" number. */
export const countMain = (m: MenuModel) => m.main.reduce((s, x) => s + (x.k === "rows" || x.k === "tiles" ? x.items.length : 0), 0);
