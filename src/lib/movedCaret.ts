/** Where the cursor goes when the text under it changes: kept before the first difference, moved along after the last. */
export function movedCaret(was: string, now: string, at: number): number {
  let same = 0;
  while (same < at && same < now.length && was[same] === now[same]) same++;
  return same === at ? at : Math.min(now.length, Math.max(same, at + now.length - was.length));
}
