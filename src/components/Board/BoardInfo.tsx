import { useEffect, useState } from "react";
import * as api from "@/lib/tauri";
import { mb, sizeWords } from "@/lib/boardRoom";
import type { Board } from "@/lib/types";

/** Board menu → Board info: how big the board is against its limit, and what takes the room. */
export function BoardInfo({ boardId, raise }: { boardId: string; raise: (to: number) => void }) {
  const [size, setSize] = useState<Board["size"]>();
  useEffect(() => { void api.getBoard(boardId).then((b) => setSize(b.size)).catch(() => setSize(undefined)); }, [boardId]);
  return (
    <div role="group" aria-label="Board info" className="pointer-events-auto flex w-80 max-w-full flex-col gap-1 mz-ink rounded-2xl bg-[var(--color-panel)] p-3 text-xs">
      <p className="font-medium text-[var(--color-text)]">{size ? `${mb(size.bytes)} MB of ${size.limit ? `${size.limit} MB` : "no limit"}` : "Reading the size…"}</p>
      {size && <p className="text-[var(--color-text-muted)]">{sizeWords(size)}</p>}
      {!!size?.pictures && size.pictures > size.bytes && <p className="text-[var(--color-text-muted)]">Pictures are kept beside the board, once each, and don't count towards its limit.</p>}
      <p className="text-[var(--color-text-muted)]">Big boards open and save more slowly. Limits are in Settings → Boards.</p>
      {size && size.limit > 0 && <button type="button" onClick={() => raise(0)} className="self-start rounded font-medium text-[var(--color-accent)]">Raise the limit</button>}
    </div>
  );
}
