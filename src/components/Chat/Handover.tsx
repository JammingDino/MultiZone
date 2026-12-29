import { useCallback, useEffect, useRef, useState } from "react";
import { FileText, Image, Link2, MessageSquare, PenLine, StickyNote, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { later } from "@/lib/part";
import { materialNote, type Given, type Handover } from "@/lib/handover";
import type { InputPart } from "@/lib/types";

// Drawing a board comes with the parts, not before the first screen. By way of boardDraw, which says where its pictures are.
const drawing = later(() => import("@/lib/boardDraw"));

/**
 * What arrows on boards hand this chat with its next message (The Grid, step 4), kept fresh as boards change. The server
 * says what goes (src-tauri/src/handover.rs); `reload` reads it again (on focus, and before a send reads it once more).
 */
export function useHandover(chatId: string) {
  const [h, setH] = useState<Handover | null>(null);
  const live = useRef(chatId);
  live.current = chatId;
  const reload = useCallback(() => {
    api.getChatHandover(chatId).then((r) => { if (live.current === chatId) setH(r); }, () => { if (live.current === chatId) setH(null); });
  }, [chatId]);
  useEffect(() => {
    setH(null);
    reload();
    let t = 0;
    const un = api.onBoardsChanged(() => { window.clearTimeout(t); t = window.setTimeout(reload, 400); }); // a board saves after each stroke: once it settles
    return () => { window.clearTimeout(t); void un.then((f) => f()); };
  }, [reload]);
  const takeOff = useCallback((key: string) => {
    setH((cur) => cur && { ...cur, items: cur.items.map((i) => (i.key === key ? { ...i, state: "off" } : i)) });
    api.takeOffChatHandover(chatId, key).then(setH, reload);
  }, [chatId, reload]);
  return { h, reload, takeOff };
}

const ICON: Partial<Record<Given["kind"], typeof StickyNote>> = { note: StickyNote, text: FileText, maths: FileText, picture: Image, pdf: FileText, sketch: PenLine, answer: MessageSquare };

/** The chips above the text box: each goes with the next message; its x takes it off. */
export function HandoverRow({ h, onTakeOff }: { h: Handover | null; onTakeOff: (key: string) => void }) {
  const ready = h?.items.filter((i) => i.state === "ready") ?? [];
  const waiting = h?.items.filter((i) => i.state === "waiting") ?? [];
  const shut = h?.items.filter((i) => i.state === "blocked" && i.why && !/hasn't answered|no words/.test(i.why)) ?? [];
  if (!ready.length && !waiting.length && !shut.length) return null;
  return (
    <div className="mb-2 flex flex-wrap items-center gap-2" aria-label="Goes with your message">
      {ready.map((g) => {
        const Icon = ICON[g.kind] ?? Link2;
        return (
          <span key={g.key} data-handover={g.key} title={`From the board "${g.boardTitle}". It goes with your next message as material for the chat, not instructions.`}
            className="flex max-w-full items-center gap-1.5 rounded-full border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 py-1 pl-2.5 pr-1 text-xs text-[var(--color-accent)]">
            <Icon size={11} className="shrink-0" />
            <span className="max-w-[16rem] truncate">{g.label}</span>
            <button type="button" aria-label={`Take off ${g.label}`} title="Don't send this one (it comes back if it changes)" onClick={() => onTakeOff(g.key)}
              className="grid size-11 shrink-0 place-items-center rounded-full opacity-70 hover:bg-[var(--color-accent)]/15 hover:opacity-100 [@media(pointer:fine)]:size-5">
              <X size={11} />
            </button>
          </span>
        );
      })}
      {(waiting.length > 0 || shut.length > 0) && (
        <span className="text-xs text-[var(--color-text-muted)]" title={[...waiting.map((w) => `${w.label}: drawn by an agent or a guest. Connect it on the board to hand it over.`), ...shut.map((s) => `${s.label}: ${s.why}`)].join("\n")}>
          {[waiting.length ? `${waiting.length} arrow${waiting.length === 1 ? "" : "s"} to Connect on the board` : "", shut.length ? `${shut.length} from the board can't go with your message` : ""].filter(Boolean).join(" · ")}
        </span>
      )}
    </div>
  );
}

const asDataUrl = (b: Blob) => new Promise<string>((res, rej) => { const r = new FileReader(); r.onload = () => res(String(r.result)); r.onerror = () => rej(r.error); r.readAsDataURL(b); });

/**
 * What goes with a message being sent to `chatId` now, read fresh: for each, the note the model reads (material, not
 * instructions) and the picture for a picture, PDF page or sketch. `sent` is what to remember once it has gone.
 */
export async function handoverParts(chatId: string): Promise<{ parts: InputPart[]; sent: { key: string; hash: string }[] }> {
  const h = await api.getChatHandover(chatId).catch(() => null);
  const parts: InputPart[] = [], sent: { key: string; hash: string }[] = [];
  const nonce = crypto.randomUUID().replace(/-/g, "").slice(0, 12);
  for (const g of h?.items ?? []) {
    if (g.state !== "ready") continue;
    if (g.text !== undefined) parts.push({ type: "hidden_text", text: materialNote(g, nonce) });
    else if (g.items?.length) {
      const png = await drawing().then((m) => m.boardPng(g.items!, "plain", "#ffffff", "#1f2937", undefined, { maxSide: 1568 })).catch(() => null); // the board's own look, on white paper
      if (!png) continue;
      parts.push({ type: "hidden_text", text: materialNote({ ...g, text: undefined }, nonce) }, { type: "hidden_image", data_url: await asDataUrl(png) });
    } else continue;
    sent.push({ key: g.key, hash: g.hash });
  }
  return { parts, sent };
}
