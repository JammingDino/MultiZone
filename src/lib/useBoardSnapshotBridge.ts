import { useEffect } from "react";
import * as api from "@/lib/tauri";
import { later } from "@/lib/part";

const boardDraw = later(() => import("@/lib/boardDraw"));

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
        const { boardToDraw, boardColours, boardPng } = await boardDraw();
        const { b, pages } = await boardToDraw(req.boardId);
        const items = pages[req.page] ?? [];
        const { ink, bg } = boardColours(b);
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
