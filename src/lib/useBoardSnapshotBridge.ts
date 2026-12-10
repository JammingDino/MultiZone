import { useEffect } from "react";
import * as api from "@/lib/tauri";
import { cleanItems } from "@/lib/board";
import { isLight } from "@/lib/ink";
import { normPages, splitPages } from "@/lib/boardPages";
import { boardPng } from "@/components/Board/exportPng";

/**
 * Serves the backend's board pictures (`board_read` with `view`, POST /api/boards/:id/snapshot): draws the
 * saved board with the same export as "Send to chat", so it looks as the board does, maths typeset.
 * Mounted once, app-wide; see `board_snapshot.rs` for the other half.
 */
export function useBoardSnapshotBridge(): void {
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    api.onBoardSnapshotRequest(async (req) => {
      try {
        const b = await api.getBoard(req.boardId);
        const pages = normPages(b.pages);
        const items = splitPages(cleanItems(b.items), pages)[req.page] ?? [];
        const light = isLight(b.paperColor);
        const css = getComputedStyle(document.documentElement);
        const ink = light === null ? css.getPropertyValue("--color-text").trim() || "#000" : light ? "#111827" : "#e5e7eb";
        const bg = b.paperColor || css.getPropertyValue("--color-bg").trim() || "#fff";
        const frame = req.rect && { box: [req.rect[0], req.rect[1], req.rect[0] + req.rect[2], req.rect[1] + req.rect[3]] as [number, number, number, number], maxSide: req.maxPx };
        const png = await boardPng(items, b.paper, bg, ink, { unit: b.unit ?? "px", scale: b.scale ?? 1 }, frame ?? { maxSide: req.maxPx });
        if (!png) throw new Error("there is nothing on that page to draw");
        const url = await new Promise<string>((res, rej) => { const r = new FileReader(); r.onload = () => res(String(r.result)); r.onerror = () => rej(r.error); r.readAsDataURL(png); });
        await api.resolveBoardSnapshot(req.id, url, null);
      } catch (e) {
        await api.resolveBoardSnapshot(req.id, null, e instanceof Error ? e.message : String(e)).catch(() => {});
      }
    }).then((fn) => { if (disposed) fn(); else unlisten = fn; }).catch((e) => console.warn("could not listen for board snapshot requests", e));
    return () => { disposed = true; unlisten?.(); };
  }, []);
}
