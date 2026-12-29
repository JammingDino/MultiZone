/** Not a chat model by its name: an embedder, a reranker, speech, sound, pictures, video, a page reader, a translator, a safety filter, or one that only completes text. */
const NOT_CHAT = new RegExp(
  [
    /embed|rerank|colbert|minilm|(^|[/_-])(bge|gte|e5|clip)[-_]/,
    /whisper|tts|speech|transcri|translat|audio|voice|realtime|kokoro|parakeet|orpheus|lyria|(^|[/_-])(asr|live|sonic)([-_.]|$)/,
    /dall|image|imagine|diffusion|sdxl|\bflux|cogv|(^|[/_-])(sora|veo)([-_.]|$)|(^|[/_-])ocr([-_.]|$)/,
    /moderation|guard|content-safety/,
    /babbage|davinci|gpt-3\.5-turbo-instruct|deep-research|computer-use|gliner|(^|\/)(aqa$|parse-)|[-_:]base([-_:]|$)|:(\S*-)?text(-|$)/,
  ].map((r) => r.source).join("|"),
  "i",
);
export const chats = (model: string): boolean => !NOT_CHAT.test(model);

/** The model to start on (null when nothing listed chats, so the model step shows): the preset's suggestion if the server lists it (Google's list says "models/…"), else the first that chats. */
export function pickModel(list: string[], suggested?: string): string | null {
  return (suggested && list.find((m) => m === suggested || m === `models/${suggested}`)) || (list.find(chats) ?? null);
}

export interface Found { kind: "models" | "search"; name: string; url: string; models: string[]; needsKey: boolean }

/** What the look on this computer means for the first screen: servers to start on at once (with the models that chat), and those that need something first. */
export function sortFound(found: Found[]): { ready: Found[]; stuck: { name: string; url: string; why: "key" | "empty" | "notChat" }[] } {
  const servers = found.filter((f) => f.kind === "models").map((f) => ({ ...f, chat: f.models.filter(chats) }));
  return {
    ready: servers.filter((f) => !f.needsKey && f.chat.length).map(({ chat, ...f }) => ({ ...f, models: chat })),
    stuck: servers.filter((f) => f.needsKey || !f.chat.length).map((f) => ({ name: f.name, url: f.url, why: f.needsKey ? "key" : f.models.length ? "notChat" : "empty" })),
  };
}

export interface ModelRef { providerId: string; model: string }

/** "Qwen/qwen3-8b" and "qwen2.5:7b" are both "qwen": another maker's model makes the more telling comparison. */
const maker = (model: string) => /[a-z]+/.exec(model.split("/").pop()!.toLowerCase())?.[0] ?? model;

/**
 * The models to ask side by side: those picked before that still exist, topped up to two. The first is the one
 * a chat uses anyway (`usual`); the second is another provider's own default, else another maker's model, else any other.
 */
export function pickSeveral(
  kept: ModelRef[],
  usual: ModelRef | null,
  providers: { id: string; defaultModel: string | null; models?: string[] }[],
): ModelRef[] {
  // A model its provider no longer lists is gone.
  const out = kept.filter((k) => providers.some((p) => p.id === k.providerId && (k.model === p.defaultModel || !p.models?.length || p.models.includes(k.model))));
  const defaults = providers.flatMap((p) => (p.defaultModel?.trim() ? [{ providerId: p.id, model: p.defaultModel.trim() }] : []));
  const all = providers.flatMap((p) => (p.models ?? []).filter(chats).map((model) => ({ providerId: p.id, model })));
  const fresh = (m: ModelRef) => !out.some((o) => o.model === m.model);
  if (usual && out.length < 2 && fresh(usual)) out.unshift(usual);
  while (out.length < 2) {
    const other = (m: ModelRef) => fresh(m) && !out.some((o) => maker(o.model) === maker(m.model));
    const next = defaults.find(other) ?? defaults.find(fresh) ?? all.find(other) ?? all.find(fresh);
    if (!next) break;
    out.push(next);
  }
  return out;
}
