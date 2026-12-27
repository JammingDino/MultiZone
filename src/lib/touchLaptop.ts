/**
 * A finger or pen on a computer that also has a mouse (T391). Such a laptop says `pointer: fine` and `hover: hover`, so none of
 * the phone's rules apply to it. Two things are done here for the whole app, both on the click and only to what was tapped (a
 * mark on <html> would restyle the page):
 *  - What shows only under the pointer: a tap leaves nothing hovered (or, before the mouse has moved at all, the button it
 *    pressed). The rows round it are marked `data-near` and look hovered, as on a phone; the control itself is marked
 *    `data-tapped` and does not. Both hang on Tailwind's own `hover:` (styles.css).
 *  - A tap that misses a small button by a little presses it, as if it were 44 px. Not when it may have meant something else:
 *    on words, to let go of selected ones, to put a menu away, or with a second button about as near. What can't be
 *    taken back (`DIRECT`) needs a hit on the button itself.
 */
const HOLDER = ':is(.group, [class*="group/"], .msg-row, .nb-entry, .mz-chrome):not(button, a)';
const CONTROL = "button, a, summary, label, [role=button], .cursor-pointer";
const SMALL = 'button, summary, [role=button], input:is([type="checkbox"], [type="radio"])';
/** What answers a tap itself: a field, a drawing, a page, a handle, and the backdrop whose tap puts a menu or dialog away. */
const OWN = `${CONTROL}, input, textarea, select, canvas, iframe, [contenteditable], [role=separator], [role=slider], .nb-grip, .mz-chrome-edge`, BACKDROP = ".fixed.inset-0", MENU = "[role=menu], [data-mz-popover], .trellis-menu";
/** Said by a button that decides, sends or takes away: a near miss never presses it. */
const DIRECT = /\b(approve|allow|deny|yes|send|run|start|stop|cancel|merge|delete|remove|discard|reset|wipe|revoke|clear|replace|restore|undo|publish|install|unlock|sign out|take over)\b/i;
const nameOf = (el: Element) => `${el.getAttribute("aria-label") ?? ""} ${el.getAttribute("title") ?? ""} ${el.textContent ?? ""}`;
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

/** Whether (x, y) is on words of `at`'s own. */
function onWords(at: Element, x: number, y: number): boolean {
  const range = document.createRange();
  return [...at.childNodes].some((t) => {
    if (t.nodeType !== 3) return false;
    range.selectNodeContents(t);
    return [...range.getClientRects()].some((b) => x >= b.left && x <= b.right && y >= b.top && y <= b.bottom);
  });
}

/** The small button beside a press that landed on nothing. */
function missed(at: Element, x: number, y: number): Element | null {
  if (at.closest(OWN) || at.matches(BACKDROP) || (document.querySelector(MENU) && !at.closest(MENU)) || getSelection()?.isCollapsed === false || onWords(at, x, y)) return null;
  const found = new Map<Element, number>();
  for (const r of [7, 14]) for (let i = 0; i < 8; i++) {
    const el = document.elementFromPoint(x + r * Math.cos(i * Math.PI / 4), y + r * Math.sin(i * Math.PI / 4))?.closest(SMALL);
    if (!el || found.has(el) || el.matches(":disabled")) continue;
    const far = reach(el.getBoundingClientRect(), x, y);
    if (far !== null && !unseen(el, rowOf(el))) found.set(el, far);
  }
  const [first, second] = [...found].sort((a, b) => a[1] - b[1]);
  return first && !(second && second[1] - first[1] < 4) && !DIRECT.test(nameOf(first[0])) ? first[0] : null;
}

export function touchLaptop() {
  const hovers = matchMedia("(hover: hover)");
  let near: Element[] = [], tapped: Element | null | undefined, blind = false, beside: Element | null = null;
  const clear = () => {
    removeEventListener("pointermove", mouse);
    near.forEach((el) => el.removeAttribute("data-near"));
    tapped?.removeAttribute("data-tapped");
    near = []; tapped = null;
  };
  // Not `pointerover`: what changes under a mouse lying still sends that too.
  const mouse = (e: PointerEvent) => { if (e.pointerType === "mouse") clear(); };
  addEventListener("pointerdown", (e) => {
    blind = false; beside = null;
    if (e.pointerType === "mouse") return clear();
    // A press on a button nobody can see yet only shows it: it may be the one that removes the row.
    const button = (e.target as Element).closest(CONTROL), row = rowOf(button);
    blind = hovers.matches && !!row && unseen(button, row);
    // Looked for now: by the click another button may have come up there, and its place is moved into what the browser took it for.
    // By place, not `target`: the browser may take the press for a button near it and then send the click to what holds both.
    const under = hovers.matches && e.pointerType === "touch" && e.isTrusted ? document.elementFromPoint(e.clientX, e.clientY) : null;
    beside = under && missed(under, e.clientX, e.clientY);
  }, true);
  // On the click, not the press: a button shown under the finger would take the tap meant for the row.
  addEventListener("click", (e) => {
    const { pointerType } = e as PointerEvent;
    if (!hovers.matches || (pointerType !== "touch" && pointerType !== "pen")) return;
    const at = e.target as Element, meant = e.isTrusted && beside?.isConnected && !at.closest(OWN) ? beside : null;
    if (blind || meant) { e.preventDefault(); e.stopPropagation(); }
    blind = false; beside = null;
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
