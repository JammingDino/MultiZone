/**
 * Hold to dictate: calls `released` once, when this finger or button lets go wherever it has got to, when the system
 * takes the pointer, or when the window is left. Drifting off the button, or another finger, ends nothing.
 */
export function onRelease(pointerId: number, released: () => void, target: EventTarget = window) {
  const pointer = (e: Event) => { if ((e as PointerEvent).pointerId === pointerId) done(); };
  const done = () => {
    target.removeEventListener("pointerup", pointer, true);
    target.removeEventListener("pointercancel", pointer, true);
    target.removeEventListener("blur", done);
    released();
  };
  target.addEventListener("pointerup", pointer, true);
  target.addEventListener("pointercancel", pointer, true);
  target.addEventListener("blur", done); // no capture: only the window's own
}
