/** Px at the right end the arrow takes while there are more items that way. */
export const ARROW = 20;

/**
 * Where a sideways strip of tabs rests so that nothing is cut at its left edge (T220): a half letter there reads as
 * a fault, beside the menu button most of all. It rests only where an item starts, and `pad` is the room to add
 * after the last item so that the far end is such a place too. An item the right edge would cut is hidden at rest (useStripSnap.ts).
 * `starts` are the scroll positions that put each item at the left edge, `max` the furthest the items alone scroll.
 */
export function stripPlace(items: { start: number; width: number }[], view: number, max: number, active: number): { scroll: number; pad: number } {
  if (max <= 0) return { scroll: 0, pad: 0 };
  const end = items.find((i) => i.start >= max - 0.5)?.start ?? max;
  const a = items[active];
  if (!a) return { scroll: 0, pad: end - max };
  // The item in front, near the middle, whole and clear of the arrow.
  const want = a.start - (view - a.width) / 2, room = active < items.length - 1 ? view - ARROW : view;
  const fit = items.map((i) => i.start).filter((s) => s <= end && s <= a.start && s >= a.start + a.width - room);
  const scroll = fit.length ? fit.reduce((best, s) => (Math.abs(s - want) < Math.abs(best - want) ? s : best)) : Math.min(a.start, end);
  return { scroll, pad: end - max };
}
