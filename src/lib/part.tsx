import { lazy, Suspense, useLayoutEffect, useState, type ComponentType, type FC } from "react";
import { insist } from "@/lib/insist";
import { holdKeys } from "@/lib/keyboard";
import { browserRemoteOrigin, isLocalBrowser } from "@/lib/remote/transport";

/** `lazy`, for a page whose files come over a network that can drop. */
export const far = <T,>(load: () => Promise<T>) => (browserRemoteOrigin() || isLocalBrowser() ? insist(load) : load());

const waiting: (() => Promise<unknown>)[] = [];

function HoldKeys({ cancel }: { cancel: () => void }) {
  useLayoutEffect(() => holdKeys(window, cancel), []); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

/**
 * A screen kept out of the start-up script. It loads when first shown or, long before that as a rule, in a spare moment
 * after the app has started (`warmParts`); once loaded it draws at once, in the same frame as any other component.
 * `dialog`: for one that opens over the box being typed in, what closes it. Keys are held until it is there.
 */
export function part<P extends object>(load: () => Promise<ComponentType<P>>, dialog?: () => void): FC<P> & { load: () => Promise<unknown> } {
  let ready: ComponentType<P> | null = null;
  const get = () => load().then((c) => { ready = c; return { default: c }; });
  const Later = lazy(() => far(get));
  waiting.push(get);
  return Object.assign(function Part(props: P) {
    // Pinned for this mount: swapping `Later` for the component itself would remount it and lose its state.
    const [C] = useState<ComponentType<P>>(() => ready ?? (Later as unknown as ComponentType<P>));
    return <Suspense fallback={dialog ? <HoldKeys cancel={dialog} /> : null}><C {...props} /></Suspense>;
  }, { load: get });
}

/** For code that is no screen: kept out of the start-up script, and loaded with the parts, so it is there when the network is not. */
export function later<T>(load: () => Promise<T>): () => Promise<T> {
  waiting.push(load);
  return () => far(load);
}

/** Loads every part, one per idle moment. */
export function warmParts() {
  // Half a megabyte of screens that may never be opened: each still loads when it is.
  if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return;
  const idle = window.requestIdleCallback ?? ((f: () => void) => window.setTimeout(f, 50));
  const next = () => {
    const get = waiting.shift();
    if (get) void get().catch(() => {}).finally(() => idle(next)); // a failed load is tried again when it is opened
  };
  idle(next);
}
