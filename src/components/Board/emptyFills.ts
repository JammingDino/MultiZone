import type { BoardItem } from "@/lib/types";
import type { View } from "@/lib/board";

/** A frame that fills itself and holds nothing says so, centred in it (drawn over the board, moved with the view). */
export function emptyFills(items: BoardItem[]): { x: number; y: number; w: number; h: number; by: "project" | "running" }[] {
  const chats = items.filter((c) => c.t === "chat");
  return items.flatMap((f) => (f.t === "frame" && f.fill && !chats.some((c) => c.t === "chat" && c.x + c.w / 2 >= f.x && c.x + c.w / 2 <= f.x + f.w && c.y + c.h / 2 >= f.y && c.y + c.h / 2 <= f.y + f.h)
    ? [{ x: f.x, y: f.y, w: f.w, h: f.h, by: f.fill.by }] : []));
}

export function syncEmptyFills(host: HTMLDivElement, items: BoardItem[], v: View) {
  const list = emptyFills(items).filter((e) => e.w * v.z >= 140 && e.h * v.z >= 60);
  while (host.childElementCount > list.length) host.lastElementChild!.remove();
  while (host.childElementCount < list.length) { const d = document.createElement("div"); d.className = "mz-empty-fill"; host.append(d); }
  list.forEach((e, i) => {
    const d = host.children[i] as HTMLElement, w = Math.min(e.w * v.z - 24, 300);
    d.textContent = e.by === "running" ? "Nothing running right now" : "Nothing in this project yet";
    d.style.width = `${w}px`;
    d.style.transform = `translate(${(e.x + e.w / 2) * v.z + v.x - w / 2}px, ${(e.y + e.h / 2) * v.z + v.y - 14}px)`;
  });
}
