import type { Checkpoint, Message } from "./types.ts";
import { byId } from "./byId.ts";

/**
 * What a rewind to this message would undo, by the backend's own rule (`checkpoints::since_message`): a change counts from
 * the message it hangs on, else (one applied from the review queue, or of a turn cut off) from when it was made.
 */
export function changesAfter(checkpoints: Checkpoint[] | undefined, messages: Message[] | undefined, messageId: string): Checkpoint[] {
  const pivot = byId(messages, messageId);
  if (!checkpoints || !pivot) return [];
  // Marks and per-restore undos are bookkeeping, not changes of their own.
  return checkpoints.filter((c) => c.label !== "rewind" && c.label !== "revert" && (byId(messages, c.messageId)?.createdAt ?? c.place ?? c.createdAt) > pivot.createdAt);
}
