import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { tabbables, wrapTab } from "@/lib/keyboard";

/** What had the focus before each open menu (Popover writes it). */
export const menuOpeners = new WeakMap<Element, HTMLElement>();

function take(panel: HTMLElement, now: boolean) {
  const at = document.activeElement;
  if (at !== panel && panel.contains(at)) return;
  // On a touch screen not a field: that would open the keyboard over the dialog.
  const touch = window.matchMedia("(pointer: coarse)").matches;
  const first = tabbables(panel).find((el) => !el.closest("[data-dialog-close]") && !(touch && el.matches("input, textarea")));
  ((now && !first?.matches("input, textarea") ? null : first) ?? panel).focus({ preventScroll: true });
}

/**
 * A modal's hold on focus (0.21): it takes focus when it opens, Tab and
 * Shift+Tab go round its own controls instead of out to the window behind,
 * and focus goes back to where it was when it closes.
 *
 * Opening focuses the first control that is not marked `data-dialog-close`
 * (the ✕ in the corner is nobody's first choice), unless something inside
 * already took focus (an `autoFocus` field). A menu portalled out of the
 * dialog keeps its own keys: only Tab from inside the panel is wrapped.
 */
export function useDialogFocus(ref: RefObject<HTMLElement | null>, active = true) {
  // Where focus was, read while rendering: by the time an effect runs, an
  // `autoFocus` field inside the dialog has already taken it.
  const openerRef = useRef<HTMLElement | null>(null);
  const wasActive = useRef(false);
  if (active && !wasActive.current) {
    const at = document.activeElement as HTMLElement | null, menu = at?.closest("[data-mz-popover]");
    openerRef.current = (menu && menuOpeners.get(menu)) || at;
  }
  wasActive.current = active;

  // At once, or what is typed before the next frame goes on into the box behind (a chat's draft). Only a field or the
  // panel so soon: an Enter still on its way from the press that opened it must not land on a button.
  useLayoutEffect(() => { if (active && ref.current) take(ref.current, true); }, [active]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const panel = ref.current;
    if (!active || !panel) return;
    const opener = openerRef.current;
    const raf = requestAnimationFrame(() => take(panel, false));
    const onKey = (e: KeyboardEvent) => wrapTab(e, panel);
    panel.addEventListener("keydown", onKey);
    return () => {
      cancelAnimationFrame(raf);
      panel.removeEventListener("keydown", onKey);
      // Not if the user has moved on (a palette command opened something else).
      const a = document.activeElement;
      if ((!a || a === document.body || panel.contains(a)) && opener && opener !== document.body && opener.isConnected) {
        opener.focus({ preventScroll: true });
      }
    };
  }, [active]); // eslint-disable-line react-hooks/exhaustive-deps
}
