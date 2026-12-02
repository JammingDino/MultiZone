import { useEffect, useState } from "react";
import { RotateCw, Undo2, X } from "lucide-react";
import * as api from "@/lib/tauri";
import type { ZoneFallback } from "@/lib/types";
import { CHROME_QUIET } from "@/lib/chrome";
import { reportError } from "@/lib/reportError";

/**
 * "Answered by <fallback>: <main> isn't responding" (0.22, review O).
 *
 * A failover used to be visible only in the replay: the thread went on as if
 * nothing had happened, with a different model answering. While the chat's
 * zone is standing down this says so at the top of the chat, with the two
 * things worth doing about it — ask the main provider now, or go back to it
 * now. It goes away by itself when a background probe finds the main zone
 * answering again, and can be dismissed until the next failover.
 */
export function FallbackNotice({ zoneId }: { zoneId: string | null | undefined }) {
  const [down, setDown] = useState<ZoneFallback | null>(null);
  const [dismissed, setDismissed] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!zoneId) return setDown(null);
    let live = true;
    const load = () =>
      api
        .listZoneFallbacks()
        .then((all) => live && setDown(all.find((d) => d.zoneId === zoneId) ?? null))
        .catch(() => {});
    void load();
    const un = api.onZoneFallbackChanged(load);
    return () => {
      live = false;
      void un.then((u) => u());
    };
  }, [zoneId]);

  if (!down || dismissed === down.since) return null;
  const act = (f: () => Promise<unknown>, what: string) => {
    setBusy(true);
    f().catch(reportError(what)).finally(() => setBusy(false));
  };

  // In the flow above the thread, not over it: floating, it covered the top message's header.
  return (
    <div
      data-fallback-notice
      role="status"
      title={down.lastProbeError ?? down.error}
      className="mx-auto mt-2 flex w-fit max-w-[calc(100%-2rem)] shrink-0 items-center gap-2 rounded-full border border-[color-mix(in_srgb,var(--color-notice)_40%,transparent)] bg-[var(--color-panel)] py-1 pl-3 pr-1 text-xs text-[var(--color-text-muted)] shadow-sm"
    >
      <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-notice)]" />
      <span className="min-w-0 truncate">
        Answered by <span className="font-medium text-[var(--color-text)]">{down.fallbackName}</span>:{" "}
        {down.zoneName} isn't responding
      </span>
      <button
        onClick={() => act(() => api.probeZone(down.zoneId), `Couldn't reach ${down.zoneName}`)}
        disabled={busy}
        title={`Ask ${down.zoneName} now (it is checked again on its own${down.probes ? `; ${down.probes} tries so far` : ""})`}
        aria-label={`Check ${down.zoneName} now`}
        className={`shrink-0 rounded-full p-1 ${CHROME_QUIET} disabled:opacity-40`}
      >
        <RotateCw size={11} className={busy ? "animate-spin" : ""} />
      </button>
      <button
        onClick={() => act(() => api.returnZone(down.zoneId), `Couldn't switch back to ${down.zoneName}`)}
        disabled={busy}
        title={`Use ${down.zoneName} again from the next message`}
        aria-label={`Use ${down.zoneName} again`}
        className={`shrink-0 rounded-full p-1 ${CHROME_QUIET} disabled:opacity-40`}
      >
        <Undo2 size={11} />
      </button>
      <button
        onClick={() => setDismissed(down.since)}
        aria-label="Dismiss"
        title="Dismiss"
        className={`shrink-0 rounded-full p-1 ${CHROME_QUIET}`}
      >
        <X size={11} />
      </button>
    </div>
  );
}
