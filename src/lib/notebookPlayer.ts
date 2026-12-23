// What plays from the meeting notebooks: one recording at a time in the whole window, and where you are in each. It lives here,
// not in a card, so a card drawn smaller, bigger or twice is one player.
import { useSyncExternalStore } from "react";
import * as api from "./tauri";
import { plainError } from "./errors";
import type { Notebook } from "./types";

export type Playing = "" | "loading" | "playing" | "paused" | "failed";
let audio: HTMLAudioElement | null = null, now: { id: string; key: string; url: string; state: Playing; error: string } | null = null;
const at = new Map<string, number>(), hearers = new Set<() => void>();
const tell = () => hearers.forEach((f) => f());
const hear = (f: () => void) => { hearers.add(f); return () => void hearers.delete(f); };

export const playState = (id: string): Playing => (now?.id === id ? now.state : "");
export const playError = (id: string) => (now?.id === id && now.state === "failed" ? now.error : "");
/** Where notebook `id` is, in ms; null: nowhere yet. */
export const placeOf = (id: string): number | null => at.get(id) ?? null;
/** Drawn again only when what `pick` makes of it changes. */
export const usePlay = <T extends string | number | boolean | null>(pick: () => T): T => useSyncExternalStore(hear, pick);

function drop() { audio?.pause(); if (now?.url) URL.revokeObjectURL(now.url); if (audio) { audio.removeAttribute("src"); audio.load(); } now = null; }
/** To `ms` of it, playing on from there if it was; without audio, only the place. `null`: nowhere. */
export function goTo(id: string, ms: number | null) {
  if (ms === null) { if (now?.id === id) drop(); at.delete(id); tell(); return; }
  at.set(id, ms);
  if (now?.id === id && now.state !== "loading" && audio) audio.currentTime = ms / 1000;
  tell();
}
export function pause(id?: string) { if (now && (!id || now.id === id) && audio) { if (now.state === "loading") drop(); else audio.pause(); tell(); } }
/** Plays it from `ms`, or from where it was; from the start again once it had come to its end. */
export async function play(nb: Pick<Notebook, "id" | "audioMs">, ms?: number) {
  const key = `${nb.id} ${nb.audioMs}`; // a new recording over it is other audio
  let from = ms ?? at.get(nb.id) ?? 0;
  if (ms === undefined && from >= nb.audioMs - 300) from = 0;
  at.set(nb.id, from);
  if (now?.key !== key || now.state === "failed") {
    drop();
    const mine = (now = { id: nb.id, key, url: "", state: "loading", error: "" });
    tell();
    try {
      const { src } = await api.getNotebookAudio(nb.id), blob = await (await fetch(src)).blob();
      if (now !== mine) return; // another was asked for meanwhile, or none
      audio ??= make();
      mine.url = URL.createObjectURL(blob); audio.src = mine.url;
    } catch (e) { if (now === mine) { now = { ...mine, state: "failed", error: plainError(e) }; tell(); } return; }
  }
  if (now.state === "loading" && !now.url) return; // on its way: it starts where it was last sent
  audio!.currentTime = (at.get(nb.id) ?? 0) / 1000;
  await audio!.play().catch((e) => { if (now?.key === key && (e as Error).name !== "AbortError") { now = { ...now, state: "failed", error: "This recording can't be played here." }; tell(); } });
}
function make(): HTMLAudioElement {
  const a = new Audio(), to = (state: Playing) => () => { if (now?.url) { now = { ...now, state }; tell(); } };
  a.addEventListener("play", to("playing")); a.addEventListener("pause", to("paused")); a.addEventListener("ended", to("paused"));
  a.addEventListener("timeupdate", () => { if (now?.state === "playing") { at.set(now.id, a.currentTime * 1000); tell(); } });
  return a;
}

/** A moment something elsewhere asked to see (a to-do's board, a search): its card goes there and says what was said. */
export interface Asked { ms: number; when: number }
const asked = new Map<string, Asked>();
export function askFor(id: string, ms: number) { asked.set(id, { ms, when: Date.now() }); goTo(id, ms); }
export const useAsked = (id: string): Asked | undefined => useSyncExternalStore(hear, () => asked.get(id));
