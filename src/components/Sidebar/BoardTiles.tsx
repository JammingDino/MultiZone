import { useEffect, useRef, useState } from "react";
import { FileDown, PenLine, Plus } from "lucide-react";
import { useApp } from "@/store/app";
import type { Board } from "@/lib/types";
import { boardTab } from "@/lib/tabLayout";
import { boardThumb, thumbNow } from "@/lib/boardThumbs";
import { shortTime, type SideRow } from "@/lib/sideList";
import { phoneStandalone } from "@/lib/remote/phone";
import { reportError } from "@/lib/reportError";
import { importWorkings } from "./BoardList";
import { renameBoard, useBoardOpen, useBoardPress } from "./BoardRow";
import { openBoardMenu } from "./BoardOptions";
import { RowMore, SIDEBAR_ROW, TitleInput } from "./rows";

/** The Boards tab: every board as a small picture of itself, newest first, and a new one last. */
export function BoardTiles({ rows, now, onNew }: { rows: SideRow[]; now: number; onNew: () => void }) {
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <>
      <div className="grid grid-cols-2 gap-2 pt-3.5">
        {rows.map((r) => r.board && <Tile key={r.key} board={r.board} when={shortTime(r.at, now)} editing={editing === r.board.id} setEditing={setEditing} />)}
        <div role="button" tabIndex={-1} data-row="" data-tile="" onClick={onNew} title="New board: draw, sketch, mark up PDFs"
          className="grid min-h-[7.25rem] cursor-pointer place-content-center justify-items-center gap-1 rounded-[9px] border border-dashed border-[var(--color-border-strong)] text-xs text-[var(--color-text-muted)] transition-colors hover:border-[var(--color-accent)] hover:text-[var(--color-text)]">
          <Plus size={18} />
          New board
        </div>
      </div>
      {rows.length === 0 && <p className="px-1 pt-3 text-xs text-[var(--color-text-muted)]">Draw, sketch flowcharts and mark up PDFs. Every board shows here as a picture of itself.</p>}
      {!phoneStandalone() && (
        <button type="button" data-row="" tabIndex={-1} onClick={() => void importWorkings().catch(reportError("Couldn't import the board"))}
          className={`${SIDEBAR_ROW} mt-2 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}>
          <FileDown size={15} className="shrink-0" />
          Import a Workings board
        </button>
      )}
    </>
  );
}

function Tile({ board, when, editing, setEditing }: { board: Board; when: string; editing: boolean; setEditing: (id: string | null) => void }) {
  const active = useBoardOpen(board.id);
  const press = useBoardPress(board.id, editing);
  const rename = () => setEditing(board.id);
  const menu = (e: React.MouseEvent) => { if (!editing) openBoardMenu(e, board.id, rename); };
  return (
    <div data-row-box="" {...press} onContextMenu={menu}
      className={`group relative cursor-pointer select-none touch-pan-y overflow-hidden rounded-[9px] border transition-colors narrow:touch-auto ${active ? "border-[var(--color-accent)]" : "border-[var(--color-border)] hover:border-[var(--color-border-strong)]"}`}>
      <Picture board={board} still={active} />
      <div role={editing ? undefined : "button"} tabIndex={-1} data-row="" data-tile="" data-tab={boardTab(board.id)} aria-current={active || undefined}
        onKeyDown={(e) => { if (e.key === "F2" && e.target === e.currentTarget) { e.preventDefault(); rename(); } }}
        className="block px-2 pb-1.5 pt-1 text-xs">
        {editing
          ? <span className="flex h-[1.0625rem]"><TitleInput title={board.title} label="Board name" onDone={(t) => { setEditing(null); void renameBoard(board, t); }} /></span>
          : <span className="block truncate leading-[1.0625rem] coarse:pr-8" title={board.title}>{board.title}</span>}
        <time className="block truncate text-2xs leading-4 text-[var(--color-text-muted)]">{when}</time>
      </div>
      {!editing && <span className="absolute bottom-0.5 right-0.5 flex rounded bg-[var(--color-panel)] coarse:bg-transparent"><RowMore name={board.title} onOpen={menu} /></span>}
    </div>
  );
}

/** Its picture, once the tile is on screen. `still`: it is the board being drawn on, whose picture waits until it is left. */
function Picture({ board, still }: { board: Board; still: boolean }) {
  const el = useRef<HTMLDivElement>(null);
  const [url, setUrl] = useState(() => thumbNow(board.id));
  const [seen, setSeen] = useState(false), seenNow = useRef(false);
  const theme = useApp((s) => s.theme);
  useEffect(() => {
    if (!el.current) return;
    const io = new IntersectionObserver((es) => { seenNow.current = es[es.length - 1].isIntersecting; setSeen(seenNow.current); });
    io.observe(el.current);
    return () => io.disconnect();
  }, []);
  const wait = still && url !== null;
  useEffect(() => {
    if (!seen || wait) return;
    let gone = false;
    // A frame later: a theme just picked is on the page by then, and its colours are what the picture is drawn in.
    const t = requestAnimationFrame(() => void boardThumb(board, () => !gone && seenNow.current).then((u) => { if (!gone && u !== undefined) setUrl(u); }, () => {}));
    return () => { gone = true; cancelAnimationFrame(t); };
  }, [seen, wait, board.id, board.updatedAt, board.paperColor, theme]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div ref={el} className="grid aspect-[133/74] w-full place-items-center overflow-hidden bg-[var(--color-bg)]" style={board.paperColor ? { background: board.paperColor } : undefined}>
      {url ? <img src={url} alt="" draggable={false} className="h-full w-full object-cover" /> : <PenLine size={16} className="text-[var(--color-text-muted)] opacity-50" />}
    </div>
  );
}
