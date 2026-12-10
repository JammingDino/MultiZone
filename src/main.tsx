import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { QuickApp, isQuickWindow } from "@/components/Quick/QuickApp";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import "./styles.css";
import "katex/dist/katex.min.css";
import { mark } from "./lib/perf";
import { imeEnter } from "./lib/keyboard";
import { syncPhoneMode } from "./lib/remote/phone";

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

// First mark of the launch: the bundle has parsed and React is about to mount.
mark("bundle parsed");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {/* The last resort. A throw that reaches here used to leave a blank
        window with nothing to go on; now it leaves the error and a retry. */}
    <ErrorBoundary label="MultiZone">
      {/* The quick assistant's window (0.22.2) is the same bundle, drawn small. */}
      {isQuickWindow() ? <QuickApp /> : <App />}
    </ErrorBoundary>
  </React.StrictMode>
);
