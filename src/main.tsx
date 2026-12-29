import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { Tiles } from "@/components/Chat/ChatPanel";
import { phoneNow } from "@/lib/mobileLayout";
import { QuickApp, isQuickWindow } from "@/components/Quick/QuickApp";
import { BootSplash } from "@/components/BootSplash";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import "./styles.css";
import "katex/dist/katex.min.css";
import { mark } from "./lib/perf";
import { holdBrowserKeys, holdSecondEnter, imeKey } from "./lib/keyboard";
import { showFullNames } from "./lib/fullNames";
import { IS_MAC } from "./lib/shortcuts";
import { keepFocus } from "./lib/focusKeep";
import { touchLaptop } from "./lib/touchLaptop";
import { installLinkClicks } from "./lib/linkClicks";
import { openPath } from "./lib/tauri";
import { reportError } from "./lib/reportError";
import { phoneStandalone, syncPhoneMode } from "./lib/remote/phone";
import { isLocalBrowser, isRemoteShell, needsPairing } from "./lib/remote/transport";
import { primeAppData } from "./lib/useAppData";

// Someone moving with Tab gets a ring on fields (styles.css); a click takes it away again. The ring is
// marked on the field itself: a style keyed on <html> restyles every field whenever the flag flips.
const RINGED = 'input:not([type="checkbox"], [type="radio"], [type="range"], [type="file"]), textarea:not(.mz-composer textarea), select, [data-trellis-part="divider"]';
addEventListener("keydown", (e) => { if (e.key === "Tab") document.documentElement.dataset.keys = ""; }, true);
addEventListener("focusin", (e) => { const el = e.target as HTMLElement; if ("keys" in document.documentElement.dataset && el.matches(RINGED)) el.dataset.kbring = ""; }, true);
addEventListener("focusout", (e) => { (e.target as HTMLElement).removeAttribute("data-kbring"); }, true);
addEventListener("pointerdown", () => { delete document.documentElement.dataset.keys; document.activeElement?.removeAttribute("data-kbring"); }, true);

keepFocus();
touchLaptop();
showFullNames();
installLinkClicks((url) => void openPath(url).catch(reportError("Couldn't open it")));

// Kept from every handler in the app (composer, palette, menus), so ending a composition never sends or picks.
// First on the window, and "immediate": menus that listen there too (the slash menu) must not see it either.
window.addEventListener("keydown", (e) => { if (imeKey(e)) e.stopImmediatePropagation(); }, true);
// Before the menus that listen there, to see what each Enter was pressed on.
holdSecondEnter(window);

// A browser keeps its keys, and so does a developer.
if (!IS_MAC && !import.meta.env.DEV && "__TAURI_INTERNALS__" in window && !isLocalBrowser() && !isRemoteShell()) holdBrowserKeys(window);

// The phone's "Connect to my computer" mode, as its HTTP API may have set it.
void syncPhoneMode();

// A phone's backend posts its own notifications while the app is out of sight
// (a paused page cannot); it needs to be told when that is.
if (phoneStandalone() && "__TAURI_INTERNALS__" in window) {
  const report = () => void import("@tauri-apps/api/core").then((m) => m.invoke("set_app_visible", { visible: !document.hidden })).catch(() => {});
  document.addEventListener("visibilitychange", report);
  report();
}

// First mark of the launch: the bundle has parsed and React is about to mount.
mark("bundle parsed");

/** The app waits this long for what it draws (asked for since boot.ts, so mostly here already) and is drawn once, not again for each list that arrives; past it, it mounts and what covers it waits (BootSplash.tsx). */
const WAIT_MS = 250;

const mount = () => ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {/* Outside the boundary: a start that fails must not stay behind the start-up animation. */}
    <BootSplash bare={isQuickWindow() || needsPairing()} />
    {/* The last resort. A throw that reaches here used to leave a blank
        window with nothing to go on; now it leaves the error and a retry. */}
    <ErrorBoundary label="MultiZone">
      {/* The quick assistant's window (0.22.2) is the same bundle, drawn small. */}
      {isQuickWindow() ? <QuickApp /> : <App />}
    </ErrorBoundary>
  </React.StrictMode>
);

// A phone or browser still to be paired has no backend to wait for.
if (isQuickWindow() || needsPairing()) mount();
// A wide window draws the tiles at once, so they are waited for however long: a phone has no use for them yet.
else void Promise.all([
  Promise.race([primeAppData(), new Promise((r) => setTimeout(r, WAIT_MS))]),
  phoneNow() ? null : Tiles.load().catch(() => {}), // failed: ChatPanel asks again
]).then(mount);
