import { useEffect, useRef, useState } from "react";
import { useApp } from "@/store/app";
import { launched } from "@/lib/speed";

/** The longest the cover stays, whatever is still loading. */
const HOLD_MS = 620;
const FADE_MS = 260;
/** A launch that is ready sooner than this never shows the mark (styles.css has the same delay): the app just appears. */
const MARK_AFTER_MS = 200;

/** The lists, the settings and the open chat are in: what the cover was hiding the arrival of. */
const ready = (s: ReturnType<typeof useApp.getState>) =>
  s.providersLoaded && s.appSettingsLoaded && s.chatsLoaded && (!s.activeChatId || s.messagesByChat[s.activeChatId] !== undefined);

/** The "M" from the window icon. */
const MARK = "M22 78 L22 30 L50 58 L78 30 L78 78";

/**
 * Once per launch, not once per mount. `<App>` mounts twice under StrictMode in
 * development, and a splash that replayed on the second mount would be a
 * flicker — the exact thing it exists to remove.
 */
// sessionStorage, not just the module: a reload re-runs the module, and the
// splash would replay mid-session. A new launch is a new session, so it still shows.
const SHOWN_KEY = "mz.splashShown";
let shown = (() => { try { return sessionStorage.getItem(SHOWN_KEY) === "1"; } catch { return false; } })();
const markShown = () => { shown = true; try { sessionStorage.setItem(SHOWN_KEY, "1"); } catch { /* private mode: once per load */ } };

/**
 * The launch cover (0.12.3).
 *
 * The window is painted by the OS well before the app knows what it should look
 * like: the palette and font size are restored from a cache before the first
 * paint (see the pre-paint script in `index.html`), but the chat list, the zone
 * list and the background canvas all arrive over IPC afterwards, so the first
 * moment of every launch was visibly the app assembling itself.
 *
 * So it is covered by the app's own mark being drawn — the "M" from the window
 * icon, in the user's accent, with a glow, a sheen and (with glass on) a glass
 * tile — over the window's own backdrop. The splash paints no background: while
 * it is up the rest of the app is hidden (styles.css, "Boot splash"), so what
 * shows behind the mark *is* the backdrop the app sits on, gradient, drift and
 * see-through window included, and leaving can only reveal that same background.
 * It leaves as soon as there is an app to show (it used to hold every launch for
 * 620 ms, long after that), and any click, tap or keypress dismisses it at once:
 * nobody should ever be made to watch this twice.
 */
export function BootSplash() {
  const [state, setState] = useState<"in" | "out" | "gone">(() => (shown || ready(useApp.getState()) ? "gone" : "in")); // main.tsx mounts the app with its data as a rule

  const appReady = useApp(ready);
  const since = useRef(performance.now());
  useEffect(() => {
    if (!appReady || shown) return;
    launched();
    if (performance.now() - since.current < MARK_AFTER_MS) { markShown(); setState("gone"); return; }
    setState("out");
    const toGone = window.setTimeout(() => { markShown(); setState("gone"); }, FADE_MS);
    return () => window.clearTimeout(toGone);
  }, [appReady]);

  // `shown` is set when the splash leaves, not when the timers start: StrictMode
  // runs this effect, its cleanup, then the effect again, and a guard set on the
  // first run skipped the second — leaving no timer, and the splash up until a
  // click.
  useEffect(() => {
    if (shown) return;
    const toFade = window.setTimeout(() => setState((s) => (s === "gone" ? s : "out")), HOLD_MS);
    const toGone = window.setTimeout(() => { markShown(); setState("gone"); }, HOLD_MS + FADE_MS);
    return () => {
      window.clearTimeout(toFade);
      window.clearTimeout(toGone);
    };
  }, []);

  // Skipping is the same for a click, a tap or a key: whatever the user did, they
  // are here and the cover is in their way.
  useEffect(() => {
    if (state === "gone") return;
    const skip = () => { markShown(); setState("gone"); };
    window.addEventListener("pointerdown", skip);
    window.addEventListener("keydown", skip);
    return () => {
      window.removeEventListener("pointerdown", skip);
      window.removeEventListener("keydown", skip);
    };
  }, [state]);

  if (state === "gone") return null;

  return (
    <div
      className="mz-splash fixed inset-0 z-[100] flex items-center justify-center"
      data-state={state}
      aria-hidden
    >
      <div className="mz-splash-halo" />
      <div className="relative flex flex-col items-center gap-4">
        <div className="mz-splash-tile">
          {/* pathLength=100 so the stylesheet's dash lengths are percentages of
              the stroke rather than a length measured off this path. */}
          <svg viewBox="0 0 100 100" className="mz-splash-mark h-20 w-20">
            <path d={MARK} pathLength={100} strokeWidth="11" />
            <path d={MARK} pathLength={100} strokeWidth="5" className="mz-splash-sheen" />
          </svg>
        </div>
        <div
          className="mz-fade-in mz-delay-120 text-xs font-semibold tracking-[0.2em]"
          style={{ color: "var(--color-text-muted)" }}
        >
          MULTIZONE
        </div>
      </div>
    </div>
  );
}
