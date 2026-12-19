import { createContext, startTransition, useCallback, useRef, useContext, useEffect, useState, useSyncExternalStore } from "react";
import { useOptionalView } from "@danfessler/trellis-react";
import { afterPaint } from "@/lib/afterPaint";
import { useApp } from "@/store/app";

/**
 * The chat a component is drawn inside (0.18.3). With several chats open side
 * by side, "the active chat" is only the focused one; a message in another
 * pane must still colour itself by its own chat.
 */
export const PaneChat = createContext<string | null>(null);

export function usePaneChatId(): string | null {
  const pane = useContext(PaneChat);
  // Inside a pane the active chat is not followed at all: every message of every open tab redrew on each switch.
  return useApp((s) => pane ?? s.activeChatId);
}

const still = () => () => {};
/** Whether the tab this is drawn in is in front of its pane (always, outside the tiles; always true while `needed` is false). It follows the tab itself: picking another does not draw a tab's content again. */
export function useInFront(needed = true): boolean {
  const view = useOptionalView();
  // `needed` false: the caller only cares while something is live, so a tab coming and going draws nothing (R17).
  return useSyncExternalStore(view?.subscribe ?? still, () => !needed || view?.getState().visible !== false);
}

/** Whether this tab is in front right now, asked when needed (a key press) rather than followed: reading it draws nothing. */
export function useFrontNow(): () => boolean {
  const view = useOptionalView();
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
