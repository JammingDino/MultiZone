type Stored = { id: string; lastChoice: number | null; attempts: number };

/** The answers on screen after a re-read of the store. `seen`: how often each had been answered at the last read. */
export function mergeAnswers(cur: Record<string, number>, questions: Stored[], seen: ReadonlyMap<string, number>, cleared: ReadonlySet<string>) {
  const next = { ...cur };
  for (const q of questions) {
    if (q.lastChoice === null) continue;
    // Answered again since (another tab): that wins. Otherwise only fill a gap, so a slow read flickers nothing back.
    const again = q.attempts > (seen.get(q.id) ?? Infinity);
    if (again || (next[q.id] === undefined && !cleared.has(q.id))) next[q.id] = q.lastChoice;
  }
  return next;
}
