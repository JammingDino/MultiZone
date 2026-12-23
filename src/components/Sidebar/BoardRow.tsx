import { memo, useRef } from "react";
import { PenLine } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import type { Board } from "@/lib/types";
import { boardTab, focusedGroup, navigate } from "@/lib/tabLayout";
import { phoneNow } from "@/lib/mobileLayout";
import { reportError } from "@/lib/reportError";
import { dragIntoTiles } from "@/components/Chat/Tiles";
import { openBoard } from "./BoardList";
import { openBoardMenu } from "./BoardOptions";
import { openOnPress, openedByPress, undoPress } from "./press";
import { PinMark, RowEnd, SIDEBAR_ROW, TitleInput, rowTone } from "./rows";

/** What opens a board from the list, in a row or a tile: as a chat's row does, with the same drag into the tiles. */
export function useBoardPress(id: string, off: boolean) {
  const dragged = useRef(false), key = boardTab(id);
  return {
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
      if (e.button !== 0 || off) return;
      dragIntoTiles(e, key, dragged, undoPress);
      if (e.pointerType === "mouse" && !e.ctrlKey && !e.metaKey && !(e.target as Element).closest("button")) openOnPress(key, () => openBoard(id));
    },
    onClick: (e: React.MouseEvent) => {
      if (dragged.current) { dragged.current = false; return; }
      if (off) return;
      if (e.ctrlKey || e.metaKey) return openBoardAside(id);
      if (!openedByPress(key)) openBoard(id);
      if (phoneNow()) useApp.getState().setSidebarOpen(false);
    },
  };
}
const openBoardAside = (id: string) => useApp.getState().updateTabLayout((l) => navigate(l, boardTab(id), "right"));

/** A new name for a board, from its row or tile; null is Escape. */
export async function renameBoard(board: Board, title: string | null) {
  const next = title?.trim();
  if (next && next !== board.title) await api.updateBoard(board.id, { title: next }).then(() => useApp.getState().loadBoards(), reportError("Couldn't rename the board"));
}

export const useBoardOpen = (id: string) => useApp((s) => focusedGroup(s.tabLayout).active === boardTab(id));

/** A board among the chats. */
export const BoardRow = memo(function BoardRow({ board, when, pinned, tint, project, editing, setEditing }: {
  board: Board;
  when: string;
  /** Pinned, in a list with no Pinned heading. */
  pinned: boolean;
  /** Its pencil's colour. */
  tint: string;
  project: string | null;
  editing: boolean;
  setEditing: (key: string | null) => void;
}) {
  const active = useBoardOpen(board.id);
  const press = useBoardPress(board.id, editing);
  const rename = () => setEditing(boardTab(board.id));
  const menu = (e: React.MouseEvent) => { if (!editing) openBoardMenu(e, board.id, rename); };
  return (
    <div data-row-box="" {...press} onContextMenu={menu} className={`${SIDEBAR_ROW} select-none touch-pan-y narrow:touch-auto ${rowTone(active)}`}>
      <div role={editing ? undefined : "button"} tabIndex={-1} data-row="" aria-current={active || undefined}
        onKeyDown={(e) => { if (e.key === "F2" && e.target === e.currentTarget) { e.preventDefault(); rename(); } }}
        className="flex min-w-0 flex-1 items-center gap-[0.5625rem] self-stretch">
        <span role="img" aria-label={project ? `Board in ${project}` : "Board"} title={project ? `Board in ${project}` : "Board"} className="flex w-4 shrink-0 justify-center">
          <PenLine size={15} style={{ color: tint }} />
        </span>
        {editing
          ? <TitleInput title={board.title} label="Board name" onDone={(t) => { setEditing(null); void renameBoard(board, t); }} />
          : <span className="min-w-0 flex-1 truncate" title={board.title}>{board.title}</span>}
        {pinned && <PinMark />}
      </div>
      {!editing && <RowEnd when={when} name={board.title} onOpen={menu} />}
    </div>
  );
});
