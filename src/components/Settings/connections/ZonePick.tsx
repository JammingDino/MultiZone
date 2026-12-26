import { useState } from "react";
import { Check } from "lucide-react";
import { useApp } from "@/store/app";
import { changeZone } from "@/lib/changeZone";
import { getZoneIcon } from "@/lib/zoneIcons";
import { reportError } from "@/lib/reportError";
import { toolsOn, withTools } from "@/lib/zoneTools";
import type { Zone } from "@/lib/types";

/**
 * "Which zones can use this?", the last step of every connection: one button a
 * zone, saved as it is pressed. Give it tool ids, or a model service.
 */
export function ZonePick({ toolIds, provider }: { toolIds?: string[]; provider?: { id: string; model: string } }) {
  const zones = useApp((s) => s.zones);
  const refreshZones = useApp((s) => s.refreshZones);
  const [busy, setBusy] = useState(false);

  const state = (z: Zone) => (provider ? (z.providerId === provider.id ? "all" : "none") : toolsOn(z.toolsEnabled, toolIds ?? []));
  const on = zones.filter((z) => state(z) !== "none").length;
  const every = zones.length > 0 && zones.every((z) => state(z) === "all");

  async function give(to: Zone[], yes: boolean) {
    setBusy(true);
    try {
      for (const z of to) {
        await changeZone(z, (now) => (provider
          ? { providerId: yes ? provider.id : null, model: yes ? provider.model : "" }
          : { toolsEnabled: withTools(now.toolsEnabled, toolIds ?? [], yes) }));
      }
    } catch (e) {
      reportError("Couldn't change the zone")(e);
    }
    await refreshZones().catch(() => {});
    setBusy(false);
  }

  return (
    <section className="mt-5" data-zone-pick>
      <div className="mb-2 flex items-baseline gap-3">
        <h3 className="text-sm font-medium">{provider ? "Which zones should always use it?" : "Which zones can use this?"}</h3>
        {!provider && zones.length > 1 && (
          <button type="button" disabled={busy} onClick={() => void give(zones, !every)} className="text-xs text-[var(--color-accent)] hover:underline coarse:min-h-10">
            {every ? "None" : "All zones"}
          </button>
        )}
      </div>
      {provider && <p className="mb-2 text-xs text-[var(--color-text-muted)]">Any zone can pick it from the model menu. Tick a zone to have it always use this one.</p>}
      {zones.length === 0 ? (
        <p className="text-xs text-[var(--color-text-muted)]">No zones yet. They appear once a model is connected.</p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,12rem),1fr))] gap-2 narrow:grid-cols-2">
          {zones.map((z) => {
            const s = state(z);
            const Icon = getZoneIcon(z.icon);
            return (
              <button
                key={z.id}
                type="button"
                role="checkbox"
                aria-checked={s === "all" ? true : s === "some" ? "mixed" : false}
                disabled={busy}
                onClick={() => void give([z], s !== "all")}
                className={`flex min-h-10 min-w-0 items-center gap-2 rounded-lg border px-2.5 py-2 text-left text-[0.8125rem] transition-colors ${
                  s === "none" ? "border-[var(--color-border)] hover:border-[var(--color-accent)]" : "border-[var(--color-accent)] bg-[var(--color-accent)]/10"
                }`}
              >
                <Icon size={15} className="shrink-0" />
                <span className="min-w-0 flex-1 truncate">{z.name}</span>
                {s === "all" && <Check size={14} className="shrink-0 text-[var(--color-accent)]" />}
                {s === "some" && <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">some</span>}
              </button>
            );
          })}
        </div>
      )}
      <p role="status" className="mt-2 text-xs text-[var(--color-text-muted)]">
        {provider ? (on ? `${on} ${on === 1 ? "zone is" : "zones are"} pinned to it.` : "") : on ? `${on} ${on === 1 ? "zone" : "zones"} can use it.` : "No zone can use it yet."}
      </p>
    </section>
  );
}
