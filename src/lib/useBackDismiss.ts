import { useEffect, useRef } from "react";

/**
 * The phone's back gesture closes the top layer (0.17.5).
 *
 * On Android, back is not a nicety — it is *the* way out of anything. The first
 * mobile build had none: every back press, from anywhere, closed the whole app,
 * because the shell's handler is `webView.canGoBack()` and a single-page app
 * that never touches history can never go back. Closing an app is a
 * catastrophic answer to "dismiss this dialog", and it is the one people hit
 * first and most often.
 *
 * So the layers put themselves in history. Opening a modal pushes an entry;
 * back pops it and closes that modal instead of leaving the app; closing it any
 * other way (the X, a tap on the backdrop, Escape) takes its entry back out so
 * the two never disagree about how deep the stack is. With no layers open, back
 * exits — which is correct, and is the only case the old behaviour got right.
 *
 * Modelled on [`useDismissOnEscape`] deliberately, down to the shape of the
 * stack: they answer the same question for two different input devices.
 * `useDismissOnEscape` registers here too; call this one alone only for what
 * Escape must not close (a phone screen) or closes by its own key handler. Nesting works the same way — LIFO by open time, so a popover inside
 * a modal takes the first press and the modal takes the second.
 *
 * Harmless on the desktop: the entries are pushed either way, and nothing there
 * generates a `popstate` the user did not ask for.
 */
type Layer = { close: () => void };

const stack: Layer[] = [];

/** How many of our entries are in history right now. */
let depth = 0;
/** A `history.back()` of ours is in flight; its `popstate` is bookkeeping. */
let traversing = false;

/**
 * Bring history to one entry per open layer, one step at a time. A push while
 * a `back()` is still in flight lands *before* the back resolves, and Chrome
 * then pops the new entry instead: one layer closing as another opens (⌘K
 * handing over to Settings, or React's double-run of effects in dev) left a
 * layer with no entry, and its close stepped back out of the app (0.22).
 */
function reconcile() {
  if (traversing) return; // resumes on the popstate
  if (depth < stack.length) {
    history.pushState({ mzLayer: true }, "");
    depth++;
    reconcile();
  } else if (depth > stack.length) {
    traversing = true;
    history.back();
  }
}

if (typeof window !== "undefined") {
  window.addEventListener("popstate", () => {
    depth = Math.max(0, depth - 1);
    if (traversing) {
      traversing = false;
      reconcile();
      return;
    }
    // A press of back took our top entry: close the top layer. No layer means
    // the entry belonged to something already gone; the next press leaves the
    // app, which is right at the root of a screen with nothing open.
    stack.pop()?.close();
    reconcile();
  });
}

/**
 * Register a back-dismissable layer while `active` is true. `onDismiss` is read
 * through a ref, so an inline arrow function does not churn the stack.
 */
export function useBackDismiss(active: boolean, onDismiss: () => void) {
  const cb = useRef(onDismiss);
  cb.current = onDismiss;

  useEffect(() => {
    if (!active) return;
    const layer: Layer = { close: () => cb.current() };
    stack.push(layer);
    // The entry carries no state the app reads — it exists to be popped. The
    // marker is for anyone looking at the history stack in a debugger.
    reconcile();

    return () => {
      const i = stack.lastIndexOf(layer);
      // Already popped by a back press: the entry is gone with it.
      if (i === -1) return;
      stack.splice(i, 1);
      // Closed by the X, the backdrop or Escape — take the entry back out so a
      // later back press is not absorbed by a layer nobody can see.
      reconcile();
    };
  }, [active]);
}
