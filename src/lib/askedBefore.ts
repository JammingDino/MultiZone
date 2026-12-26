import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";

/**
 * Which questions wait, for a window that heard no event of it: one asked before it loaded or while it was cut off is put
 * in, one answered in that gap goes. What was asked or answered here during the read stands. `chats`: only theirs.
 */
export async function readAskedBefore(chats?: string[]): Promise<boolean> {
  const ids = (all: { id: string }[][]) => new Set(all.flat().map((q) => q.id));
  const was = ids(Object.values(useApp.getState().questionsByChat));
  const list = await api.pendingQuestions().catch(() => null);
  if (!list) return false;
  const cur = useApp.getState().questionsByChat, next = { ...cur }, here = ids(Object.values(cur)), waits = ids([list]);
  for (const id of new Set([...Object.keys(cur), ...list.map((q) => q.chatId)])) {
    if (chats && !chats.includes(id)) continue;
    const had = cur[id] ?? [], kept = had.filter((q) => waits.has(q.id) || !was.has(q.id));
    const add = list.filter((q) => q.chatId === id && !here.has(q.id) && !was.has(q.id));
    if (add.length || kept.length < had.length) next[id] = [...kept, ...add];
  }
  if (Object.keys(next).some((id) => next[id] !== cur[id])) useApp.setState({ questionsByChat: next });
  return true;
}
