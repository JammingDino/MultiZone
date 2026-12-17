/**
 * Long press on a touch screen opens the right-click menus (0.22). iOS never
 * fires `contextmenu` for a long press, so a phone reached none of them: the
 * chat, project and zone menus, the Files tree's and the app's own fallback.
 * Rather than teach each menu about touch, a held finger dispatches the same
 * `contextmenu` event a right-click does, where the finger is. A pen on Windows
 * sends pointer events and no touches, and no `contextmenu` for a hold either.
 */

export const HOLD_MS = 500;
/** How far a finger may drift and still be holding, not scrolling. */
export const SLOP_PX = 10;
/** How long after a fired press its click is swallowed. */
const SWALLOW_MS = 700;

type Timers = { set: (f: () => void, ms: number) => unknown; clear: (h: unknown) => void };
const real: Timers = { set: (f, ms) => setTimeout(f, ms), clear: (h) => clearTimeout(h as number) };

/** The gesture alone, apart from the DOM: start, drift, cancel, fire. */
export class LongPress {
  private timer: unknown = null;
  private at = { x: 0, y: 0 };
  /** Whether this press has fired: its touchend and click must not act as a tap. */
  fired = false;

  private onFire: (x: number, y: number) => void;
  private timers: Timers;

  constructor(onFire: (x: number, y: number) => void, timers: Timers = real) {
    this.onFire = onFire;
    this.timers = timers;
  }

  start(x: number, y: number) {
    this.cancel();
    this.fired = false;
    this.at = { x, y };
    this.timer = this.timers.set(() => {
      this.timer = null;
      this.fired = true;
      this.onFire(x, y);
    }, HOLD_MS);
  }

  move(x: number, y: number) {
    if (Math.hypot(x - this.at.x, y - this.at.y) > SLOP_PX) this.cancel();
  }

  cancel() {
    if (this.timer !== null) this.timers.clear(this.timer);
    this.timer = null;
  }

  get pending() {
    return this.timer !== null;
  }
}

/** Text fields keep the platform's own long press: selecting, the loupe, paste. */
const NATIVE = "input, textarea, select, [contenteditable]:not([contenteditable='false'])";

/** Wire the gesture to the window. Returns the undo. */
export function installLongPress(): () => void {
  let target: Element | null = null;
  let swallowUntil = 0;
  const press = new LongPress((x, y) => {
    if (!target?.isConnected) return;
    navigator.vibrate?.(10);
    // A held finger may also have started selecting the word under it.
    window.getSelection()?.removeAllRanges();
    target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y }));
  });

  const onStart = (e: TouchEvent) => {
    swallowUntil = 0; // a fresh press is meant: only the held one's own click is dropped
    const t = e.target instanceof Element ? e.target : null;
    if (e.touches.length !== 1 || !t || t.closest(`canvas, ${NATIVE}`)) { // a board times its own hold, and slides from it
      press.cancel();
      press.fired = false;
      return;
    }
    target = t;
    press.start(e.touches[0].clientX, e.touches[0].clientY);
  };
  const onMove = (e: TouchEvent) => {
    if (e.touches.length !== 1) press.cancel();
    else press.move(e.touches[0].clientX, e.touches[0].clientY);
  };
  const onEnd = (e: TouchEvent) => {
    press.cancel();
    if (!press.fired) return;
    // The lift after a menu opened is not a tap on what was under the finger.
    if (e.cancelable) e.preventDefault();
    swallowUntil = Date.now() + SWALLOW_MS;
    press.fired = false;
  };
  const cancel = () => press.cancel();
  // A canvas (a board) times a held pen or finger itself: there a still pen is also writing.
  const onPenDown = (e: PointerEvent) => {
    if (e.pointerType === "pen") swallowUntil = 0;
    const t = e.target instanceof Element ? e.target : null;
    if (e.pointerType !== "pen" || e.button !== 0 || !t || t.closest(`canvas, ${NATIVE}`)) return;
    target = t;
    press.start(e.clientX, e.clientY);
  };
  const onPenMove = (e: PointerEvent) => { if (e.pointerType === "pen") press.move(e.clientX, e.clientY); };
  const onPenUp = (e: PointerEvent) => {
    if (e.pointerType !== "pen") return;
    press.cancel();
    if (!press.fired) return;
    swallowUntil = Date.now() + SWALLOW_MS;
    press.fired = false;
  };
  const onClick = (e: MouseEvent) => {
    if (Date.now() >= swallowUntil) return;
    swallowUntil = 0;
    e.preventDefault();
    e.stopPropagation();
  };
  // Android does fire its own contextmenu for a long press: whichever comes
  // first opens the menu, and the other is dropped.
  const onNative = (e: MouseEvent) => {
    if (!e.isTrusted) return;
    if (press.pending) press.cancel();
    else if (press.fired || Date.now() < swallowUntil) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  };

  const opts = { capture: true, passive: true } as const;
  window.addEventListener("touchstart", onStart, opts);
  window.addEventListener("touchmove", onMove, opts);
  window.addEventListener("touchend", onEnd, { capture: true, passive: false });
  window.addEventListener("touchcancel", cancel, opts);
  window.addEventListener("pointerdown", onPenDown, true);
  window.addEventListener("pointermove", onPenMove, opts);
  window.addEventListener("pointerup", onPenUp, true);
  window.addEventListener("scroll", cancel, opts);
  window.addEventListener("click", onClick, true);
  window.addEventListener("contextmenu", onNative, true);
  return () => {
    press.cancel();
    window.removeEventListener("touchstart", onStart, opts);
    window.removeEventListener("touchmove", onMove, opts);
    window.removeEventListener("touchend", onEnd, { capture: true });
    window.removeEventListener("touchcancel", cancel, opts);
    window.removeEventListener("pointerdown", onPenDown, true);
    window.removeEventListener("pointermove", onPenMove, opts);
    window.removeEventListener("pointerup", onPenUp, true);
    window.removeEventListener("scroll", cancel, opts);
    window.removeEventListener("click", onClick, true);
    window.removeEventListener("contextmenu", onNative, true);
  };
}
