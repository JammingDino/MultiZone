// What can be put on a board, in one list: the right-click menu's "Add here…" shows it as grouped sub-menus, the toolbar's Add
// button as cards with a search (AddPanel.tsx). The design page (src/prototypes/board-add) uses the same code with sample names.
import type { LucideIcon } from "lucide-react";
import {
  Activity, AppWindow, Bell, Calculator, CircleDollarSign, FileText, Flag, Folder, Frame, Globe, LayoutGrid, List, MessageSquare, MessageSquarePlus, NotebookPen, StickyNote, Target, TerminalSquare, Zap,
} from "lucide-react";
import type { MenuSection } from "./BoardMenu";
import { freeSpot } from "../../lib/gridCards.ts";
import { lasts } from "../../lib/notebookCard.ts";
import type { BoardItem } from "../../lib/types.ts";
import { ON } from "./flow/model.ts";

/** One of the things a card asks between: a chat, a goal, a window… */
export interface AddRow { id: string; label: string; hint?: string; Icon?: LucideIcon }
/** One thing to add; `pick` asks which one first. */
export interface AddCard { key: string; label: string; Icon: LucideIcon; blurb: string; keys?: string; pick?: { title: string; rows: AddRow[]; /** said when there are none */ none: string; /** a line under the list, or a way on when there is none */ note?: string } }
export interface AddGroup { title: string; cards: AddCard[] }
export interface AddData {
  chats: { id: string; title: string; updatedAt: number }[];
  goals: { id: string; title: string; itemsTotal: number; itemsMerged: number }[];
  autos: { id: string; name: string; enabled: boolean }[];
  projects: { id: string; name: string; updatedAt: number }[];
  /** Open tabs that can be a window. */
  tabs: { id: string; label: string }[];
  /** The meeting recordings, on any board. */
  notes: { id: string; title: string; audioMs: number; createdAt: number }[];
  /** The chat in front, whose terminal, browser and files a window can show. */
  front: { title: string } | null;
  /** A friend's board: it takes ink, notes and maths, none of this app's own things. */
  joined?: boolean;
  /** A phone on its own has no automations window. */
  standalone?: boolean;
}

export function addGroups(d: AddData): AddGroup[] {
  const newest = <T extends { updatedAt: number }>(l: T[]) => [...l].sort((a, b) => b.updatedAt - a.updatedAt);
  const goals = d.goals.map((g): AddRow => ({ id: g.id, label: g.title || "Untitled goal", hint: g.itemsTotal ? `${g.itemsMerged} of ${g.itemsTotal}` : undefined }));
  const noGoal = goals.length || d.standalone ? undefined : "Start one from Goals in the sidebar";
  const paper: AddGroup = { title: d.joined ? "On the paper" : "Notes, maths and paper", cards: [
    { key: "note", label: "Sticky note", Icon: StickyNote, blurb: "A sticky note to type on", keys: "K" },
    { key: "calc", label: "Calc block", Icon: Calculator, blurb: "Lines that work themselves out" },
    { key: "graph", label: "Graph", Icon: Activity, blurb: "Plot functions" },
    { key: "page", label: "Page", Icon: FileText, blurb: "A new page, after this one" },
    { key: "frame", label: "Frame", Icon: Frame, blurb: "A box to group and present" },
  ] };
  if (d.joined) return [paper];
  return [
    { title: "From the app", cards: [
      { key: "new-chat", label: "New chat", Icon: MessageSquarePlus, blurb: "Its answer stays on the board", keys: "J" },
      { key: "chat", label: "A chat", Icon: MessageSquare, blurb: "One you already have, live", pick: { title: "Which chat", none: "No chats yet", note: d.chats.length ? "Or drag one in from the sidebar" : "New chat, in this list, starts one here", rows: newest(d.chats).map((c) => ({ id: c.id, label: c.title || "Untitled chat" })) } },
      { key: "goal", label: "A goal", Icon: Flag, blurb: "Its steps and progress, in detail", pick: { title: "Which goal", none: "No goals yet", note: noGoal, rows: goals } },
      ...(d.standalone ? [] : [{ key: "new-auto", label: "New automation", Icon: Zap, blurb: "Say what sets it off, then add steps", pick: { title: "What sets it off", none: "", note: "It starts switched off", rows: Object.entries(ON).map(([id, k]): AddRow => ({ id, label: k.name, hint: k.says })) } }]),
      { key: "auto", label: "An automation", Icon: Zap, blurb: "Its steps; turn it on or off", pick: { title: "Which automation", none: "No automations yet", note: d.autos.length || d.standalone ? undefined : "New automation, in this list, makes one here", rows: d.autos.map((t) => ({ id: t.id, label: t.name || "Untitled automation", hint: t.enabled ? "On" : "Off" })) } },
      { key: "new-notebook", label: "New notebook", Icon: NotebookPen, blurb: "Record a meeting, written up here" },
      { key: "notebook", label: "A notebook", Icon: NotebookPen, blurb: "A recording you already have", pick: { title: "Which recording", none: "No recordings yet", note: d.notes.length ? undefined : "New notebook, in this list, records one here", rows: [...d.notes].sort((a, b) => b.createdAt - a.createdAt).map((n) => ({ id: n.id, label: n.title, hint: n.audioMs ? lasts(n.audioMs) : undefined })) } },
      { key: "fill", label: "A self-filling frame", Icon: LayoutGrid, blurb: "Fills itself with a project's chats", pick: { title: "Fill it with", none: "", note: "New chats join it; cards you move or remove stay as you left them", rows: [{ id: "", label: "What's running now", Icon: Activity }, ...newest(d.projects).map((p) => ({ id: p.id, label: p.name || "Untitled project", Icon: Folder }))] } },
      { key: "window", label: "A window", Icon: AppWindow, blurb: "Terminal, browser, files, a tab", pick: { title: "Which window", none: "", note: d.front ? `The terminal, browser and files are those of "${d.front.title}". Zoomed in, a window works as the real thing` : "Open a chat to add its terminal, browser and files", rows: [
        ...(d.front ? [{ id: "@ws:terminals", label: "Terminal", Icon: TerminalSquare }, { id: "@ws:browser", label: "Browser", Icon: Globe }, { id: "@ws:files", label: "Files", Icon: Folder }] : []),
        { id: "goal:all", label: "Goals", Icon: Flag }, ...(d.standalone ? [] : [{ id: "@settings:automations", label: "Automations", Icon: Zap }]),
        ...d.tabs.map((t) => ({ ...t, hint: "Open tab" })),
      ] } },
    ] },
    { title: "Widgets", cards: [
      { key: "w-chats", label: "Chat list", Icon: List, blurb: "Filter it on the widget" },
      { key: "w-needs", label: "Needs you", Icon: Bell, blurb: "What is waiting on you" },
      { key: "w-spend", label: "Today's spend", Icon: CircleDollarSign, blurb: "Cost so far today" },
      { key: "w-goals-week", label: "Goals this week", Icon: Flag, blurb: "Finished, spend, estimate score" },
      { key: "w-goal", label: "Goal progress", Icon: Target, blurb: "One goal, small", pick: { title: "Progress of which goal", none: "No goals yet", note: noGoal, rows: goals } },
    ] },
    paper,
  ];
}

