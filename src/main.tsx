import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { QuickApp, isQuickWindow } from "@/components/Quick/QuickApp";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import "./styles.css";
import "katex/dist/katex.min.css";
import { mark } from "./lib/perf";
import { imeEnter } from "./lib/keyboard";
import { phoneStandalone, syncPhoneMode } from "./lib/remote/phone";
import { needsPairing } from "./lib/remote/transport";
import { primeAppData } from "./lib/useAppData";

// Someone moving with Tab gets a ring on fields (styles.css); a click takes it away again. The ring is
// marked on the field itself: a style keyed on <html> restyles every field whenever the flag flips.
const RINGED = 'input:not([type="checkbox"], [type="radio"], [type="range"], [type="file"]), textarea:not(.mz-composer textarea), select, [data-trellis-part="divider"]';
addEventListener("keydown", (e) => { if (e.key === "Tab") document.documentElement.dataset.keys = ""; }, true);
addEventListener("focusin", (e) => { const el = e.target as HTMLElement; if ("keys" in document.documentElement.dataset && el.matches(RINGED)) el.dataset.kbring = ""; }, true);
addEventListener("focusout", (e) => { (e.target as HTMLElement).removeAttribute("data-kbring"); }, true);
addEventListener("pointerdown", () => { delete document.documentElement.dataset.keys; document.activeElement?.removeAttribute("data-kbring"); }, true);

// Kept from every handler in the app (composer, palette, menus), so ending a composition never sends or picks.
window.addEventListener("keydown", (e) => { if (imeEnter(e)) e.stopPropagation(); }, true);

// A covered or hidden window's animations don't advance (WebKit pauses them), so an entrance
// started then sat on its first, transparent frame: a chat opened behind another window was
// blank until uncovered. While hidden, entrances are off; the ones mounted meanwhile don't replay.
const entrances = () => {
  const root = document.documentElement;
  if (!document.hidden) root.querySelectorAll(".mz-view-in, .mz-drop-in, .mz-fade-in").forEach((e) => e.setAttribute("data-entered", ""));
  root.toggleAttribute("data-page-hidden", document.hidden);
};
document.addEventListener("visibilitychange", entrances);
entrances();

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

/** The app waits this long for what it draws (asked for since boot.ts, so mostly here already) and is drawn once, not again for each list that arrives; past it, it mounts and the launch cover takes over. */
const WAIT_MS = 250;

const mount = () => ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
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
else void Promise.race([primeAppData(), new Promise((r) => setTimeout(r, WAIT_MS))]).then(mount);
