import { lazy, Suspense, useEffect, useLayoutEffect, useState, useSyncExternalStore, type ComponentType, type FC } from "react";
import { Loader2 } from "lucide-react";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import { insist, onAway, unanswered } from "@/lib/insist";
import { holdKeys } from "@/lib/keyboard";
import { reportError } from "@/lib/reportError";
import { browserRemoteOrigin, isLocalBrowser } from "@/lib/remote/transport";

/** `lazy`, for a page whose files come over a network that can drop. */
const far = <T,>(load: () => Promise<T>) => (browserRemoteOrigin() || isLocalBrowser() ? insist(load) : load());

const waiting: (() => Promise<unknown>)[] = [];

/** The dialog being waited for, in case the page has to be loaded again for it (lib/insist.ts): it opens then. */
const AWAITED = "mz.awaited";
/** `keep`: what it was open on, to open it on the same again; null when that shouldn't be written down. */
const openers = new Map<string, { open: (kept: string) => void; keep?: () => string | null }>();

/** In a screen's place while it loads: nothing at first, as it mostly takes no time. `cancel`: over the page, for a dialog. */
function Coming({ name, cancel }: { name: string; cancel?: () => void }) {
  const [late, setLate] = useState(false);
  const away = useSyncExternalStore(onAway, unanswered);
  useLayoutEffect(() => (cancel ? holdKeys(window, cancel) : undefined), []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { const t = setTimeout(() => setLate(true), 300); return () => clearTimeout(t); }, []);
  useEffect(() => {
    const it = openers.get(name);
    if (!it) return;
    const kept = it.keep ? it.keep() : "";
    if (kept === null) return;
    try { sessionStorage.setItem(AWAITED, JSON.stringify([name, kept])); } catch { return; }
    return () => sessionStorage.removeItem(AWAITED); // not run when the page goes
  }, [name]);
  if (!late) return null;
  const sign = (
    <span role="status" className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
      <Loader2 size={13} className="shrink-0 animate-spin" />
      {away ? "Can't reach MultiZone. This opens as soon as it answers." : "Loading…"}
    </span>
  );
  if (!cancel) return <div className="flex h-full w-full items-center justify-center p-4">{sign}</div>;
  return (
    <div className="pointer-events-none fixed inset-x-0 top-20 z-50 flex justify-center px-4">
      <div className="pointer-events-auto flex items-center gap-3 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] py-1.5 pl-3 pr-1.5 shadow-xl">
        {sign}
        <button onClick={cancel} className="mz-hit rounded px-2 py-1 text-xs hover:text-[var(--color-accent)]">Cancel</button>
      </div>
    </div>
  );
}

/**
 * A screen kept out of the start-up script. It loads when first shown or, long before that as a rule, in a spare moment
 * after the app has started (`warmParts`); once loaded it draws at once, in the same frame as any other component.
 * `name`: what it is called when it doesn't open; null for one nobody asked for, which then just isn't there.
 * `dialog`: for one that opens over the box being typed in, what closes it. Keys are held until it is there. `open`: opens it
 * again, on what `keep` said, when the page had to be loaded anew for it. `told`: said when one without a name doesn't load.
 */
export function part<P extends object>(name: string | null, load: () => Promise<ComponentType<P>>, dialog?: () => void, open?: (kept: string) => void, keep?: () => string | null, told?: string) {
  if (name && open) openers.set(name, { open, keep });
  let ready: ComponentType<P> | null = null, again = false, said = false;
  const get = () => load().then((c) => { ready = c; return { default: c }; });
  // React keeps a failure for good, so the next to show the screen gets a new one.
  const fresh = () => lazy(() => far(get).catch((e) => {
    Later = fresh();
    if (!again) {
      // Once: React draws a failed first mount again, and that asks again.
      if (told && !said) { said = true; console.error(e); reportError(told)("Its files couldn't be loaded. Reload the page to try again."); }
      throw e;
    }
    location.reload(); // "Try again", and the browser remembers the failure too
    return new Promise<never>(() => {});
  })) as unknown as ComponentType<P>;
  let Later = fresh();
  waiting.push(get);
  return Object.assign(function Part(props: P) {
    // Pinned for this mount: swapping `Later` for the component itself would remount it and lose its state.
    const [C, setC] = useState<ComponentType<P>>(() => ready ?? Later);
    return (
      <ErrorBoundary label={name} close={dialog} retry={() => { again = true; setC(() => ready ?? Later); }}>
        <Suspense fallback={name === null ? null : <Coming name={name} cancel={dialog} />}><C {...props} /></Suspense>
      </ErrorBoundary>
    );
  } as FC<P>, { load: get, loaded: () => !!ready });
}

/** For code that is no screen: kept out of the start-up script, and loaded with the parts, so it is there when the network is not. */
export function later<T>(load: () => Promise<T>): () => Promise<T> {
  waiting.push(load);
  return () => far(load);
}

/** The app is up: loads every part, one per idle moment. */
export function warmParts() {
  const awaited = sessionStorage.getItem(AWAITED);
  sessionStorage.removeItem(AWAITED);
  try {
    const [name, kept] = JSON.parse(awaited ?? "[]") as [string?, string?];
    if (name) openers.get(name)?.open(kept ?? "");
  } catch { /* written by a page from before an update: nothing to open */ }
  // Half a megabyte of screens that may never be opened: each still loads when it is.
  if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return;
  const idle = window.requestIdleCallback ?? ((f: () => void) => window.setTimeout(f, 50));
  const next = () => {
    const get = waiting.shift();
    if (get) void get().catch(() => {}).finally(() => idle(next)); // a failed load is tried again when it is opened
  };
  idle(next);
}
