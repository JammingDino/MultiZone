import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ToggleRow } from "@/components/common/Toggle";
import { NumberField } from "../controls";
import { formatTokens } from "@/lib/format";
import type { UsageHistory, UsageTrends } from "@/lib/types";

const CLI_LABELS: Record<string, string> = { claude: "Claude Code", codex: "Codex" };

/**
 * Settings → Usage (0.23.3, BL3 phase A): the plan trends in words and tokens
 * per day. Also a main-column tab (`@settings:usage`). Charts, prices and the
 * unused-plan nudge are phase B.
 */
export function UsageTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [trends, setTrends] = useState<UsageTrends | null>(null);
  const [history, setHistory] = useState<UsageHistory | null>(null);

  useEffect(() => {
    api.usageTrends().then(setTrends).catch(() => setTrends({}));
    api.usageHistory(30).then(setHistory).catch(() => setHistory({ since: null, plans: {}, daily: [] }));
  }, []);

  const clis = Object.entries(trends ?? {});
  const days = [...(history?.daily ?? [])].reverse();

  return (
    <div className="flex flex-col gap-8">
      <section>
        <h3 className="mb-1 text-sm font-medium">Plans</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The 5-hour and weekly use Claude Code reports on each turn, kept over time.
          {history?.since && ` Collecting since ${history.since}.`}
        </p>
        {trends === null ? null : clis.length === 0 ? (
          <p className="text-xs text-[var(--color-text-muted)]">No plan use seen yet: it appears after a turn on a Claude Code zone.</p>
        ) : (
          clis.map(([cli, t]) => (
            <div key={cli} className="mb-3">
              <div className="mb-1 text-xs font-medium">{CLI_LABELS[cli] ?? cli}</div>
              <ul className="flex flex-col gap-1 text-xs text-[var(--color-text-muted)]">
                {t.sentences.length === 0 ? <li>Not enough seen yet for a trend.</li> : t.sentences.map((s) => <li key={s}>{s}</li>)}
              </ul>
            </div>
          ))
        )}
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Tokens by day</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">The last 30 days, per provider, zone and model.</p>
        {!history ? null : days.length === 0 ? (
          <p className="text-xs text-[var(--color-text-muted)]">Nothing recorded yet.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-xs tabular-nums">
              <thead className="text-left text-[var(--color-text-muted)]">
                <tr>
                  {["Day", "Provider", "Zone", "Model", "Requests", "Input", "Cached", "Output"].map((h, i) => (
                    <th key={h} className={`border-b border-[var(--color-border)] px-2 py-1 font-normal ${i >= 4 ? "text-right" : ""}`}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {days.map((d) => (
                  <tr key={`${d.day}|${d.providerId}|${d.zoneId}|${d.model}`} className="border-b border-[var(--color-border)]/50">
                    <td className="px-2 py-1">{d.day}</td>
                    <td className="px-2 py-1">{d.providerName ?? d.providerId}</td>
                    <td className="px-2 py-1">{d.zoneName ?? (d.zoneId ? d.zoneId : "None")}</td>
                    <td className="px-2 py-1">{d.model}</td>
                    <td className="px-2 py-1 text-right">{d.requests}</td>
                    <td className="px-2 py-1 text-right">{formatTokens(d.inputTokens)}</td>
                    <td className="px-2 py-1 text-right">{formatTokens(d.cachedInputTokens)}</td>
                    <td className="px-2 py-1 text-right">{formatTokens(d.outputTokens)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Usage history</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Read off the reports the app already gets; the plan is never probed. Kept on this computer only.
        </p>
        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Keep usage history"
            description="Plan use over time and tokens per day, for this page and the API."
            checked={appSettings.usageHistory}
            onChange={(v) => setAppSettings({ usageHistory: v })}
          />
          <div className="flex items-center gap-3">
            <NumberField
              value={appSettings.usageRetentionDays}
              min={1}
              max={366}
              onCommit={(usageRetentionDays) => setAppSettings({ usageRetentionDays })}
            />
            <span className="text-xs text-[var(--color-text-muted)]">days kept</span>
          </div>
        </div>
      </section>
    </div>
  );
}
