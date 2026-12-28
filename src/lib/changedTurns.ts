import type { Checkpoint, TurnChangeSet } from "./types.ts";

/** The turns of an answer (its messages) that changed files, oldest first. */
export function changedTurns(messageIds: string[], checkpoints: Checkpoint[] = [], changeSets: TurnChangeSet[] = []) {
  const here = (t: { messageId: string | null }) => t.messageId !== null && messageIds.includes(t.messageId);
  // A rewind mark hangs on a message too, for the way forward: it is no turn.
  const cps = checkpoints.filter((c) => c.label !== "rewind" && here(c));
  const sets = changeSets.filter(here);
  const turns = new Set([...cps, ...sets].sort((a, b) => a.createdAt - b.createdAt).map((t) => t.turnId));
  return [...turns].map((turnId) => ({
    turnId,
    checkpoint: cps.find((c) => c.turnId === turnId),
    changeSet: sets.find((t) => t.turnId === turnId),
  }));
}
