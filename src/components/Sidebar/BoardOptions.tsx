import { useState } from "react";
import type { CardEvent } from "@/lib/tauri";
import { create } from "zustand";
import { Columns2, Copy, ImageDown, Package, Pencil, Pin, PinOff, SquarePlus, Trash2, Users } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import type { Board } from "@/lib/types";
import { boardTab, navigate, openTab } from "@/lib/tabLayout";
import { openPacks } from "@/lib/packs";
import { phoneNow } from "@/lib/mobileLayout";
import { phoneStandalone } from "@/lib/remote/phone";
import { reportError } from "@/lib/reportError";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { menuPoint } from "@/components/common/Popover";
import { ContextMenu, MenuHead } from "./rows";

interface Ask {
  id: string;
  /** "chat": a new name for the chat `id`. */
  mode: "menu" | "rename" | "delete" | "chat";
  x?: number;
  y?: number;
  /** Rename in the row itself, where the list has an input for it. */
  rename?: () => void;
}

/** `exportId`: a board asked to open its export dialog, which its tab picks up once it has loaded.
 * `card`: POST /api/boards/:id/cards/open, picked up the same way, once the board is in front. */
export const useBoardOptions = create<{ ask: Ask | null; exportId: string | null; card: CardEvent | null }>(() => ({ ask: null, exportId: null, card: null }));

/** A right click (or a hold) on a board, wherever it is listed. */
export function openBoardMenu(e: React.MouseEvent, id: string, rename?: () => void) {
  e.preventDefault();
  useBoardOptions.setState({ ask: { id, mode: "menu", ...menuPoint(e), rename } });
}

/** Its own dialog: the Mac app's window has no `window.prompt`. */
export const askChatName = (id: string) => useBoardOptions.setState({ ask: { id, mode: "chat" } });

export const askBoard = (id: string, mode: "rename" | "delete") => useBoardOptions.setState({ ask: { id, mode } });

export function exportBoard(id: string) {
  useApp.getState().updateTabLayout((l) => openTab(l, boardTab(id)));
  useBoardOptions.setState({ exportId: id });
}

/** A copy beside the original: the board as it is now is kept as a version, and that version opened as a new board. */
export async function duplicateBoard(id: string) {
  const title = useApp.getState().boards.find((b) => b.id === id)?.title ?? "Untitled board";
  const { versions } = await api.saveBoardVersion(id);
  const copy = await api.copyBoardVersion(id, versions[0].id, `${title.slice(0, 190)} (copy)`);
  await useApp.getState().loadBoards();
  useApp.getState().updateTabLayout((l) => openTab(l, boardTab(copy.id)));
}

/** What deleting a board takes, and what it leaves. */
export const whatGoes = (b: Pick<Board, "joined">) => b.joined
  ? "Only your copy goes, with its recording and meeting notes. The board stays with its host."
  : "Its drawing, pages, versions and recording go, with any meeting notes and their reminders. If it was shared, its links stop and the guests' chat goes too. Chats, goals, automations and files shown on it stay.";

/** Mounted once: the menu, and the two dialogs it opens. */
export function BoardOptionsHost() {
  const ask = useBoardOptions((s) => s.ask);
  const board = useApp((s) => s.boards.find((b) => b.id === ask?.id));
  const close = () => useBoardOptions.setState({ ask: null });
  if (ask?.mode === "chat") {
    const app = useApp.getState();
    return <Rename key={ask.id} what="chat" title={app.chats.find((c) => c.id === ask.id)?.title ?? ""} onClose={close}
      save={(next) => api.renameChat(ask.id, next).then(() => { app.setChatTitle(ask.id, next); return app.refreshChats(); })} />;
  }
  if (!ask || !board) return null;
  const { id, title } = board;
  if (ask.mode === "delete") {
    return <ConfirmDelete name={title} detail={whatGoes(board)} onCancel={close}
      onConfirm={() => { close(); void api.deleteBoard(id).catch(reportError("Couldn't delete the board")); }} />;
  }
  if (ask.mode === "rename") return <Rename key={id} what="board" title={title} onClose={close} save={(next) => api.updateBoard(id, { title: next })} />;
  const item = (label: string, icon: React.ReactNode, run: () => void, danger = false) => ({ label, icon, danger, onClick: () => { close(); run(); } });
  const opens = (run: () => void) => () => { run(); if (phoneNow()) useApp.getState().setSidebarOpen(false); };
  const app = useApp.getState();
  return (
    <ContextMenu x={ask.x ?? 0} y={ask.y ?? 0} onClose={close} head={<MenuHead projectId={board.projectId} />} items={[
      item("Open in new tab", <SquarePlus size={14} />, opens(() => app.updateTabLayout((l) => openTab(l, boardTab(id))))),
      ...(phoneNow() ? [] : [item("Open to the side", <Columns2 size={14} />, () => app.updateTabLayout((l) => navigate(l, boardTab(id), "right")))]),
      item(board.pinnedAt ? "Unpin" : "Pin to the top", board.pinnedAt ? <PinOff size={14} /> : <Pin size={14} />, () => void api.setBoardPinned(id, !board.pinnedAt).then(() => app.loadBoards(), reportError("Couldn't pin the board"))),
      item("Rename", <Pencil size={14} />, ask.rename ?? (() => askBoard(id, "rename"))),
      // A joined board is its host's: its own tab offers the copy once the share has ended.
      ...(board.joined ? [] : [item("Duplicate", <Copy size={14} />, opens(() => void duplicateBoard(id).catch(reportError("Couldn't duplicate the board"))))]),
      item("Export…", <ImageDown size={14} />, opens(() => exportBoard(id))),
      ...(board.joined || phoneStandalone() ? [] : [item("Share…", <Users size={14} />, () => app.openShare(`board:${id}`))]),
      ...(board.joined ? [] : [item("Share as a pack…", <Package size={14} />, () => openPacks({ share: { boardIds: [id] } }))]),
      item("Delete", <Trash2 size={14} />, () => askBoard(id, "delete"), true),
    ]} />
  );
}

function Rename({ what, title, save, onClose }: { what: "board" | "chat"; title: string; save: (title: string) => Promise<unknown>; onClose: () => void }) {
  const [value, setValue] = useState(title);
  return (
    <Modal onClose={onClose} header={<ModalTitle>Rename {what}</ModalTitle>} size="dialog" className="w-[23.75rem]">
      <form className="flex gap-2 p-4" onSubmit={(e) => {
        e.preventDefault();
        onClose();
        const next = value.trim();
        if (next && next !== title) void save(next).catch(reportError(`Couldn't rename the ${what}`));
      }}>
        <input autoFocus aria-label={what === "board" ? "Board name" : "Chat name"} value={value} onChange={(e) => setValue(e.target.value)} onFocus={(e) => e.target.select()} className="input min-w-0 flex-1" />
        <button type="submit" disabled={!value.trim()} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:bg-[var(--color-panel-hover)] disabled:opacity-50">Rename</button>
      </form>
    </Modal>
  );
}
