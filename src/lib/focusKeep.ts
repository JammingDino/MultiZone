import { FOCUSABLE, lastPress } from "./keyboard.ts";

/**
 * A press on a key can take away the control it was made on: a row is archived, a card put away, a button is off while it
 * works. The browser then drops the focus on the page itself, and Tab starts again from the top. This puts it back, in
 * one place for the whole app: on what took the control's place, else on its neighbour, else on what opened the menu or
 * dialog it was in. A component that knows better focuses that itself, and this then does nothing.
 */
export type Spot<T> = {
  el: T;
  /** The pane, dialog or menu it was in, and what could be focused there, in order. */
  box: T;
  stops: T[];
  /** `el`'s ancestors, nearest first, up to the page. */
  up: T[];
};

type Page<T> = {
  /** Still in the page (it may be hidden or off). */
  here: (el: T) => boolean;
  /** Can take the focus now. */
  usable: (el: T) => boolean;
  /** What can be focused inside, in order. */
  inside: (el: T) => T[];
};

/** Where the focus goes from `trail` (the latest spot last), or null when nothing near is left. */
export function nextFocus<T>(trail: Spot<T>[], { here, usable, inside }: Page<T>): T | null {
  for (const { el, stops, up } of [...trail].reverse()) {
    if (usable(el)) return el;
    const depth = up.findIndex(here);
    if (depth === -1) continue;
    const near = inside(up[depth]);
    // Close by, something new has taken its place: "Delete" turned into "Delete? Yes, No".
    const fresh = depth < 3 && !here(el) && near.find((x) => !stops.includes(x));
    if (fresh) return fresh;
    const at = stops.indexOf(el), after = stops.slice(at + 1).filter(usable), before = stops.slice(0, at).filter(usable).reverse();
    const next = [after, before].map((l) => l.find((x) => near.includes(x))).find(Boolean) ?? after[0] ?? before[0] ?? near[0];
    if (next) return next;
  }
  return null;
}

const BOX = '[role="dialog"], [data-mz-popover], [data-trellis-part="surface"], [data-trellis-part="panel"]';
/** Presses that can take their own control away: not letters, arrows or Tab. */
const ACTS = new Set(["Enter", " ", "Delete", "Backspace", "Escape", "ContextMenu", "F10"]);

const usable = (el: HTMLElement) =>
  el.isConnected && el.tabIndex >= 0 && !(el as HTMLButtonElement).disabled && el.getClientRects().length > 0 && el.checkVisibility?.({ visibilityProperty: true }) !== false;
const page: Page<HTMLElement> = {
  here: (el) => el.isConnected && el !== document.body && el.getClientRects().length > 0,
  usable,
  inside: (el) => [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(usable),
};

export function keepFocus() {
  let trail: Spot<HTMLElement>[] = [];
  let timer = 0;
  addEventListener("pointerdown", () => { lastPress.key = false; trail = []; clearTimeout(timer); }, true);
  addEventListener("keydown", (e) => {
    lastPress.key = true;
    clearTimeout(timer);
    const el = e.target as HTMLElement;
    if (!(ACTS.has(e.key) || e.ctrlKey || e.metaKey) || !el.closest || el === document.body || el.isContentEditable) return;
    const box = el.closest<HTMLElement>(BOX) ?? document.body, up: HTMLElement[] = [];
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) up.push(p);
    const was = trail.findIndex((s) => s.box === box);
    trail = [...(was === -1 ? trail : trail.slice(0, was)), { el, box, up, stops: [...box.querySelectorAll<HTMLElement>(FOCUSABLE)] }].slice(-4);
    // What the press does may wait for an answer from the app, so it is looked at a few times.
    const waits = [150, 350, 700, 1500];
    let twice = false;
    const look = () => {
      const lost = !document.activeElement || document.activeElement === document.body;
      // Only just gone: what took it away may be about to say where it goes (focusBack).
      if (lost && !twice) { twice = true; timer = window.setTimeout(look, 130); return; }
      // A box that let go of the focus by itself (Escape in a search) is left alone.
      if (lost && usable(el) && waits.length === 3) return;
      // Off while it works: it is likely back on in a moment, and then it is the place to be.
      if (lost && !(waits.length && (el as HTMLButtonElement).disabled && el.isConnected)) {
        const to = nextFocus(trail, page);
        // By touch, a text box would bring up the on-screen keyboard.
        if (to && !(to.matches("input, textarea") && matchMedia("(pointer: coarse)").matches)) return to.focus({ preventScroll: el.isConnected });
      }
      if (waits.length) timer = window.setTimeout(look, waits.shift());
    };
    timer = window.setTimeout(look, waits.shift());
  }, true);
}
