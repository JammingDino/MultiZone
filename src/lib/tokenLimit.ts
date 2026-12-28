import { byId } from "./byId.ts";
import type { Chat } from "./types.ts";

/** The chat whose limit a chat runs under, as `session_root` in the backend has it: a sub-agent's is the one it works for. */
export function limitChat(chats: Chat[], id: string): Chat | undefined {
  let c = byId(chats, id);
  for (let n = 0; c?.parentChatId && c.initiatedByZoneId && n < 64; n++) c = byId(chats, c.parentChatId) ?? c;
  return c;
}

/** A chat's token limit and whose it is, as `limit_in` in the backend has it: the chat's own, else its project's,
 *  else the app's. 0 is no limit. */
export function tokenLimit(own: number | null | undefined, project: number | null | undefined, app: number) {
  const from: "chat" | "project" | "app" = own != null ? "chat" : project != null ? "project" : "app";
  return { cap: own ?? project ?? app, from };
}
