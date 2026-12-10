/** The model to start on (null when nothing listed chats, so the model step shows): the preset's suggestion if the server lists it, else the first that chats (not an embedder, a speech or an image model). */
export function pickModel(list: string[], suggested?: string): string | null {
  if (suggested && list.includes(suggested)) return suggested;
  return list.find((m) => !/embed|rerank|whisper|tts|moderation|dall|image|speech/i.test(m)) ?? null;
}
