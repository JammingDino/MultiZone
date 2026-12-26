import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { IS_MAC } from "@/lib/shortcuts";
import { acceleratorOf } from "@/lib/keyboard";
import type { QuickStatus } from "@/lib/types";
import * as api from "@/lib/tauri";

/** Settings → Chat: the system-wide shortcut that opens the quick window (0.22.2). */
export function QuickAssistantSection() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [status, setStatus] = useState<QuickStatus | null>(null);
  const [recording, setRecording] = useState(false);

  const refresh = () => void api.quickStatus().then(setStatus, () => setStatus(null));
  useEffect(refresh, [appSettings.quickAssistant, appSettings.quickShortcut]);

  const save = (partial: { quickAssistant?: boolean; quickShortcut?: string }) => void setAppSettings(partial).then(refresh);

  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Quick assistant</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        A shortcut that works in any app opens a small window on the base zone. Each is saved as a chat tagged Quick.
      </p>
      <div className="flex flex-col gap-2">
        <ToggleRow
          label="Open it with a shortcut"
          description="Off frees the shortcut for other apps."
          checked={appSettings.quickAssistant}
          onChange={(v) => save({ quickAssistant: v })}
        />
        <div className="flex items-center gap-2 text-xs">
          <span className="text-[var(--color-text-muted)]">Shortcut</span>
          <input
            readOnly
            aria-label="Quick assistant shortcut"
            data-testid="quick-shortcut"
            disabled={!appSettings.quickAssistant}
            value={recording ? "Press the keys…" : IS_MAC ? appSettings.quickShortcut : appSettings.quickShortcut.replace("CmdOrCtrl", "Ctrl")}
            onFocus={() => setRecording(true)}
            onBlur={() => setRecording(false)}
            onKeyDown={(e) => {
              if (e.key === "Escape" || e.key === "Tab") return;
              e.preventDefault();
              e.stopPropagation();
              const acc = acceleratorOf(e, IS_MAC);
              if (!acc) return;
              save({ quickShortcut: acc });
              (e.target as HTMLInputElement).blur();
            }}
            className="w-44 rounded border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1 font-mono disabled:opacity-50"
          />
          {appSettings.quickShortcut !== "CmdOrCtrl+Shift+Space" && (
            <button className="text-[var(--color-text-muted)] underline" onClick={() => save({ quickShortcut: "CmdOrCtrl+Shift+Space" })}>
              Reset
            </button>
          )}
        </div>
        {status?.enabled && status.error && (
          <p className="text-xs text-amber-600" data-testid="quick-shortcut-error">
            {status.error}
          </p>
        )}
      </div>
    </section>
  );
}
