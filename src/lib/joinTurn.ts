// A window that opened (or reloaded) part-way through a turn missed the step's start event, so it has no
// live state for it. These say when to join the turn anyway, so the live status line shows for that step.

/** Events that mean a step is under way: one arriving with no live state joins the turn. */
const JOINS_STEP = new Set(["token", "thinking_token", "tool_call_start", "tool_call_args_delta", "tool_call_executing", "tool_call_result"]);

export const joinsStep = (eventType: string): boolean => JOINS_STEP.has(eventType);

/** A turn-state answer joins a running turn, unless this window saw the turn end after asking (the answer is stale). */
export const joinsFromTurnState = (running: boolean, live: boolean, endedAt: number | undefined, askedAt: number): boolean =>
  running && !live && (endedAt ?? 0) < askedAt;
