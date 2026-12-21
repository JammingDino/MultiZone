import { phoneNow } from "./mobileLayout";

export type DragPhase = "move" | "drop" | "cancel";

/** How long a finger rests on a row before a move in any direction drags it: under the browser's long press (the menu). */
const HOLD_MS = 250;

/**
 * Follow a press that may turn into a drag. Window listeners from the press,
 * so a quick flick that leaves the element before it counts as a drag is still
 * followed; the pointer is captured once it does count. Pointer events rather
 * than HTML drag-and-drop (which this window has off, for file drops).
 * `dragged` is set once it became a drag, for the click that follows to skip; `onStart` runs then.
 * `phoneToo`: a finger drags on a phone as well (there is somewhere there to drop it).
 */
export function followDrag(
  e: React.PointerEvent<HTMLElement>,
  onDrag: (x: number, y: number, phase: DragPhase) => void,
  dragged: { current: boolean },
  onStart?: () => void,
  phoneToo = false,
) {
  const el = e.currentTarget;
  const id = e.pointerId;
  const x0 = e.clientX, y0 = e.clientY;
  let moved = false;
  dragged.current = false;
  // A finger in a list (20 Dec): a swipe up or down still scrolls it, while moving sideways (the row lets the browser pan
  // only up and down: `touch-pan-y`) or holding still for a moment first picks the item up. The browser decides on each
  // move whether it scrolls, so from then on a move is refused it. A phone has no panes to drop on: as before there.
  const finger = e.pointerType === "touch" && (phoneToo || !phoneNow());
  let held = false;
  const hold = finger ? window.setTimeout(() => { held = true; el.setAttribute("data-held", ""); }, HOLD_MS) : 0;
  const noScroll = (ev: TouchEvent) => { if (held || moved) ev.preventDefault(); };
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    if (!moved) {
      // A finger or pen wobbles more than a mouse: the same dead zones as a drag in the tiles (trellis-patch.ts).
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < (ev.pointerType === "touch" ? 10 : ev.pointerType === "pen" ? 8 : 6)) return;
      // Up or down before the hold: a scroll, which the browser takes (and cancels this pointer).
      if (finger && !held && Math.abs(ev.clientY - y0) >= Math.abs(ev.clientX - x0)) return stop();
      moved = dragged.current = true;
      try { el.setPointerCapture(id); } catch { /* released already */ }
      onStart?.();
    }
    last = { x: ev.clientX, y: ev.clientY };
    onDrag(ev.clientX, ev.clientY, "move");
  };
  let last = { x: x0, y: y0 };
  const stop = () => {
    clearTimeout(hold);
    el.removeAttribute("data-held");
    window.removeEventListener("touchmove", noScroll);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", end);
    window.removeEventListener("pointercancel", end);
    window.removeEventListener("keydown", key, true);
  };
  const end = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    stop();
    if (moved) onDrag(ev.clientX, ev.clientY, ev.type === "pointerup" ? "drop" : "cancel");
  };
  // Escape puts it back, as in the tiles' own drags.
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    ev.preventDefault();
    ev.stopPropagation();
    stop();
    if (moved) onDrag(last.x, last.y, "cancel");
  };
  if (finger) window.addEventListener("touchmove", noScroll, { passive: false });
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", end);
  window.addEventListener("pointercancel", end);
  window.addEventListener("keydown", key, true);
}
