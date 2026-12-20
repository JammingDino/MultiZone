// The board's empty-space right-click menu, today and three slimmer ways, in BoardMenu's own model.
// The chosen way is ported into buildMenu in BoardTab.tsx; the Add groups below become the real Add panel's list.
import type { LucideIcon } from "lucide-react";
import {
  Activity, AppWindow, Bell, Bookmark, BookmarkPlus, BoxSelect, Calculator, CircleDollarSign, ClipboardPaste, Crosshair, Eraser, Expand,
  FileText, Flag, Frame, Highlighter, History, ImageDown, Info, LayoutGrid, Lasso, List, Maximize2, MessageSquare,
  MessageSquarePlus, Mic, MousePointer2, Package, Pen, Pencil, Presentation, Redo2, Ruler, Search, StickyNote, TerminalSquare, Type, Undo2, Zap,
} from "lucide-react";
import type { MenuItem, MenuModel, MenuSection } from "../../components/Board/BoardMenu";

export type Variant = "today" | "a" | "b" | "c";
export interface Acts { place: (kind: string, title: string, Icon: LucideIcon) => void; note: (text: string) => void; openAdd: () => void }

/** One thing the Add list can put on the board; `pick` asks which one first (which chat, which goal…). */
export interface AddCard { key: string; label: string; Icon: LucideIcon; blurb: string; pick?: { title: string; rows: { label: string; hint?: string }[] } }
export interface AddGroup { title: string; cards: AddCard[] }

// Sample names: the prototype has no data of its own.
const CHATS = ["Sync conflict on the phone", "Release notes for 0.23.10", "Board export as PDF", "Tidy the settings page", "Voice notes trial"];
const GOALS = [{ label: "Workings parity", hint: "7 of 12" }, { label: "Faster start-up", hint: "4 of 5" }, { label: "Phone polish", hint: "2 of 9" }];
const AUTOS = [{ label: "Morning summary", hint: "On" }, { label: "Back up boards", hint: "On" }, { label: "Watch the release", hint: "Off" }];
const PROJECTS = ["MultiZone", "House plans", "Electronics bench"];

export const ADD_GROUPS: AddGroup[] = [
  { title: "From the app", cards: [
    { key: "new-chat", label: "New chat", Icon: MessageSquarePlus, blurb: "Ask here; the answer stays on the board" },
    { key: "chat", label: "A chat", Icon: MessageSquare, blurb: "One you already have, live", pick: { title: "Which chat", rows: CHATS.map((label) => ({ label })) } },
    { key: "goal", label: "A goal", Icon: Flag, blurb: "Its steps and progress", pick: { title: "Which goal", rows: GOALS } },
    { key: "auto", label: "An automation", Icon: Zap, blurb: "Its runs; turn it on or off", pick: { title: "Which automation", rows: AUTOS } },
    { key: "fill", label: "A filling frame", Icon: LayoutGrid, blurb: "Fills itself with a project's chats", pick: { title: "Fill it with", rows: [{ label: "What's running now" }, ...PROJECTS.map((label) => ({ label }))] } },
    { key: "window", label: "A window", Icon: AppWindow, blurb: "Terminal, browser, files or any tab", pick: { title: "Which window", rows: [{ label: "Terminal" }, { label: "Browser" }, { label: "Files" }, { label: "Goals" }, { label: "Automations" }] } },
  ] },
  { title: "Widgets", cards: [
    { key: "w-chats", label: "Chats list", Icon: List, blurb: "Filter it on the widget" },
    { key: "w-needs", label: "Needs you", Icon: Bell, blurb: "What is waiting on you" },
    { key: "w-spend", label: "Today's spend", Icon: CircleDollarSign, blurb: "Cost so far today" },
    { key: "w-week", label: "Goals this week", Icon: Flag, blurb: "Finished, spend, estimate score" },
  ] },
  { title: "Maths and paper", cards: [
    { key: "calc", label: "Calc block", Icon: Calculator, blurb: "Lines that work themselves out" },
    { key: "graph", label: "Graph", Icon: Activity, blurb: "Plot functions" },
    { key: "page", label: "Page", Icon: FileText, blurb: "A new page of paper" },
    { key: "frame", label: "Frame", Icon: Frame, blurb: "A box to group and present" },
  ] },
];

const A = (label: string, Icon: LucideIcon, run: () => void, o: Partial<MenuItem> = {}): MenuItem => ({ label, Icon, run, ...o });

/** The Add groups as menu sections, each card that asks first as its own sub-menu. */
function addSections(acts: Acts): { main: MenuSection[]; subs: Record<string, MenuSection[]> } {
  const subs: Record<string, MenuSection[]> = {}, main: MenuSection[] = [];
  for (const g of ADD_GROUPS) {
    main.push({ k: "title", text: g.title });
    main.push({ k: "rows", items: g.cards.map((c) => {
      if (!c.pick) return A(c.label, c.Icon, () => acts.place(c.key, c.label, c.Icon), { hint: c.blurb });
      subs[c.key] = [{ k: "title", text: c.pick.title }, { k: "rows", items: c.pick.rows.map((r) => A(r.label, c.Icon, () => acts.place(c.key, r.label, c.Icon), { hint: r.hint })) }];
      return { label: `${c.label}…`, Icon: c.Icon, sub: c.key };
    }) });
  }
  return { main, subs };
}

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
  const add = addSections(acts);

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
  // A: everything that puts something on the board behind one "Add here…" row; the board's own commands behind "Board…".
  if (v === "a") return { title: "Board", subs: { add: add.main, board: [{ k: "rows", items: boardRows }], measure: [{ k: "rows", items: measureRows }], ...add.subs }, main: [top, ...tools,
    { k: "rows", items: [{ label: "Add here…", Icon: LayoutGrid, sub: "add" }, { label: "Measure…", Icon: Ruler, sub: "measure" }, { label: "Board…", Icon: Info, sub: "board" }] },
    ...pens, undo] };
  // B and C: the menu keeps one way into Add (the same panel the toolbar's Add button opens), and the board's commands in a sub-menu.
  return { title: "Board", subs: { board: [{ k: "rows", items: boardRows }], measure: [{ k: "rows", items: measureRows }] }, main: [top, ...tools,
    { k: "rows", items: [A("Add here…", LayoutGrid, acts.openAdd), { label: "Measure…", Icon: Ruler, sub: "measure" }, { label: "Board…", Icon: Info, sub: "board" }] },
    ...pens, undo] };
}

/** How many rows and tiles a model shows before any sub-menu: the "how full is it" number. */
export const countMain = (m: MenuModel) => m.main.reduce((s, x) => s + (x.k === "rows" || x.k === "tiles" ? x.items.length : 0), 0);
