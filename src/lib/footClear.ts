/** Where the bottom edge of something `height` tall sits: as near `limit` as it can be without lying over any of `taken`; where that leaves no room, at the top, never out of sight. */
export function footClear(limit: number, height: number, taken: { top: number; bottom: number }[], gap = 8): number {
  let y = limit - gap;
  // Lowest first: each one in the way puts it above that one, which may run into the next.
  for (const t of [...taken].sort((a, b) => b.top - a.top)) if (t.bottom > y - height && t.top < y) y = t.top - gap;
  return Math.max(y, height + gap);
}
