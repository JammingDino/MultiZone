import { useEffect } from "react";
import { useApp } from "@/store/app";
import { appUp } from "@/lib/bootSplash";
import { launched } from "@/lib/speed";

/** The longest the app is kept back once it is on the page, whatever is still loading. */
const HOLD_MS = 620;

/** The lists, the settings and the open chat are in: what would otherwise be seen arriving. */
const ready = (s: ReturnType<typeof useApp.getState>) =>
  s.providersLoaded && s.appSettingsLoaded && s.chatsLoaded && (!s.activeChatId || s.messagesByChat[s.activeChatId] !== undefined);

/**
 * Says when the app can be seen (lib/bootSplash.ts, which has the start-up animation and the window waiting for it).
 * `bare`: a page with none of the above to wait for (the quick window, a phone not paired yet).
 */
export function BootSplash({ bare }: { bare: boolean }) {
  const appReady = useApp(ready); // main.tsx mounts the app with its data as a rule
  useEffect(() => {
    if (appReady) launched();
    if (appReady || bare) appUp();
  }, [appReady, bare]);
  useEffect(() => {
    const t = window.setTimeout(appUp, HOLD_MS);
    return () => window.clearTimeout(t);
  }, []);
  return null;
}
