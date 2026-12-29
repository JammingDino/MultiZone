// What the rest of the app asks of the tiles, apart from them: they are drawn only in a wide window, and a phone does not load them.
import type { PointerEvent } from "react";
import { followDrag, type DragPhase } from "@/lib/followDrag";
import { isolated } from "@/lib/scripts";
import { EVERYTHING_TAB, HOME_TAB, SETTINGS_TAB, SIDEBAR_TAB, boardOf, chatOf, goalOf, planOf, sectionOf, studyOf, type Section } from "@/lib/tabLayout";
import type { useApp } from "@/store/app";

/** The tiles on screen (Tiles.tsx fills these in): for drags that start outside them, and to maximize a pane. */
export const tiles: { drag: ((tab: string, x: number, y: number, phase: DragPhase) => void) | null; maximize: (tab: string, on: boolean) => void } = { drag: null, maximize: () => {} };

/** Maximize the pane a tab is in, or put it back (POST /api/layout/show). */
export const maximizeTab = (tab: string, on: boolean) => tiles.maximize(tab, on);

/**
 * Drag a tab in from outside the tiles — a chat from the sidebar — onto a
 * pane: into it, or onto an edge to open it beside what is there.
 */
export function dragIntoTiles(e: PointerEvent<HTMLElement>, tab: string, dragged: { current: boolean }, onStart?: () => void) {
  const chat = chatOf(tab);
  followDrag(e, (x, y, phase) => {
    // A chat let go of over a board's paper goes on it as a card (the board puts it there), not into the pane.
    const board = chat ? document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-board-tab]") : null;
    if (board && !document.elementFromPoint(x, y)?.closest("[data-board-controls] button, [data-board-controls] [role=toolbar]")) {
      tiles.drag?.(tab, x, y, "cancel");
      board.dataset.chatOver = phase === "move" ? "1" : "";
      if (phase === "drop") board.dispatchEvent(new CustomEvent("mz-chat-drop", { detail: { chat, x, y } }));
      return;
    }
    document.querySelectorAll<HTMLElement>("[data-chat-over='1']").forEach((b) => (b.dataset.chatOver = ""));
    tiles.drag?.(tab, x, y, phase);
  }, dragged, onStart);
}

export function nameOf(tab: string, s: ReturnType<typeof useApp.getState>): string {
  const id = chatOf(tab);
  if (id) return s.chats.find((c) => c.id === id)?.title || "Untitled chat";
  if (tab === HOME_TAB) return "New chat";
  if (tab === SIDEBAR_TAB) return "Chats";
  if (tab === SETTINGS_TAB) return "Settings";
  if (tab === EVERYTHING_TAB) return "Everything";
  const section = sectionOf(tab);
  if (section) return SECTION_NAMES[section];
  const study = studyOf(tab);
  if (study) return s.studyTabTitles[tab] || (study.kind === "review" ? "Review" : "Study");
  const planChat = planOf(tab);
  if (planChat) return `Plan: ${s.chats.find((c) => c.id === planChat)?.title || "Untitled chat"}`;
  const board = boardOf(tab);
  if (board) return s.boards.find((b) => b.id === board)?.title || "Board";
  const goal = goalOf(tab);
  if (goal) return goal === "all" ? "Goals" : s.studyTabTitles[tab] || "Goal";
  return isolated(tab.slice(Math.max(tab.lastIndexOf("/"), tab.lastIndexOf("\\")) + 1), true);
}

export const SECTION_NAMES: Record<Section, string> = {
  files: "Files", plan: "Plan", chat: "This chat", terminals: "Terminals", context: "Context", study: "Study", research: "Research", review: "Review", browser: "Browser",
};
