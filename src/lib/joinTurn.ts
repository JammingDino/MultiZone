// A window that opened (or reloaded) part-way through a turn missed the step's start event, so it has no
// live state for it. These say when to join the turn anyway, so the live status line shows for that step.

/** Events that mean a step is under way: one arriving with no live state joins the turn. */
const JOINS_STEP = new Set(["token", "thinking_token", "tool_call_start", "tool_call_args_delta", "tool_call_executing", "tool_call_result"]);

export const joinsStep = (eventType: string): boolean => JOINS_STEP.has(eventType);

/** A turn-state answer joins a running turn, unless this window saw the turn end after asking (the answer is stale). */
export const joinsFromTurnState = (running: boolean, live: boolean, endedAt: number | undefined, askedAt: number): boolean =>
  running && !live && (endedAt ?? 0) < askedAt;

/** After a lost link: did this lane's turn end meanwhile? `answered`: its last saved words are a whole answer, which may be the one to an
 * earlier question, so one the computer says still runs goes on. */
export const endedInGap = (st: { running: boolean; lanes?: string[] }, zone: string, answered: boolean): boolean =>
  !st.running || (answered && !st.lanes?.includes(zone));

/** What the computer knows of a lane's running turn (`partial::Timing`). */
export interface Timing { zoneId: string | null; ageMs: number; waitMs: number; idleMs: number; chars: number }

interface Totals {
  startedAt: number; firstTokenAt: number | null;
  contentChars: number; reasoningChars: number; toolCallChars: number;
  toolMs: number; approvalMs: number; prefillMs: number;
  toolStartedAt: number | null; approvalStartedAt: number | null; prefillStartedAt: number | null;
  /** Set once from the computer's clock: this window did not see all of the turn. */
  seeded?: boolean;
}

/** The turn's totals as the computer has them: a window that joined part-way saw only the end of them. */
export function seededTurn<T extends Totals>(turn: T, t: Timing, now: number): T {
  // What is in flight here is counted by its own start, so not twice.
  const since = (at: number | null) => (at === null ? 0 : now - at);
  const inFlight = since(turn.toolStartedAt) + since(turn.approvalStartedAt) + since(turn.prefillStartedAt);
  const firstTokenAt = now - t.ageMs;
  return {
    ...turn, seeded: true, firstTokenAt, startedAt: firstTokenAt - t.waitMs,
    contentChars: t.chars, reasoningChars: 0, toolCallChars: 0,
    toolMs: 0, approvalMs: 0, prefillMs: Math.max(0, t.idleMs - inFlight),
  };
}

/** Turns by chat (or by zone) with `ms` left out of their clocks: the computer slept, and nothing was written or waited for. */
export const sleptThrough = <T extends object>(turns: Record<string, T>, ms: number): Record<string, T> =>
  Object.fromEntries(Object.entries(turns).map(([id, t]) => [id, Object.fromEntries(Object.entries(t).map(([k, v]) => [k, k.endsWith("At") && typeof v === "number" ? v + ms : v])) as T]));
