import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { QuickApp, isQuickWindow } from "@/components/Quick/QuickApp";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import "./styles.css";
import "katex/dist/katex.min.css";
import { mark } from "./lib/perf";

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
