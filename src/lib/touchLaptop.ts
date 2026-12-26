/**
 * A finger or pen on a computer that also has a mouse (T391). Such a laptop says `pointer: fine` and `hover: hover`, so none of
 * the phone's rules apply to it. Two things are done here for the whole app, both on the click and only to what was tapped (a
 * mark on <html> would restyle the page):
 *  - What shows only under the pointer: a tap leaves nothing hovered (or, before the mouse has moved at all, the button it
 *    pressed). The rows round it are marked `data-near` and look hovered, as on a phone; the control itself is marked
 *    `data-tapped` and does not. Both hang on Tailwind's own `hover:` (styles.css).
 *  - A tap that misses a small button by a little presses it, as if it were 44 px.
 */
const HOLDER = ':is(.group, [class*="group/"], .msg-row, .mz-chrome):not(button, a)';
const CONTROL = "button, a, summary, label, [role=button], .cursor-pointer";
const SMALL = 'button, summary, [role=button], input:is([type="checkbox"], [type="radio"])';
/** What answers a tap itself: a field, a drawing, a page, and the backdrop whose tap puts a menu or dialog away. */
const OWN = `${CONTROL}, input, textarea, select, canvas, iframe, [contenteditable="true"], .mz-chrome-edge`, BACKDROP = ".fixed.inset-0";
export const REACH = 44;

type Box = { left: number; top: number; right: number; bottom: number };

/** How far (x, y) is from `b`, or null when it is not within the 44 px square round it. */
export function reach(b: Box, x: number, y: number): number | null {
  const dx = Math.max(b.left - x, 0, x - b.right), dy = Math.max(b.top - y, 0, y - b.bottom);
  return dx > Math.max(0, (REACH - (b.right - b.left)) / 2) || dy > Math.max(0, (REACH - (b.bottom - b.top)) / 2) ? null : Math.hypot(dx, dy);
}

/** Whether `el` is there but can't be seen, up to `row`. */
function unseen(el: Element | null, row: Element | null): boolean {
  for (; el && el !== row; el = el.parentElement) if (Number(getComputedStyle(el).opacity) < 0.1) return true;
  return false;
}
const rowOf = (el: Element | null) => el?.parentElement?.closest(HOLDER) ?? null;

/** The small button nearest a tap that landed on nothing. */
function missed(at: Element, x: number, y: number): Element | null {
  if (at.closest(OWN) || at.matches(BACKDROP)) return null;
  let best: Element | null = null, least = Infinity;
  for (const r of [7, 14]) for (let i = 0; i < 8; i++) {
    const el = document.elementFromPoint(x + r * Math.cos(i * Math.PI / 4), y + r * Math.sin(i * Math.PI / 4))?.closest(SMALL);
    if (!el || el === best || el.matches(":disabled")) continue;
    const far = reach(el.getBoundingClientRect(), x, y);
    if (far !== null && far < least && !unseen(el, rowOf(el))) { best = el; least = far; }
  }
  return best;
}

export function touchLaptop() {
  const hovers = matchMedia("(hover: hover)");
  let near: Element[] = [], tapped: Element | null | undefined, blind = false, x = 0, y = 0;
  const clear = () => {
    removeEventListener("pointermove", mouse);
    near.forEach((el) => el.removeAttribute("data-near"));
    tapped?.removeAttribute("data-tapped");
    near = []; tapped = null;
  };
  // Not `pointerover`: what changes under a mouse lying still sends that too.
  const mouse = (e: PointerEvent) => { if (e.pointerType === "mouse") clear(); };
  addEventListener("pointerdown", (e) => {
    blind = false;
    if (e.pointerType === "mouse") return clear();
    ({ clientX: x, clientY: y } = e); // the click's own are moved into what the browser took it for
    // A press on a button nobody can see yet only shows it: it may be the one that removes the row.
    const button = (e.target as Element).closest(CONTROL), row = rowOf(button);
    blind = hovers.matches && !!row && unseen(button, row);
  }, true);
  // On the click, not the press: a button shown under the finger would take the tap meant for the row.
  addEventListener("click", (e) => {
    const { pointerType } = e as PointerEvent;
    if (!hovers.matches || (pointerType !== "touch" && pointerType !== "pen")) return;
    const at = e.target as Element, meant = pointerType === "touch" && !blind && e.isTrusted ? missed(at, x, y) : null;
    if (blind || meant) { e.preventDefault(); e.stopPropagation(); }
    blind = false;
    if (meant) { // comes back in here, on the button
      const b = meant.getBoundingClientRect();
      meant.dispatchEvent(new PointerEvent("click", { bubbles: true, cancelable: true, composed: true, view: window, detail: 1, pointerType, clientX: b.x + b.width / 2, clientY: b.y + b.height / 2 }));
      return;
    }
    clear();
    tapped = at.closest(CONTROL);
    tapped?.setAttribute("data-tapped", "");
    for (let el = at.closest(HOLDER); el; el = rowOf(el)) { el.setAttribute("data-near", ""); near.push(el); }
    addEventListener("pointermove", mouse, { passive: true });
  }, true);
}
