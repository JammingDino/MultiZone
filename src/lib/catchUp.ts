/**
 * An answer joined part-way (a chat opened, a page reloaded or a phone unlocked while it is written) or with a piece lost to a
 * dropped link. Each piece of text says where it begins, so a gap is seen, not glued shut: what comes after it waits until the
 * computer has said the whole of it (`TurnState.writing`). Pure, so `scripts/catch-up.test.mjs` imports it directly.
 */
type Side = "content" | "reasoning";
export interface Ahead { side: Side; at: number; delta: string }
export interface Live { messageId: string; content: string; reasoning: string; ahead?: Ahead[] }
export interface Writing { zoneId: string | null; messageId: string; content: string; reasoning: string }

/** `live` with one more piece. `at` is missing from a computer on an older version: joined on, as it was. */
export function withPiece<T extends Live>(live: T, side: Side, delta: string, at?: number): T {
  const had = live[side];
  if (at === undefined || (!live.ahead && at <= had.length)) return { ...live, [side]: had + delta.slice(at === undefined ? 0 : had.length - at) };
  const ahead = [...(live.ahead ?? [])], last = ahead.at(-1);
  if (last?.side === side && last.at + last.delta.length === at) ahead[ahead.length - 1] = { ...last, delta: last.delta + delta };
  else ahead.push({ side, at, delta });
  return { ...live, ahead };
}

/** `live` with what the computer says is written, then what came since. The same object when it has all of it already. */
export function caughtUp<T extends Live>(live: T, w: Writing): T {
  const same = live.messageId === w.messageId;
  // A step begun here since the computer was asked: what it says is about the one before.
  if (!same && !live.ahead && !live.messageId.startsWith("joined:")) return live;
  if (same && !live.ahead && live.content.length >= w.content.length && live.reasoning.length >= w.reasoning.length) return live;
  const longer = (side: Side) => (same && live[side].length > w[side].length ? live[side] : w[side]);
  let next: T = { ...live, messageId: w.messageId, content: longer("content"), reasoning: longer("reasoning"), ahead: undefined };
  for (const p of live.ahead ?? []) next = withPiece(next, p.side, p.delta, p.at);
  return next;
}
