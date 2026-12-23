import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";

/** Questions chats asked before this window loaded, which arrive as no event: put with the ones asked since. `chats`: only theirs. */
export async function readAskedBefore(chats?: string[]): Promise<void> {
  const list = await api.pendingQuestions().catch(() => []);
  const cur = useApp.getState().questionsByChat, add: typeof cur = {};
  for (const q of list) if ((!chats || chats.includes(q.chatId)) && !cur[q.chatId]?.some((x) => x.id === q.id)) (add[q.chatId] ??= [...(cur[q.chatId] ?? [])]).push(q);
  if (Object.keys(add).length) useApp.setState({ questionsByChat: { ...cur, ...add } });
}
