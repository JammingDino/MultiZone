// A chat card close up (The Grid): the end of the chat, drawn by the chat's own message components, so it looks exactly like
// the chat in its tab, in every theme and message style. It is still (paneChat.ts CardView): it follows nothing between two
// draws, and the card (chatCards.ts) decides when to draw it again.
import { byId } from "@/lib/byId";
import { startTransition, useMemo } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { ActionsReady } from "@/components/Message/MessageActions";
import { RemotePictures } from "@/components/Renderers/Markdown";
import { Row, useShownMessages } from "@/components/Chat/MessageThread";
import { SpendLimitNotice } from "@/components/Chat/SpendLimitNotice";
import { TurnErrorNotice } from "@/components/Chat/TurnErrorNotice";
import { groupThread } from "@/lib/grouping";
import { KeptScope } from "@/lib/kept";
import { CardDrawn, CardView, PaneChat } from "@/lib/paneChat";
import { firstTurns } from "@/lib/threadWindow";
import type { Message } from "@/lib/types";
import { useApp, type StreamingState } from "@/store/app";

export interface CardThreadProps {
  chatId: string;
  /** The chat's newest messages. */
  rows: Message[];
  streaming?: StreamingState;
  /** The other zones answering beside it, by lane. */
  lanes?: Record<string, StreamingState>;
  /** Room on the card, in screen px. */
  w: number;
  h: number;
  /** When it is drawn, for what counts time in it. */
  at: number;
}

const NONE: Record<string, StreamingState> = {}, NO_ZONES: { zoneId: string }[] = [];
/** A message of yours cut by the card's top to a sliver is not shown at all: its place stays, so nothing moves. Seen by the
 * browser once it has laid the card out, never asked for. */
const SLIVER = 40;
const noSliver = (thread: HTMLDivElement | null) => {
  const page = thread?.firstElementChild;
  if (!thread || !page) return;
  const look = new ResizeObserver(() => {
    const top = thread.getBoundingClientRect().top, k = thread.offsetHeight ? thread.getBoundingClientRect().height / thread.offsetHeight : 1;
    for (const e of page.querySelectorAll<HTMLElement>(":scope > [data-you]")) {
      const b = (e.querySelector(".mz-user-row") ?? e).getBoundingClientRect(); // not the room under it for its buttons
      e.style.visibility = b.top < top - 1 && b.bottom - top < SLIVER * k && e.nextElementSibling ? "hidden" : "";
    }
  });
  look.observe(page); look.observe(thread);
  return () => look.disconnect();
};
/** Letters of an answer worth drawing for a card this big, in steps, so a card sized a little differently draws the same. */
const lettersFor = (w: number, h: number) => { let n = 500; while (n < (w * h) / 90) n = Math.ceil(n * 1.25); return n; };

export function CardThread({ chatId, rows, streaming, lanes = NONE, w, h, at }: CardThreadProps) {
  const zones = useApp((s) => s.chatZonesByChat[chatId]) ?? NO_ZONES;
  const order = useMemo(() => zones.map((z) => z.zoneId), [zones]);
  const columns = useApp((s) => byId(s.chats, chatId)?.zoneLayout ?? s.appSettings.zoneLayout) === "columns";
  const shown = useShownMessages(chatId, rows);
  const units = useMemo(() => groupThread(shown, streaming, lanes, order), [shown, streaming, lanes, order]);
  const chars = lettersFor(w, h), view = useMemo(() => ({ chars, rows }), [chars, rows]), top = useMemo(() => ({ ...view, start: true }), [view]);
  const from = units.length - firstTurns(h, units.map((u) => (u.type === "user" ? u.message.content.length : u.blocks.reduce((n, b) => n + (b.kind === "text" ? b.text.length : 200), 0))).reverse());
  const lastBot = units.map((u) => u.type).lastIndexOf("bot"), guests = rows.some((m) => m.author); // no picture is fetched for what a guest can steer (MessageThread)
  const still = !streaming && !Object.keys(lanes).length; // while it is written its end shows, as in the chat
  const answer = still && lastBot === units.length - 1 ? lastBot : -1; // a finished answer shows from its start
  const wide = columns && units.some((u) => u.type === "bot" && u.perspectives.length > 0);
  return (
    <PaneChat.Provider value={chatId}><CardView.Provider value={view}><CardDrawn.Provider value={at}><RemotePictures value={!guests}><ActionsReady value={false}>
      {/* The thread's own classes (MessageThread.tsx); reversed, so its end shows whatever its height, with nothing to scroll. */}
      <div ref={noSliver} className={`mz-thread mz-card-thread ${w < 400 ? "px-3" : "px-3 sm:px-6"}`} data-wide={w - 48 >= 832 ? "" : undefined}>
        <div className={`mx-auto flex w-full flex-col gap-5 pb-4 pt-4 ${wide ? "" : "max-w-3xl"}`}>
          {units.map((u, i) => i >= from && (
            <KeptScope key={u.type === "user" ? u.message.id : `bot-${i}`} chat={chatId} id={u.type === "user" ? u.message.id : u.messageIds[0] ?? `bot-${i}`}>
              <div className="flex flex-col gap-5" data-answer={i === answer ? "" : undefined} data-you={u.type === "user" ? "" : undefined}><CardView.Provider value={i === answer ? top : view}><Row unit={u} isLatest={i === lastBot} /></CardView.Provider></div>
            </KeptScope>
          ))}
          <TurnErrorNotice chatId={chatId} />
          <SpendLimitNotice chatId={chatId} />
        </div>
      </div>
    </ActionsReady></RemotePictures></CardDrawn.Provider></CardView.Provider></PaneChat.Provider>
  );
}

/** A thread in `el`, drawn when asked. As a transition: a long answer is laid out in slices, between the board's frames. A few more words (`now`) are
 * drawn at once, so the card, its head and what moves on the board change in one frame, not two. */
export function threadIn(el: HTMLElement): { draw: (p: CardThreadProps, now?: boolean) => void; drop: () => void } {
  const root = createRoot(el);
  let drawn = false; // the first time is all of the chat's end: in slices
  return { draw: (p, now) => (now && drawn ? flushSync : startTransition)(() => { drawn = true; root.render(<CardThread {...p} />); }), drop: () => void setTimeout(() => root.unmount()) }; // not while React is drawing the board that lets it go
}
