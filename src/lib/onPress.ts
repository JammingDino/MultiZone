import type { MouseEvent, PointerEvent } from "react";

/** The control a mouse has already run by going down on it; its click is not a second run. */
let pressed: EventTarget | null = null;

/**
 * Handlers that open something as the mouse button goes down, not when it comes up about 80 ms later, as chats do
 * (R17, T203). A finger, a pen and the keyboard still run it on the click: a finger going down may be a scroll.
 * For opening and folding only: a press cannot be taken back by sliding off, so nothing that makes or deletes.
 */
export function onPress<T extends HTMLElement>(run: () => void) {
  /** On a button inside the row, which has its own job. */
  const inner = (e: MouseEvent<T>) => { const b: Element | null = (e.target as Element).closest("button"); return !!b && b !== e.currentTarget; };
  return {
    onPointerDown: (e: PointerEvent<T>) => {
      pressed = null;
      if (e.pointerType !== "mouse" || e.button !== 0 || e.ctrlKey || e.metaKey || inner(e)) return;
      pressed = e.currentTarget;
      run();
    },
    // What opened may have taken the focus (a new chat's box, a dialog): the button under the mouse must not take it back.
    onMouseDown: (e: MouseEvent<T>) => { if (pressed === e.currentTarget && e.currentTarget.tagName === "BUTTON") e.preventDefault(); },
    onClick: (e: MouseEvent<T>) => {
      // `detail` is 0 for Enter, Space and .click(): never the end of a press.
      const done = e.detail > 0 && pressed === e.currentTarget;
      pressed = null;
      if (!done && !inner(e)) run();
    },
  };
}
