import { createContext, startTransition, useCallback, useRef, useContext, useEffect, useState, useSyncExternalStore } from "react";
import type { useView } from "@danfessler/trellis-react";
import { afterPaint } from "@/lib/afterPaint";
import { useApp } from "@/store/app";
import type { Message } from "@/lib/types";

/**
 * The chat a component is drawn inside (0.18.3). With several chats open side
 * by side, "the active chat" is only the focused one; a message in another
 * pane must still colour itself by its own chat.
 */
export const PaneChat = createContext<string | null>(null);

/** The tiles' view a component is drawn in (Tiles.tsx fills it). Ours, so that the start-up script needs none of their library. */
export const PaneView = createContext<ReturnType<typeof useView> | null>(null);

export function usePaneChatId(): string | null {
  const pane = useContext(PaneChat);
  // Inside a pane the active chat is not followed at all: every message of every open tab redrew on each switch.
  return useApp((s) => pane ?? s.activeChatId);
}

/**
 * Set round a chat drawn on a board's card (components/Board/CardThread.tsx): the same messages, still. They take the chat's
 * rows from here (the newest, read for the card), show about the last `chars` letters of each answer (the first, with
 * `start`), and follow nothing between two draws of the card.
 */
export const CardView = createContext<{ chars: number; rows: Message[]; start?: boolean } | null>(null);
/** Round a real chat inside a card: it opens where its still card stood, at the start of an answer too long for it, not at its end. */
export const FromAnswer = createContext(false);
/** When the card was drawn, for what counts time in it; 0 in a chat, which keeps its own clock. */
export const CardDrawn = createContext(0);

/** Something read from a chat's messages: followed in a chat, read off the card's rows on a card. */
export function useRows<T>(chatId: string, read: (rows: Message[] | undefined) => T): T {
  const card = useContext(CardView);
  const live = useApp((s) => (card ? null : read(s.messagesByChat[chatId])));
  return card ? read(card.rows) : (live as T);
}

const still = () => () => {};
/** Whether the tab this is drawn in is in front of its pane (always, outside the tiles; always true while `needed` is false). It follows the tab itself: picking another does not draw a tab's content again. */
export function useInFront(needed = true): boolean {
  const view = useContext(PaneView);
  // `needed` false: the caller only cares while something is live, so a tab coming and going draws nothing (R17).
  return useSyncExternalStore(view?.subscribe ?? still, () => !needed || view?.getState().visible !== false);
}

/** Whether this tab is in front right now, asked when needed (a key press) rather than followed: reading it draws nothing. */
export function useFrontNow(): () => boolean {
  const view = useContext(PaneView);
  const ref = useRef(view);
  ref.current = view;
  return useCallback(() => ref.current?.getState().visible !== false, []);
}

/** The chat in front, for the panels about it beside the chat: they follow a frame later, so the chat itself is never kept waiting by them. */
export function useSettledChatId(): string | null {
  const [id, setId] = useState(() => useApp.getState().activeChatId);
  useEffect(() => {
    let stop = () => {};
    const take = () => startTransition(() => setId(useApp.getState().activeChatId));
    take();
    const off = useApp.subscribe((s, was) => {
      if (s.activeChatId === was.activeChatId) return;
      stop();
      stop = afterPaint(take);
    });
    return () => { off(); stop(); };
  }, []);
  return id;
}
