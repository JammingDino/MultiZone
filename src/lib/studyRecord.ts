/** A question's record before the sitting that starts now or is under way: an answer on screen isn't part of it. */
export function recordBefore(q: { attempts: number; wrong: number; lastChoice: number | null; answerIndex: number }, onScreen: boolean) {
  const now = onScreen && q.lastChoice !== null ? 1 : 0;
  return { attempts: q.attempts - now, wrong: q.wrong - (now && q.lastChoice !== q.answerIndex ? 1 : 0) };
}
