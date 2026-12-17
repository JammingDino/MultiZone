import { ExternalLink, LayoutDashboard } from "lucide-react";
import type { BoardRef } from "@/lib/attachmentParts";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";

/** What part of a board a picture shows, in words a person would say. */
export const boardCaption = (b: BoardRef) =>
  [b.pages && b.pages > 1 ? `page ${b.page ?? 1} of ${b.pages}` : "", b.selection ? "selected part" : ""].filter(Boolean).join(", ");

/** A board's picture in a sent message: a card with its title, opening the larger view. */
export function BoardCard({ board, image, onOpen, align = "end" }: { board: BoardRef; image: string; onOpen: () => void; align?: "start" | "end" }) {
  const cap = boardCaption(board);
  return (
    <button
      type="button"
      onClick={onOpen}
      onContextMenu={(e) => openBoardMenu(e, board.id)}
      title="Click to enlarge"
      className={`group flex w-56 max-w-full flex-col overflow-hidden rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] text-left hover:border-[var(--color-accent)] ${align === "end" ? "self-end" : ""}`}
    >
      {image && <img src={image} alt={board.title} className="block h-auto max-h-48 w-full bg-[var(--color-panel)] object-contain" />}
      <span className="flex items-center gap-1.5 px-2 py-1.5 text-xs">
        <LayoutDashboard size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <span className="min-w-0 flex-1 truncate font-medium">{board.title}</span>
        {cap && <span className="shrink-0 text-[var(--color-text-muted)]">{cap}</span>}
      </span>
    </button>
  );
}

/** The enlarged picture, with the way to the board itself. */
export function BoardPreviewBody({ board, image, onClose }: { board: BoardRef; image: string; onClose: () => void }) {
  return (
    <div className="flex flex-col items-center gap-3">
      <img src={image} alt={board.title} className="max-h-[70vh] max-w-[min(80vw,900px)] rounded border border-[var(--color-border)] bg-white object-contain" />
      <button
        type="button"
        onClick={() => { openBoard(board.id); onClose(); }}
        className="flex items-center gap-1.5 rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-xs text-[var(--color-on-accent)] hover:opacity-90"
      >
        <ExternalLink size={12} /> Open board
      </button>
    </div>
  );
}
