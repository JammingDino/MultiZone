/**
 * Which waiting approvals the top bar still has to show.
 *
 * A chat on screen draws its own approval, with its own Approve and Deny, and the bar repeating it was a second copy of the same question.
 * The bar keeps what the user could not otherwise reach: it drops an approval only when its in-chat card is on the page, seen and not covered.
 * Whatever can't be told counts as unreachable, so it stays in the bar.
 */

/** The data attribute a chat's own approval card carries: the approval's key (`chatId`, or `chatId::zoneId`).
 *  A board's "N need you" carries those of all its waiting cards, one a line: it takes you to each; an ask on its needs-you widget, its own. */
export const APPROVAL_ATTR = "data-approval-key";

/** The chats whose approvals the bar shows now: another chat says "waiting in …" itself only for the rest. */
let inBar: readonly string[] = [];
const watching = new Set<() => void>();
export const chatsInBar = () => inBar;
export function setChatsInBar(chats: string[]) {
  if (chats.join() === inBar.join()) return;
  inBar = chats;
  for (const f of watching) f();
}
export const onChatsInBar = (f: () => void) => { watching.add(f); return () => void watching.delete(f); };

/** The queue minus the approvals whose in-chat card is reachable right now. */
export function queueForBar<T extends { key: string }>(queue: T[], reachable: ReadonlySet<string>): T[] {
  return queue.filter((i) => !reachable.has(i.key));
}

/** What the bar shows once a moment has passed: `then`, what waited at its start, and what it shows already (`shown`) that still
 *  waits (`now`). One gone for less than a moment stays: the bar blinked. */
export const dueNow = (then: string[], shown: string[], now: string[]): string[] => [...new Set([...then, ...shown.filter((k) => now.includes(k))])];

/** Whether `el` is on the page, seen, and the thing a click at its middle and near two corners would land on. */
export function reachable(el: Element, doc: Document = document): boolean {
  const view = doc.defaultView;
  if (!view || !el.isConnected) return false;
  if ((el as Element & { checkVisibility?: (o: object) => boolean }).checkVisibility?.({ visibilityProperty: true, opacityProperty: true }) === false) return false;
  const r = el.getBoundingClientRect();
  if (r.width < 40 || r.height < 20) return false;
  const x0 = Math.max(r.left, 0), x1 = Math.min(r.right, view.innerWidth);
  const y0 = Math.max(r.top, 0), y1 = Math.min(r.bottom, view.innerHeight);
  // Mostly off the screen counts as not there: the buttons would be out of reach.
  if (x1 - x0 < r.width * 0.9 || y1 - y0 < r.height * 0.9) return false;
  const c = Math.max(8, Math.min(24, r.height * 0.16)); // inside a round end, however big it is drawn
  const probes: [number, number][] = [[(x0 + x1) / 2, (y0 + y1) / 2], [x0 + c, y0 + c], [x1 - c, y1 - c]];
  const parts = [...el.querySelectorAll("button")];
  // On a board only its words and buttons take a press (the rest drags the board): each of those has to be reachable.
  if (parts.length && view.getComputedStyle(el).pointerEvents === "none") return parts.every((p) => reachable(p, doc));
  return probes.every(([x, y]) => { const hit = doc.elementFromPoint(x, y); return !!hit && el.contains(hit); });
}

/** Whether the top of `el` can be seen: the rest may be off the screen, or behind the bar's own push. */
export function glimpsed(el: Element, doc: Document = document): boolean {
  const r = el.getBoundingClientRect();
  if (r.width < 40 || r.height < 20) return false;
  const hit = doc.elementFromPoint(r.left + r.width / 2, r.top + 8);
  return !!hit && el.contains(hit);
}

/**
 * The approvals the bar leaves to their cards. `before`: the ones glimpsed at the last look, which this brings up to date.
 * A card that has just come into sight counts for one look even when it isn't all there: the bar may be what pushes it off a small
 * screen, and would then never go. Without the bar, the next look says how it really is.
 */
export function approvalsHere(before: Set<string>, doc: Document = document): Set<string> {
  const here = reachableApprovals(doc), seen = reachableApprovals(doc, glimpsed);
  for (const k of seen) if (!before.has(k)) here.add(k);
  before.clear();
  for (const k of [...seen, ...here]) before.add(k);
  return here;
}

/** Keys of the approvals whose chat card is reachable now. */
export function reachableApprovals(doc: Document = document, test = reachable): Set<string> {
  const out = new Set<string>();
  for (const el of doc.querySelectorAll(`[${APPROVAL_ATTR}]`)) {
    const keys = el.getAttribute(APPROVAL_ATTR);
    if (keys && test(el, doc)) for (const k of keys.split("\n")) out.add(k);
  }
  return out;
}
