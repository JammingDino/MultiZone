import { useCallback, useEffect, useState } from "react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import type { Board } from "@/lib/types";
import { oneAtATime } from "@/lib/oneAtATime";

/** A board's versions, newest first: keep one now, put one back (the board as it was is kept first, so a restore can be
 *  undone the same way), or open one as a new board beside this one, as the original's history does. */
export function HistoryPanel({ boardId, onBefore, onRestored, onCopied }: { boardId: string; onBefore: () => Promise<void>; onRestored: (b: Board) => void; onCopied: (b: Board) => void }) {
  const [list, setList] = useState<api.BoardVersion[] | null>(null);
  const [label, setLabel] = useState("");
  const [error, setError] = useState<string | null>(null);
  const refresh = useCallback(() => api.listBoardVersions(boardId).then(setList).catch((e) => setError(plainError(e))), [boardId]);
  useEffect(() => { void refresh(); }, [refresh]);
  const [one] = useState(oneAtATime);
  const keep = () => api.saveBoardVersion(boardId, label).then((r) => { setList(r.versions); setLabel(""); }).catch((e) => setError(plainError(e)));
  const restore = (id: string) => onBefore().then(() => api.restoreBoardVersion(boardId, id)).then((b) => { onRestored(b); void refresh(); }).catch((e) => setError(plainError(e)));
  const copy = (id: string) => api.copyBoardVersion(boardId, id).then(onCopied).catch((e) => setError(plainError(e)));
  return (
    <div role="group" aria-label="Board history" className="pointer-events-auto flex max-h-72 w-80 max-w-full flex-col gap-1.5 overflow-y-auto mz-ink rounded-2xl bg-[var(--color-panel)] p-2 text-xs">
      <div className="flex gap-1.5">
        <input aria-label="Name this version" value={label} placeholder="Name this version (optional)" maxLength={100} onChange={(e) => setLabel(e.target.value)} onKeyDown={(e) => { if (e.key !== "Escape") e.stopPropagation(); if (e.key === "Enter") void one(keep); }}
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
        <button type="button" onClick={() => void one(keep)} className="shrink-0 rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)]">Keep this</button>
      </div>
      {error && <p role="alert" className="text-[var(--color-danger-ink,#e5484d)]">{error}</p>}
      {list && !list.length && <p className="text-[var(--color-text-muted)]">No versions yet. One is kept before the first save after five quiet minutes, and before a restore; older ones are thinned out (every one from the last hour, one every three hours for a day, one a day for a fortnight, one a week for eight weeks).</p>}
      <ol aria-label="Versions" className="flex flex-col gap-1">
        {list?.map((v) => (
          <li key={v.id} className="flex items-center gap-2 rounded border border-[var(--color-border)] px-1.5 py-1">
            <span className="min-w-0 flex-1">
              <span className="block truncate">{v.label || new Date(v.createdAt).toLocaleString()}</span>
              <span className="block text-[var(--color-text-muted)]">{v.label ? `${new Date(v.createdAt).toLocaleString()}, ` : ""}{v.items} item{v.items === 1 ? "" : "s"}</span>
            </span>
            <button type="button" onClick={() => void restore(v.id)} className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)]">Restore</button>
            <button type="button" title="Open as a new board" aria-label={`Open ${v.label || "this version"} as a new board`} onClick={() => void copy(v.id)} className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)]">As new</button>
          </li>
        ))}
      </ol>
    </div>
  );
}
