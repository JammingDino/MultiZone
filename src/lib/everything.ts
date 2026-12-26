/** Everything (the second brain, docs/SECOND_BRAIN.md): opening it, and the chats left out of it. */
import { flushSync } from "react-dom";
import { useApp } from "@/store/app";
import { EVERYTHING_TAB, navigate } from "@/lib/tabLayout";
import * as api from "@/lib/tauri";

/** A query handed over by whoever opened Everything (the sidebar search), taken once by the view. */
export let pendingQuery = "";
export const takePendingQuery = () => { const q = pendingQuery; pendingQuery = ""; return q; };

export const openEverything = (query?: unknown) => {
  if (typeof query === "string" && query.trim()) {
    pendingQuery = query.trim();
    window.dispatchEvent(new Event("everything-query"));
  }
  flushSync(() => useApp.getState().updateTabLayout((l) => navigate(l, EVERYTHING_TAB, "tab")));
  // A tab already open keeps its box without the keys (`autoFocus` is for a new one). Not by touch: no keyboard over the results.
  if (!matchMedia("(pointer: coarse)").matches) document.querySelector<HTMLElement>(".mz-ev-ask input")?.focus({ preventScroll: true });
};

/** An email to show in the read view, handed to Everything the way a query is. */
export let pendingMail = "";
export const takePendingMail = () => { const m = pendingMail; pendingMail = ""; return m; };
export const openMail = (id: string) => {
  pendingMail = id;
  window.dispatchEvent(new Event("everything-mail"));
  useApp.getState().updateTabLayout((l) => navigate(l, EVERYTHING_TAB, "tab"));
};

/** Chats and projects left out, as last read; menus read it synchronously when they open. */
export const optedOut = { chats: new Set<string>(), projects: new Set<string>() };

export async function loadOptouts() {
  try {
    const s = await api.brainStatus();
    optedOut.chats = new Set(s.optedOut.chats);
    optedOut.projects = new Set(s.optedOut.projects);
  } catch (e) {
    console.warn("everything status:", e);
  }
}

export async function setOptout(kind: "chat" | "project", id: string, excluded: boolean) {
  await api.brainSetOptout(kind, id, excluded);
  const set = kind === "chat" ? optedOut.chats : optedOut.projects;
  if (excluded) set.add(id);
  else set.delete(id);
}
