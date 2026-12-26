import { useEffect, useState } from "react";
import { create } from "zustand";
import { MoonStar, Undo2, X } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import type { ScheduledRun, UsageNudge as Nudge } from "@/lib/types";
import { atTime } from "@/lib/automationRows";
import { SettingSelect } from "./controls";

/** The run the nudge just set up, so Automations can point at it and offer Undo. */
export const useNudgeRun = create<{ run: ScheduledRun | null }>(() => ({ run: null }));

/** Every CLI's unused-plan nudge; `nonce` refetches. */
export function useUsageNudges(nonce = 0): Nudge[] {
  const [nudges, setNudges] = useState<Nudge[]>([]);
  useEffect(() => {
    api.usageTrends()
      .then((t) => setNudges(Object.values(t).flatMap((c) => (c.nudge ? [c.nudge] : []))))
      .catch(() => setNudges([]));
  }, [nonce]);
  return nudges;
}

/**
 * "Your plan is going unused" (0.23.3, BL3): on Settings → Usage and atop
 * Automations, never a notification. Set up posts the suggested daily run with
 * the picked prompt and opens Automations on it; not this week snoozes it until
 * the weekly reset. Runs it sets up wait like any other above planUsagePauseAt.
 */
export function UsageNudgeCard({ nudge, onChange }: { nudge: Nudge; onChange: () => void }) {
  const setSettingsTab = useApp((s) => s.setSettingsTab);
  const [pick, setPick] = useState(0);
  const [busy, setBusy] = useState(false);

  async function setUp() {
    setBusy(true);
    try {
      const run = await api.upsertScheduledRun({ ...nudge.suggestedRun, prompt: nudge.templates[pick]?.prompt ?? nudge.suggestedRun.prompt });
      useNudgeRun.setState({ run });
      setSettingsTab("automations");
      onChange();
    } catch (e) {
      reportError("Couldn't set up the run")(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div data-usage-nudge={nudge.cli} className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 p-3">
      <div className="flex items-start gap-2">
        <MoonStar size={15} className="mt-0.5 shrink-0 text-[var(--color-accent)]" />
        <div className="min-w-0 flex-1 text-sm">{nudge.sentence}</div>
        <button
          title="Not this week"
          aria-label="Not this week"
          onClick={() => api.usageNudgeDismiss(nudge.cli).then(onChange).catch(reportError("Couldn't dismiss it"))}
          className="rounded p-0.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
        >
          <X size={14} />
        </button>
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-2 pl-6">
        <SettingSelect value={String(pick)} onChange={(v) => setPick(Number(v))} className="min-w-[14rem]">
          {nudge.templates.map((t, i) => <option key={t.name} value={i}>{t.name}</option>)}
        </SettingSelect>
        <button onClick={setUp} disabled={busy} className="rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-sm text-[var(--color-on-accent)] disabled:opacity-50">
          Set up daily at {atTime(nudge.timeOfDay)}
        </button>
      </div>
      <div className="mt-1.5 pl-6 text-2xs text-[var(--color-text-muted)]">“{nudge.templates[pick]?.prompt}”</div>
    </div>
  );
}

/** Atop Automations: the run just set up from the nudge with Undo, else the nudge itself. */
export function PlanNudge() {
  const run = useNudgeRun((s) => s.run);
  const [nonce, setNonce] = useState(0);
  const nudges = useUsageNudges(nonce);
  const on = useApp((s) => s.appSettings.usageNudge);
  if (run) {
    return (
      <div className="flex items-center gap-2 rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 px-3 py-2 text-xs">
        <MoonStar size={13} className="shrink-0 text-[var(--color-accent)]" />
        <span className="min-w-0 flex-1">Set up “{run.name}”, daily at {atTime(run.timeOfDay)}. It's highlighted below.</span>
        <button
          onClick={() =>
            api.deleteScheduledRun(run.id)
              .then(() => { useNudgeRun.setState({ run: null }); setNonce((n) => n + 1); })
              .catch(reportError("Couldn't undo it"))
          }
          className="flex items-center gap-1 rounded px-1.5 py-0.5 text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)]"
        >
          <Undo2 size={12} /> Undo
        </button>
        <button aria-label="Close" onClick={() => useNudgeRun.setState({ run: null })} className="rounded p-0.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">
          <X size={12} />
        </button>
      </div>
    );
  }
  if (!on || nudges.length === 0) return null;
  return <UsageNudgeCard nudge={nudges[0]} onChange={() => setNonce((n) => n + 1)} />;
}
