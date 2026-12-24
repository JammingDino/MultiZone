import type { StreamEnvelope } from "@/lib/types";
import { appActivity, type AppActivity } from "./appActivity.ts";
import { onNextTick } from "./streamTick.ts";

/**
 * When streamed events reach the store. They arrive one per token, and a store write per token woke every subscriber per
 * token, so they are held and applied together. How long depends on who is looking: an answer on screen is drawn 30 times a
 * second and needs no more; one in a chat nobody has in front of them only has to be up to date by the time it is opened.
 *
 * Only more of the same text waits. Anything else (the first token, a tool call, a question, the end) is applied at once,
 * with all that came before it, so the order never changes and nothing that tells the user something is late.
 */
const AT_ONCE_MS = 16;
const ON_SCREEN_MS = 33;
const BEHIND_MS = 100;
const UNSEEN_MS = 500;
/** On screen the text goes with the tick that draws it. This is only for a tick that stops first. */
const TICK_LOST_MS = 600;

const TEXT = new Set(["token", "thinking_token", "tool_call_args_delta"]);
type TextEvent = { type: string; delta: string; index?: number; at?: number };

/** Chats whose thread is on screen here, and how many times. */
const watched = new Map<string, number>();
const onWatch = new Set<() => void>();
/** A thread is in front: its chat's text is wanted as it comes. Returns the undo. */
export function watchChat(chatId: string): () => void {
  watched.set(chatId, (watched.get(chatId) ?? 0) + 1);
  for (const fn of [...onWatch]) fn();
  return () => { const n = (watched.get(chatId) ?? 1) - 1; if (n) watched.set(chatId, n); else watched.delete(chatId); };
}

/** The chats on screen here, in a tab or on a board. */
export const watchedChats = () => [...watched.keys()];

export function textWait(inView: boolean, a: AppActivity): number {
  return !inView || a.hidden ? UNSEEN_MS : a.focused ? ON_SCREEN_MS : BEHIND_MS;
}

/** A queue in front of `apply`. `stop` applies what is left: the store outlives the window's panels. */
export function streamDrain(apply: (batch: StreamEnvelope[]) => void): { push: (env: StreamEnvelope) => void; stop: () => void } {
  let queue: StreamEnvelope[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined, due = 0, last = 0;
  /** Where each chat's last event is in the queue. Several chats write at once and their words come in turn: more of a chat's text joins what it has there, so eight of them are eight writes to the store, not hundreds. */
  const ends = new Map<string, number>();
  /** The kind of text each run is in the middle of. */
  const saying = new Map<string, string>();
  const drain = () => {
    clearTimeout(timer);
    timer = undefined;
    last = performance.now();
    const batch = queue;
    queue = [];
    ends.clear();
    if (batch.length) apply(batch);
  };
  const push = (env: StreamEnvelope) => {
    const run = `${env.chatId} ${env.perspectiveZoneId ?? ""}`, e = env.event as TextEvent, end = ends.get(env.chatId), tail = end === undefined ? undefined : queue[end];
    const more = TEXT.has(e.type) && saying.get(run) === e.type;
    if (TEXT.has(e.type)) saying.set(run, e.type); else saying.delete(run);
    const t = tail?.event as TextEvent | undefined;
    if (more && t && tail!.perspectiveZoneId === env.perspectiveZoneId && t.type === e.type && t.index === e.index && (e.at === undefined || e.at === (t.at ?? 0) + t.delta.length))
      queue[end!] = { ...tail!, event: { ...t, delta: t.delta + e.delta } as StreamEnvelope["event"] };
    else ends.set(env.chatId, queue.push(env) - 1);
    const now = performance.now(), inView = watched.has(env.chatId);
    const at = more ? Math.max(now + AT_ONCE_MS, last + (inView && onNextTick(drain) ? TICK_LOST_MS : textWait(inView, appActivity()))) : now + AT_ONCE_MS;
    if (timer !== undefined && due <= at) return;
    clearTimeout(timer);
    due = at;
    timer = setTimeout(drain, at - now);
  };
  onWatch.add(drain); // a chat just opened shows all there is
  return { push, stop: () => { onWatch.delete(drain); drain(); } };
}