const has = (text: string, words: string[]) => { const t = text.toLowerCase(); return words.every((w) => t.includes(w)); };
const wordsOf = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean);
export const findRows = (rows: AddRow[], q: string) => { const w = wordsOf(q); return w.length ? rows.filter((r) => has(r.label, w)) : rows; };
/** The cards whose words match, and the things inside cards that do: "release" finds the chat of that name, ready to add. */
export function findAdds(groups: AddGroup[], q: string): { groups: AddGroup[]; rows: { card: AddCard; row: AddRow }[] } {
  const w = wordsOf(q);
  if (!w.length) return { groups, rows: [] };
  return {
    groups: groups.map((g) => ({ ...g, cards: g.cards.filter((c) => has(`${c.label} ${c.blurb}`, w)) })).filter((g) => g.cards.length),
    rows: groups.flatMap((g) => g.cards.flatMap((card) => (card.pick ? findRows(card.pick.rows, q).map((row) => ({ card, row })) : []))),
  };
}

/** The most things one sub-menu lists; the panel has them all, with a search. */
const MENU_ROWS = 12;
/** The same list for the menu: its groups, and a sub-menu for each card that asks which one. */
export function addSections(groups: AddGroup[], place: (key: string, row?: string) => void): { main: MenuSection[]; subs: Record<string, MenuSection[]> } {
  const subs: Record<string, MenuSection[]> = {}, main: MenuSection[] = [];
  for (const g of groups) main.push({ k: "title", text: g.title }, { k: "rows", items: g.cards.map((c) => {
    if (!c.pick) return { label: c.label, Icon: c.Icon, hint: c.keys, run: () => place(c.key) };
    const rows = c.pick.rows.slice(0, MENU_ROWS);
    subs[c.key] = [{ k: "title", text: c.pick.title },
      { k: "rows", items: rows.length ? rows.map((r) => ({ label: r.label, Icon: r.Icon ?? c.Icon, hint: r.hint, run: () => place(c.key, r.id) })) : [{ label: c.pick.none, Icon: c.Icon, off: true }] },
      ...(c.pick.note ? [{ k: "title", text: c.pick.note } as MenuSection] : [])];
    return { label: `${c.label}…`, Icon: c.Icon, sub: c.key };
  }) });
  return { main, subs };
}

/** How far down a dragged thing the pointer holds it: about its head, so a tall card isn't dropped mostly above the hand. */
export const GRIP = 30;
/** Where a new thing's top-left goes, in board units: "corner" at the point (the menu), "grip" with its head under it (a drag),
 * "middle" centred on it (a tap in the panel), or the free place nearest that when something is there already. */
export function landing([x, y]: readonly [number, number], [w, h]: readonly [number, number], how: "corner" | "grip" | "middle", taken: readonly BoardItem[] = []): [number, number] {
  const px = Math.round(how === "corner" ? x : x - w / 2), py = Math.round(how === "corner" ? y : how === "grip" ? y - Math.min(GRIP, h / 2) : y - h / 2);
  if (how !== "middle") return [px, py];
  const [fx, fy] = freeSpot({ x: px, y: py, w, h }, taken);
  return [Math.round(fx), Math.round(fy)];
}
