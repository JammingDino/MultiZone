import { useApp } from "@/store/app";
import type { TabLayout } from "@/lib/tabLayout";

/**
 * A mouse press opens the chat or board as the button goes down, not when it comes up (R17): a click holds the button about
 * 80 ms, so it is on screen by the time it would have started drawing. One not read yet opens once `ready`, so it never
 * shows empty first. A press that becomes a drag puts the tiles back as they were.
 */
type Press = { key: string; layout: TabLayout; active: string | null; done?: TabLayout };
let pressed: Press | null = null;

export function openOnPress(key: string, open: () => void, ready?: Promise<unknown>) {
  const s = useApp.getState(), p: Press = (pressed = { key, layout: s.tabLayout, active: s.activeChatId });
  const go = () => { if (pressed !== p) return; open(); p.done = useApp.getState().tabLayout; };
  // Forgotten once the click that ends this press has run (it comes in the same task as the button going up).
  const end = () => { removeEventListener("pointerup", end, true); removeEventListener("pointercancel", end, true); setTimeout(() => { if (pressed === p) pressed = null; }); };
  addEventListener("pointerup", end, true); addEventListener("pointercancel", end, true);
  if (ready) void ready.then(go, () => {});
  else go();
}

/** Whether the press this click ends has opened it already. */
export const openedByPress = (key: string) => pressed?.key === key && !!pressed.done;

export function undoPress() {
  const p = pressed;
  pressed = null;
  // Unless something else has moved the tiles since.
  if (p?.done && useApp.getState().tabLayout === p.done) {
    useApp.getState().updateTabLayout(() => p.layout);
    useApp.setState({ activeChatId: p.active });
  }
}
