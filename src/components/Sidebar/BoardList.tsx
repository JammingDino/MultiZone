import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { holdKeys } from "@/lib/keyboard";
import { boardTab, groupOf, openTab } from "@/lib/tabLayout";
import { placeWanted } from "@/lib/boardPages";
import { readAhead } from "@/lib/boardAhead";
import { isEmptyNotebook } from "@/lib/notebookEmpty";

/** Open a board's tab in the focused pane; `item` (its id): there, or where `words` are, on whichever page it is. */
export const openBoard = (id: string, item?: string | null, words?: string[]) => {
  if (item) placeWanted.set(id, { item, words });
  const s = useApp.getState();
  if (!groupOf(s.tabLayout, boardTab(id))) readAhead(id, api.getBoard(id)); // its bytes come while the tab is drawn
  s.updateTabLayout((l) => openTab(l, boardTab(id)));
  if (item) window.dispatchEvent(new Event("mz-board-show"));
};

/** The second press of a double click gives what the first one makes, not another. */
export function onePress<A extends unknown[]>(make: (...a: A) => Promise<string>) {
  let last: Promise<string> | null = null, at = 0;
  return (...a: A) => {
    if (last && performance.now() - at < 500) return last;
    at = performance.now();
    return (last = make(...a));
  };
}

/** Make a board and open it, named for renaming at once. */
export const newBoard = onePress(async (title: string = "Untitled board", projectId?: string) => {
  const release = holdKeys(); // or letters typed for the board land in the chat's draft while it is made
  const b = await api.createBoard(title, projectId).catch((e) => { release(); throw e; });
  // Open at once: the list comes by itself, with the change it was told of.
  useApp.setState((s) => ({ boards: [b, ...s.boards.filter((x) => x.id !== b.id)] }));
  openBoard(b.id);
  setTimeout(release, 100); // until the chat behind is out of the way
  return b.id;
});

/** The Grid (R29): one board with a frame for what is running, each goal and each project, filling themselves; opened. */
export async function openTheGrid(): Promise<string> {
  const { board } = await api.makeTheGrid();
  useApp.setState((s) => ({ boards: [board, ...s.boards.filter((x) => x.id !== board.id)] }));
  openBoard(board.id);
  return board.id;
}

/** Start a meeting notebook: its card, on a board of its own, open. */
export const newNotebook = onePress(async (projectId?: string, title?: string) => {
  const nb = await api.createNotebook({ projectId, title });
  await useApp.getState().loadBoards();
  openBoard(nb.boardId);
  return nb.id;
});

/** What's New's "New notebook": the newest notebook still empty if there is one, else a new one (it made one per press). */
export async function tryNotebook(): Promise<string> {
  const empty = (await api.listNotebooks().catch(() => [])).filter(isEmptyNotebook).sort((a, b) => b.createdAt - a.createdAt)[0];
  if (empty) {
    openBoard(empty.boardId, `nb:${empty.id}:`);
    return empty.id;
  }
  return newNotebook();
}

/** Pick a Workings .dpo (or .board) file and open it as a new board; what could not come across is noted on the board. */
export async function importWorkings(projectId?: string): Promise<void> {
  const path = await pickFile({ multiple: false, filters: [{ name: "Workings board", extensions: ["dpo", "board", "json"] }] });
  if (typeof path !== "string") return;
  const r = await api.importDpoBoard(path, projectId);
  await useApp.getState().loadBoards();
  openBoard(r.board.id);
}
