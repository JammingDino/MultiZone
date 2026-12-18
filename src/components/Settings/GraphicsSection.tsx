import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { RotateCw } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { graphics } from "@/lib/speed";
import { isRemote } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import type { AppSettings } from "@/lib/types";

const CHOICES: { id: AppSettings["graphics"]; name: string }[] = [
  { id: "auto", name: "Let Windows choose" },
  { id: "builtIn", name: "Built-in: longer battery" },
  { id: "card", name: "Graphics card: smoothest" },
  { id: "battery", name: "Built-in on battery, card when plugged in" },
];

/** Restart MultiZone: the window's own relaunch, or the API's where there is no window. */
export async function restartApp() {
  if (isTauri() && !isRemote()) {
    const { relaunch } = await import("@tauri-apps/plugin-process");
    await relaunch();
  }
}

/**
 * Settings → Data → Graphics (R27): which chip draws the app on a Windows PC that has two. Read at start, so a change
 * waits for the next start; nothing else about the app changes while it is open.
 */
export function GraphicsSection() {
  const chosen = useApp((s) => s.appSettings.graphics) ?? "auto";
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [status, setStatus] = useState<api.GraphicsStatus | null>(null);
  const [changed, setChanged] = useState(false);
  const [drawing] = useState(() => (typeof document === "undefined" ? "" : graphics()));

  useEffect(() => {
    api.graphicsStatus().then(setStatus, () => setStatus(null));
  }, [chosen]);

  // One chip, or not Windows: nothing to choose. If the list couldn't be read, show it rather than hide a working choice.
  if (!status?.supported || status.chips.length === 1) return null;

  return (
    <section data-search="graphics|gpu|battery|card|intel|nvidia">
      <h3 className="mb-3 text-sm font-medium">Graphics</h3>
      <div className="flex flex-col gap-3 rounded border border-[var(--color-border)] px-3 py-3">
        <p className="text-xs text-[var(--color-text-muted)]">Which chip draws the app. Takes effect next time it starts.</p>
        {status.failure && <p className="text-xs text-[var(--color-warning,#d97706)]">{status.failure}</p>}
        <div role="radiogroup" aria-label="Graphics" className="flex flex-col gap-1">
          {CHOICES.map((c) => (
            <label key={c.id} className="flex cursor-pointer items-center gap-2 py-1 text-xs coarse:min-h-10">
              <input
                type="radio"
                name="graphics"
                checked={chosen === c.id}
                onChange={() => {
                  setAppSettings({ graphics: c.id });
                  setChanged(true);
                }}
              />
              {c.name}
            </label>
          ))}
        </div>
        <p className="text-xs text-[var(--color-text-muted)]">
          Drawing with: {drawing || "unknown"}
          {status.startedWith !== "default" && ` (this start asked for ${status.startedWith})`}
        </p>
        <p className="text-xs text-[var(--color-text-muted)]">
          To start once on a chosen chip, right-click MultiZone on the taskbar or in the Start menu. Plugging in while it is open changes nothing until the next start.
        </p>
        {changed && isTauri() && !isRemote() && (
          <button
            onClick={() => void restartApp().catch(reportError("Couldn't restart"))}
            className="flex items-center gap-1.5 self-start rounded border border-[var(--color-border)] px-3 py-1.5 coarse:min-h-10 text-xs hover:bg-[var(--color-panel-hover)]"
          >
            <RotateCw size={13} /> Restart now
          </button>
        )}
      </div>
    </section>
  );
}
