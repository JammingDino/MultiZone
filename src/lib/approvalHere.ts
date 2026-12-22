/**
 * Which waiting approvals the top bar still has to show.
 *
 * A chat on screen draws its own approval, with its own Approve and Deny, and the bar repeating it was a second copy of the same question.
 * The bar keeps what the user could not otherwise reach: it drops an approval only when its in-chat card is on the page, seen and not covered.
 * Whatever can't be told counts as unreachable, so it stays in the bar.
 */

/** The data attribute a chat's own approval card carries: the approval's key (`chatId`, or `chatId::zoneId`).
 *  A board's "N need you" carries those of all its waiting cards, one a line: it takes you to each. */
export const APPROVAL_ATTR = "data-approval-key";

/** The queue minus the approvals whose in-chat card is reachable right now. */
export function queueForBar<T extends { key: string }>(queue: T[], reachable: ReadonlySet<string>): T[] {
  return queue.filter((i) => !reachable.has(i.key));
}

/** Whether `el` is on the page, seen, and the thing a click at its middle and near two corners would land on. */
function reachable(el: Element, doc: Document): boolean {
  const view = doc.defaultView;
  if (!view || !el.isConnected) return false;
  if ((el as Element & { checkVisibility?: (o: object) => boolean }).checkVisibility?.({ visibilityProperty: true, opacityProperty: true }) === false) return false;
  const r = el.getBoundingClientRect();
  if (r.width < 40 || r.height < 20) return false;
  const x0 = Math.max(r.left, 0), x1 = Math.min(r.right, view.innerWidth);
  const y0 = Math.max(r.top, 0), y1 = Math.min(r.bottom, view.innerHeight);
  // Mostly off the screen counts as not there: the buttons would be out of reach.
  if (x1 - x0 < r.width * 0.9 || y1 - y0 < r.height * 0.9) return false;
  const probes: [number, number][] = [[(x0 + x1) / 2, (y0 + y1) / 2], [x0 + 8, y0 + 8], [x1 - 8, y1 - 8]];
  return probes.every(([x, y]) => { const hit = doc.elementFromPoint(x, y); return !!hit && el.contains(hit); });
}

/** Keys of the approvals whose chat card is reachable now. */
export function reachableApprovals(doc: Document = document): Set<string> {
  const out = new Set<string>();
  for (const el of doc.querySelectorAll(`[${APPROVAL_ATTR}]`)) {
    const keys = el.getAttribute(APPROVAL_ATTR);
    if (keys && reachable(el, doc)) for (const k of keys.split("\n")) out.add(k);
  }
  return out;
}
