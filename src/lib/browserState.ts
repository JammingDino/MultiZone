import { useEffect } from "react";
import { create } from "zustand";
import { browserView, onBrowserChanged, type BrowserView } from "@/lib/tauri";

/**
 * Each chat's browser without its picture: open, in a window, whose turn it is.
 * One copy per chat however many step cards show it, read again only when the
 * browser says it changed (docs/BROWSER.md).
 */
const useStates = create<Record<string, BrowserView | undefined>>(() => ({}));
const watching = new Map<string, number>();

export async function readBrowserState(chatId: string): Promise<BrowserView | null> {
  const v = await browserView(chatId, false).catch(() => null);
  if (v) useStates.setState({ [chatId]: v });
  return v;
}

export function useBrowserState(chatId: string | null): BrowserView | undefined {
  useEffect(() => {
    if (!chatId) return;
    const n = watching.get(chatId) ?? 0;
    watching.set(chatId, n + 1);
    const un = n === 0 ? onBrowserChanged((id) => id === chatId && void readBrowserState(id)) : null;
    if (n === 0) void readBrowserState(chatId);
    return () => {
      watching.set(chatId, (watching.get(chatId) ?? 1) - 1);
      void un?.then((f) => f());
    };
  }, [chatId]);
  return useStates((s) => (chatId ? s[chatId] : undefined));
}
