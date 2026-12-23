/**
 * Tab through the panes in the order they are seen. Trellis draws every pane and every tab's contents side by side in one
 * layer, in the order they were first opened: Tab went from a chat's own tab to the Files pane, on through that, and only
 * then into the chat. Here it goes along the panes as F6 does, and in each from its tabs into what they show (T264).
 */

/** All a browser stops at. shortcut: not a scrolling box with nothing in it to stop at; add it if a pane has one without a tabindex. */
const STOPS = "button:not(:disabled), [href], input:not(:disabled):not([type='hidden']), select:not(:disabled), textarea:not(:disabled), [tabindex], iframe, summary, audio[controls], video[controls], [contenteditable='true']";

const stops = (el: HTMLElement) => el.tabIndex >= 0 && el.getClientRects().length > 0 && el.checkVisibility?.({ visibilityProperty: true }) !== false;

/** The next place `box` stops at, from `from` on (from its edge without one). Looks no further than it must: a long chat has thousands. */
function stopIn(box: HTMLElement, back: boolean, from?: Element | null): HTMLElement | undefined {
  const all = [...box.querySelectorAll<HTMLElement>(STOPS)];
  if (back) all.reverse();
  const side = back ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
  return all.find((el) => (!from || (el !== from && !!(from.compareDocumentPosition(el) & side) && !el.contains(from))) && stops(el));
}

/** Where Tab goes when the browser's own next stop is not the one that comes next on screen; null leaves it to the browser. `boxes` are the panes' parts in the order seen, all in `layer`. */
export function nextInPanes(at: Element, back: boolean, layer: HTMLElement, boxes: HTMLElement[]): HTMLElement | null {
  const step = back ? -1 : 1;
  let i = boxes.findIndex((b) => b.contains(at));
  if (i === -1) {
    if (layer.contains(at)) return null;
    // From the bar above or what follows the panes: only when nothing else out there comes first.
    const side = back ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
    if (at !== document.body && !(at.compareDocumentPosition(layer) & side)) return null;
    if (at === document.body || outside(layer, back, at, layer)) return null;
    i = back ? boxes.length : -1;
  } else if (stopIn(boxes[i], back, at)) return null;
  for (i += step; boxes[i]; i += step) {
    const el = stopIn(boxes[i], back);
    if (el) return el;
  }
  return outside(layer, back, layer) ?? null;
}

/** The next stop outside the panes after `from`, before `until`. */
function outside(layer: HTMLElement, back: boolean, from: Element, until?: Element): HTMLElement | undefined {
  const all = [...document.querySelectorAll<HTMLElement>(STOPS)].filter((el) => !layer.contains(el));
  if (back) all.reverse();
  const side = back ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
  return all.find((el) => el !== from && !!(from.compareDocumentPosition(el) & side) && (!until || !!(el.compareDocumentPosition(until) & side)) && stops(el));
}
