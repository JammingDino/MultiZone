import type { ContentPart, InputPart } from "@/lib/types";

/**
 * Turns the app sends on the user's behalf.
 *
 * Approving a plan starts the run by sending "Approved — carry out the plan."
 * as an ordinary user turn, which then appears in the transcript as a message
 * the user typed. They didn't: they pressed a button, and reading the chat back
 * afterwards shows words in their mouth they never said.
 *
 * The model still needs the sentence, so it is sent as a `hidden_text` part —
 * already the app's mechanism for "context the model gets, the transcript
 * doesn't" — behind a marker the thread recognises and draws as a system line
 * instead of a message bubble.
 */

const PREFIX = "[MultiZone] ";

/** Wrap `text` as a turn the app sent, not one the user typed. */
export function systemTurnParts(text: string): InputPart[] {
  return [{ type: "hidden_text", text: PREFIX + text }];
}

/**
 * The system line this message should render as, or null if it is a real user
 * turn. A message qualifies only when the marker is *all* it carries — anything
 * the user typed or attached alongside it makes it their message again.
 */
export function systemTurnNotice(parts: ContentPart[]): string | null {
  if (parts.length !== 1) return null;
  const only = parts[0];
  if (only.type !== "hidden_text" || !only.text.startsWith(PREFIX)) return null;
  return only.text.slice(PREFIX.length);
}

/** The line for a prompt a goal sent its lead (goals.rs words them), or null: read back as yours, they say things you never typed. */
export function goalTurnNotice(parts: ContentPart[]): string | null {
  const note = parts[0]?.type === "hidden_text" ? parts[0].text : "";
  if (note.startsWith("This message was sent by the check-in clock of the goal ")) return "Goal check-in";
  if (!note.startsWith("This message was sent by the goal ")) return null;
  return note.includes("\nThe results:\n") ? "The lead checks the results" : "The lead plans the goal";
}

/** The provider's raw reply inside what a goal sends a worker whose turn failed (goals.rs words it), or null. */
export function goalRetryError(parts: ContentPart[]): string | null {
  const only = parts.length === 1 && parts[0].type === "text" ? parts[0].text : "";
  return /^Your turn failed \(([\s\S]*)\)(?: before you committed anything\. Do the item and commit it\.|\. Finish the item and commit it\.|\. Do the item again and reply with the result and its sources\.)$/.exec(only)?.[1] ?? null;
}

/** What the plan-approval turn tells the model to do. */
export const PLAN_APPROVED = "Approved — carry out the plan.";

/** What "Continue" on a plan a turn left unfinished tells the model. */
export const PLAN_CONTINUE = "Continue the plan from where it stopped.";
