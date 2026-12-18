import { useEffect } from "react";
import * as api from "@/lib/tauri";
import { cleanItems } from "@/lib/board";
import { isLight } from "@/lib/ink";
import { applySteps, normPages, openLists, splitPages } from "@/lib/boardPages";
import type { BoardItem } from "@/lib/types";
import { boardPng } from "@/components/Board/exportPng";
import { setPictureSource } from "@/components/Board/paint";

setPictureSource((hash) => api.getBoardPicture(hash).then((p) => p.src)); // boards are read with their pictures beside them

/**
 * Serves the backend's board pictures (`board_read` with `view`, POST /api/boards/:id/snapshot): draws the
 * saved board with the same export as "Send to chat", so it looks as the board does, maths typeset.
 * Mounted once, app-wide; see `board_snapshot.rs` for the other half.
 */
let last: { id: string; rev: number; wire: BoardItem[] } | null = null; // the board drawn last, as the app had it

export function useBoardSnapshotBridge(): void {
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    api.onBoardSnapshotRequest(async (req) => {
      try {
        // From the list a tab has open, or the one drawn last time, and only what changed since: the same objects, whose
        // outlines are made already. A full board read whole and made afresh took most of a second.
        const base = openLists.get(req.boardId)?.() ?? (last?.id === req.boardId ? last : null);
        let b = await api.getBoard(req.boardId, base ? { rev: base.rev, of: base.wire.length } : undefined);
        const since = b.itemsSince && base && applySteps(base.wire, b.itemsSince);
        if (b.itemsSince && !since) b = await api.getBoard(req.boardId);
        const wire = since || b.items || [];
        last = { id: req.boardId, rev: b.updatedAt, wire };
        const pages = normPages(b.pages);
        const items = splitPages(cleanItems(wire), pages)[req.page] ?? [];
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
