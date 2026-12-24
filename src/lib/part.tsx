import { lazy, Suspense, useState, type ComponentType, type FC } from "react";
import { insist } from "@/lib/insist";
import { browserRemoteOrigin, isLocalBrowser } from "@/lib/remote/transport";

/** `lazy`, for a page whose files come over a network that can drop. */
export const far = <T,>(load: () => Promise<T>) => (browserRemoteOrigin() || isLocalBrowser() ? insist(load) : load());

const waiting: (() => Promise<unknown>)[] = [];

/**
 * A screen kept out of the start-up script. It loads when first shown or, long before that as a rule, in a spare moment
 * after the app has started (`warmParts`); once loaded it draws at once, in the same frame as any other component.
 */
export function part<P extends object>(load: () => Promise<ComponentType<P>>): FC<P> {
  let ready: ComponentType<P> | null = null;
  const get = () => load().then((c) => { ready = c; return { default: c }; });
  const Later = lazy(() => far(get));
  waiting.push(get);
  return function Part(props: P) {
    // Pinned for this mount: swapping `Later` for the component itself would remount it and lose its state.
    const [C] = useState<ComponentType<P>>(() => ready ?? (Later as unknown as ComponentType<P>));
    return <Suspense fallback={null}><C {...props} /></Suspense>;
  };
}

/** Loads every part, one per idle moment. */
export function warmParts() {
  const idle = window.requestIdleCallback ?? ((f: () => void) => window.setTimeout(f, 50));
  const next = () => {
    const get = waiting.shift();
    if (get) void get().catch(() => {}).finally(() => idle(next)); // a failed load is tried again when it is opened
  };
  idle(next);
}
