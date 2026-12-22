import { useEffect, useState } from "react";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { PenLine, Pencil, Trash2 } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { boardTab, focusedGroup, openTab } from "@/lib/tabLayout";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { phoneNow } from "@/lib/mobileLayout";
import { isEmptyNotebook } from "@/lib/notebookEmpty";
import { SIDEBAR_ROW } from "./ChatList";
import { openBoardMenu, whatGoes } from "./BoardOptions";

/** Open a board's tab in the focused pane. */
export const openBoard = (id: string) => useApp.getState().updateTabLayout((l) => openTab(l, boardTab(id)));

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
  const b = await api.createBoard(title, projectId);
  // Open at once: the list comes by itself, with the change it was told of.
  useApp.setState((s) => ({ boards: [b, ...s.boards.filter((x) => x.id !== b.id)] }));
  openBoard(b.id);
  return b.id;
});

/** The Grid (R29): one board with a frame for what is running, each goal and each project, filling themselves; opened. */
export async function openTheGrid(): Promise<string> {
  const { board } = await api.makeTheGrid();
  useApp.setState((s) => ({ boards: [board, ...s.boards.filter((x) => x.id !== board.id)] }));
  openBoard(board.id);
  return board.id;
}

const showNotebook = () => useApp.getState().setAppSettings({ boardNotebookShown: true });
/** Start a meeting notebook on a board of its own and open it, with its panel out. */
export const newNotebook = onePress(async (projectId?: string, title?: string) => {
  const nb = await api.createNotebook({ projectId, title });
  await Promise.all([useApp.getState().loadBoards(), showNotebook()]);
  openBoard(nb.boardId);
  return nb.id;
});

/** What's New's "New notebook": the newest notebook still empty if there is one, else a new one (it made one per press). */
export async function tryNotebook(): Promise<string> {
  const empty = (await api.listNotebooks().catch(() => [])).filter(isEmptyNotebook).sort((a, b) => b.createdAt - a.createdAt)[0];
  if (empty) {
    void showNotebook();
    openBoard(empty.boardId);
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

/** The sidebar's boards (Workings phase 1): open, rename (F2 or the pencil) and delete. */
export function BoardList({ editingId, setEditingId, limit }: { editingId: string | null; setEditingId: (id: string | null) => void; limit?: number }) {
  const all = useApp((s) => s.boards);
  const [more, setMore] = useState(false);
  // The renamed board stays listed even past the cap.
  const boards = limit && !more && all.length > limit + 1 ? all.slice(0, limit) : all;
  const active = useApp((s) => focusedGroup(s.tabLayout).active);
  const [value, setValue] = useState("");
  const [ask, dialog] = useConfirmDelete();
  const [error, setError] = useState<string | null>(null);
  // Only when a rename starts: a list reload while typing must not reset the input.
  useEffect(() => setValue(boards.find((b) => b.id === editingId)?.title ?? ""), [editingId]);

  const done = async (id: string, save: boolean) => {
    const title = value.trim();
    setEditingId(null);
    if (!save || !title || title === boards.find((b) => b.id === id)?.title) return;
    try {
      await api.updateBoard(id, { title });
    } catch (e) {
      setError(plainError(e));
    }
  };
  const remove = async (id: string, title: string) => {
    if (!(await ask({ name: title, detail: whatGoes(boards.find((b) => b.id === id) ?? {}) }))) return;
    try {
      await api.deleteBoard(id);
    } catch (e) {
      setError(plainError(e));
    }
  };

  return (
    <>
      {all.length === 0 && (
        <button type="button" onClick={() => void newBoard().then(() => undefined, () => undefined)}
          className="w-full px-2 py-1 coarse:min-h-11 text-left text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
          Draw, sketch flowcharts, mark up PDFs. <span className="text-[var(--color-accent)]">New board</span>
        </button>
      )}
      {boards.map((b) => {
        const on = active === boardTab(b.id);
        return (
          <div key={b.id} data-row-box=""
            className={`${SIDEBAR_ROW} select-none ${on ? "bg-[color-mix(in_srgb,var(--color-accent)_14%,transparent)] text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}
            onClick={() => {
              if (editingId === b.id) return;
              openBoard(b.id);
              if (phoneNow()) useApp.getState().setSidebarOpen(false);
            }}
            onContextMenu={(e) => { if (editingId !== b.id) openBoardMenu(e, b.id, () => setEditingId(b.id)); }}>
            <div role={editingId === b.id ? undefined : "button"} tabIndex={-1} data-row="" aria-current={on || undefined}
              onKeyDown={(e) => { if (e.key === "F2" && e.target === e.currentTarget) { e.preventDefault(); setEditingId(b.id); } }}
              className="flex min-w-0 flex-1 items-center gap-2 self-stretch">
              <PenLine size={13} className="shrink-0 text-[var(--color-accent)]" />
              {editingId === b.id ? (
                <input autoFocus aria-label="Board name" value={value} onChange={(e) => setValue(e.target.value)}
                  onBlur={() => void done(b.id, true)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void done(b.id, true);
                    if (e.key === "Escape") { e.stopPropagation(); void done(b.id, false); }
                  }}
                  onClick={(e) => e.stopPropagation()}
                  className="min-w-0 flex-1 rounded bg-[var(--color-bg)] px-1 text-sm" />
              ) : (
                <span className="min-w-0 flex-1 truncate" title={b.title}>{b.title}</span>
              )}
            </div>
            {editingId !== b.id && (
              <span className="hidden shrink-0 gap-0.5 group-hover:flex group-focus-within:flex coarse:flex">
                <button type="button" aria-label={`Rename ${b.title}`} title="Rename"
                  onClick={(e) => { e.stopPropagation(); setEditingId(b.id); }}
                  className="rounded p-0.5 coarse:p-3.5 hover:text-[var(--color-text)]"><Pencil size={12} /></button>
                <button type="button" aria-label={`Delete ${b.title}`} title="Delete"
                  onClick={(e) => { e.stopPropagation(); void remove(b.id, b.title); }}
                  className="rounded p-0.5 coarse:p-3.5 hover:text-[var(--color-danger-ink)]"><Trash2 size={12} /></button>
              </span>
            )}
          </div>
        );
      })}
      {boards.length < all.length && (
        <button type="button" onClick={() => setMore(true)} className="px-2 py-0.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
          Show {all.length - boards.length} more
        </button>
      )}
      {error && <p role="alert" className="px-2 text-2xs text-[var(--color-danger-ink)]">{error}</p>}
      {dialog}
    </>
  );
}
