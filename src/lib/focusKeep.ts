import { drawn, FOCUSABLE, lastPress, tabbable, tabbables } from "./keyboard.ts";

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
  /** `el`'s ancestors, nearest first, up to `box`. */
  up: T[];
};

type Page<T> = {
  /** Still in the page (it may be hidden or off). */
  here: (el: T) => boolean;
  /** Can take the focus now, in place of `from`. */
  usable: (el: T, from: T) => boolean;
  /** What can be focused inside, in order. */
  inside: (el: T, from: T) => T[];
};

/** Where the focus goes from `trail` (the latest spot last), or null when nothing near is left. */
export function nextFocus<T>(trail: Spot<T>[], { here, usable, inside }: Page<T>): T | null {
  for (const { el, stops, up } of [...trail].reverse()) {
    const can = (x: T) => usable(x, el);
    if (can(el)) return el;
    const depth = up.findIndex(here);
    if (depth === -1) continue;
    const near = inside(up[depth], el);
    // Close by, something new has taken its place: "Delete" turned into "Delete? Yes, No".
    const fresh = depth < 3 && !here(el) && near.find((x) => !stops.includes(x));
    if (fresh) return fresh;
    const at = stops.indexOf(el), after = stops.slice(at + 1).filter(can), before = stops.slice(0, at).filter(can).reverse();
    const next = [after, before].map((l) => l.find((x) => near.includes(x))).find(Boolean) ?? after[0] ?? before[0] ?? near[0];
    if (next) return next;
  }
  return null;
}

const BOX = '[role="dialog"], [data-mz-popover], [data-trellis-part="surface"], [data-trellis-part="panel"], [data-notice]';
/** The menus whose rows go by what pressed last (styles.css, `data-finger`). */
const MENUS = "[data-mz-popover], [data-board-menu], .trellis .trellis-menu";
/** Presses that can take their own control away: not letters, arrows or Tab. */
const ACTS = new Set(["Enter", " ", "Delete", "Backspace", "Escape", "ContextMenu", "F10"]);

/** A pane's tab with another in front of it. */
const BEHIND = '[data-trellis-part="tab"][aria-selected="false"]';

// The rows of a list gone through with the arrows are not Tab stops, and one takes over from another.
const usable = (el: HTMLElement, from = el) => el.isConnected && !el.matches(BEHIND) && (from.tabIndex < 0 ? drawn(el) : tabbable(el));
const page: Page<HTMLElement> = {
  here: (el) => el.isConnected && el !== document.body && el.getClientRects().length > 0,
  usable,
  inside: (el, from) => [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => usable(x, from)),
};

/** The pane in front, when what the focus was on is behind a tab the press opened: its composer, else its first control. */
function front() {
  const pane = document.querySelector('[data-trellis-part="panel"][data-focused]'), shown = document.getElementById(pane?.getAttribute("aria-owns") ?? "");
  const all = shown ? tabbables(shown) : [];
  return all.find((x) => x.matches("[data-composer]")) ?? all[0] ?? null;
}

export function keepFocus() {
  let trail: Spot<HTMLElement>[] = [];
  let timer = 0;
  addEventListener("pointerdown", (e) => {
    // A touch laptop's screen is not `pointer: coarse` (its trackpad is), so menus size their rows by what pressed last.
    // Never with one open: its rows would grow or shrink under the press, which then lands on another.
    if (!document.querySelector(MENUS)) document.documentElement.toggleAttribute("data-finger", e.pointerType !== "mouse");
    lastPress.key = false; lastPress.mouse = e.pointerType === "mouse"; trail = []; clearTimeout(timer); }, true);
  addEventListener("keydown", (e) => {
    lastPress.key = true;
    clearTimeout(timer);
    const el = e.target as HTMLElement;
    if (!(ACTS.has(e.key) || e.ctrlKey || e.metaKey) || !el.closest || el === document.body || el.isContentEditable) return;
    // Typing: the box stays, and looking through a long chat at every press would be felt.
    if (["Backspace", "Delete", " "].includes(e.key) && (el as HTMLInputElement).selectionStart != null) return;
    const box = el.closest<HTMLElement>(BOX) ?? document.body, up: HTMLElement[] = [];
    for (let p = el.parentElement; p && p !== document.body; p = p === box ? null : p.parentElement) up.push(p);
    const was = trail.findIndex((s) => s.box === box);
    trail = [...(was === -1 ? trail : trail.slice(0, was)), { el, box, up, stops: [...box.querySelectorAll<HTMLElement>(FOCUSABLE)] }].slice(-4);
    // What the press does may wait for an answer from the app, so it is looked at a few times.
    const waits = [150, 350, 700, 1500];
    let twice = false;
    const look = () => {
      // A dialog gives the focus back to the tab it was opened from: when another is in front by then, that one has it.
      const at = document.activeElement, behind = !!at?.matches(BEHIND);
      const lost = !at || at === document.body || behind;
      // Only just gone: what took it away may be about to say where it goes (focusBack).
      if (lost && !twice) { twice = true; timer = window.setTimeout(look, 130); return; }
      // A box that let go of the focus by itself (Escape in a search) is left alone.
      if (lost && usable(el) && waits.length === 3) return;
      // Off while it works: it is likely back on in a moment, and then it is the place to be.
      if (lost && !(waits.length && (el as HTMLButtonElement).disabled && el.isConnected)) {
        // What was pressed in a pane may have put another tab over it: not back to before that, but on to the new one.
        const over = trail.map(({ box: b }) => b.matches('[data-trellis-part="surface"]') && (!b.isConnected || b.hasAttribute("data-behind"))).lastIndexOf(true);
        const to = (behind ? null : nextFocus(trail.slice(over + 1), page)) ?? front();
        // By touch, a text box would bring up the on-screen keyboard.
        if (to && !(to.matches("input, textarea") && matchMedia("(pointer: coarse)").matches)) return to.focus({ preventScroll: el.isConnected });
      }
      if (waits.length) timer = window.setTimeout(look, waits.shift());
    };
    timer = window.setTimeout(look, waits.shift());
  }, true);
}
