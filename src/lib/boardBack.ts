import { useSyncExternalStore } from "react";

/** The board a phone's chat or window was opened from, so its tab strip can offer the way back. */
let from: string | null = null;
const subs = new Set<() => void>();
export const setBoardBack = (id: string | null) => { if (id !== from) { from = id; subs.forEach((f) => f()); } };
export const useBoardBack = () => useSyncExternalStore((f) => { subs.add(f); return () => void subs.delete(f); }, () => from);
