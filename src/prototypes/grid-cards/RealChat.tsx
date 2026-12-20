// A chat card close up, drawn by the chat's own components (Message.tsx's UserMessage and BotTurnView, grouped by
// groupThread as MessageThread does), so it looks exactly like the chat in its tab, in every theme and message style.
import { useMemo } from "react";
import { BotTurnView, UserMessage } from "../../components/Message/Message";
import { groupThread } from "../../lib/grouping";
import { PaneChat } from "../../lib/paneChat";
import type { CardState } from "../../lib/gridCards";
import { gridTone, type GridPalette } from "../../lib/gridTheme";
import type { Message, Zone } from "../../lib/types";
import { useApp } from "../../store/app";

export const SAMPLE_ZONES = [
  { id: "z-work", name: "Work", accentColor: "#5b8def", model: "a cloud model" },
  { id: "z-home", name: "Home", accentColor: "#3fb68b", model: "a local model" },
] as unknown as Zone[];
// The store's zones: the answering zone's name and colour on each answer come from here, as in the app.
useApp.setState({ zones: SAMPLE_ZONES } as never);

let n = 0;
const msg = (chatId: string, role: Message["role"], text: string, extra: Partial<Message> = {}): Message => ({
  id: `m${++n}`, chatId, role, content: JSON.stringify([{ type: "text", text }]), toolCalls: null, toolCallId: null, reasoning: null,
  zoneId: null, activeZoneId: role === "assistant" ? "z-home" : null, edited: false, createdAt: 1_766_200_000_000 + n * 60_000, ...extra,
} as Message);

export function sampleThread(chatId: string): Message[] {
  if (chatId === "c1") return [
    msg(chatId, "user", "Lay out every booking deadline before the trip in March."),
    msg(chatId, "assistant", "", { activeZoneId: "z-work", toolCalls: JSON.stringify([{ id: "t2", type: "function", function: { name: "web_search", arguments: JSON.stringify({ query: "Queenstown lodge deposit deadline" }) } }]) }),
    msg(chatId, "tool", "3 results", { toolCallId: "t2", activeZoneId: null }),
    msg(chatId, "assistant", "Found 5 so far:\n\n| What | By |\n|---|---|\n| Flights | 12 Jan |\n| Lodge deposit | 20 Jan |\n| Car | 1 Feb |\n\nChecking the venue emails for the rest…", { activeZoneId: "z-work" }),
  ];
  return [
    msg(chatId, "user", "Sort the notes folder by topic and drop the duplicates."),
    msg(chatId, "assistant", "", { toolCalls: JSON.stringify([{ id: "t1", type: "function", function: { name: "list_dir", arguments: JSON.stringify({ path: "notes/" }) } }]) }),
    msg(chatId, "tool", "48 files", { toolCallId: "t1", activeZoneId: null }),
    msg(chatId, "assistant", "I've grouped the **48 notes** into 6 topics:\n\n- Trip planning (12)\n- Thesis (9)\n- House (8)\n- Recipes, Bench, Misc\n\n4 are duplicates. To move them I need to write to `notes/`. Shall I go ahead?"),
  ];
}

/** The card: the chat tab's own header strip, then its real thread, at the card's size. */
export function RealChatCard({ chatId, title, state, word, zone, p, width = 340, height = 380 }: {
  chatId: string; title: string; state: CardState; word: string; zone: { name: string; colour: string }; p: GridPalette; width?: number; height?: number;
}) {
  const units = useMemo(() => groupThread(sampleThread(chatId), undefined), [chatId]);
  const t = gridTone(state, p);
  return (
    <div className="flex flex-col overflow-hidden rounded-[14px] bg-[var(--color-panel)]" style={{ width, height, boxShadow: `inset 0 0 0 ${t.edgeW}px ${t.edge}${t.glow ? `, 0 0 0 4px color-mix(in srgb, ${t.glow} 45%, transparent)` : ""}` }}>
      <div className="flex min-w-0 shrink-0 items-center gap-2 border-b border-[var(--color-border)] px-3 py-2 text-xs">
        <span aria-hidden className="h-2 w-2 shrink-0 rounded-full" style={{ background: zone.colour }} />
        <span className="min-w-0 flex-1 truncate font-medium">{title}</span>
        <span className="shrink-0 rounded-full px-1.5 py-0.5 text-[10.5px] font-medium" style={{ background: t.chip, color: t.word }}>{word}</span>
      </div>
      <PaneChat.Provider value={chatId}>
        {/* The thread's own classes (MessageThread.tsx), scrolled to its end as a still card is. */}
        <div className="mz-thread flex min-h-0 flex-1 flex-col-reverse overflow-hidden px-3 pt-3 [mask-image:linear-gradient(to_bottom,transparent,black_28px)]">
          <div className="mx-auto flex w-full flex-col gap-5 pb-3">
            {units.map((u, i) => u.type === "bot" ? <BotTurnView key={u.messageIds[0] ?? i} turn={u} isLatest={i === units.length - 1} /> : <UserMessage key={u.message.id} message={u.message} />)}
          </div>
        </div>
      </PaneChat.Provider>
    </div>
  );
}
