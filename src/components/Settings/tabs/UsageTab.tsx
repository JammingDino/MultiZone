import { useEffect, useMemo, useState } from "react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ToggleRow } from "@/components/common/Toggle";
import { NumberField } from "../controls";
import { formatTokens } from "@/lib/format";
import { ChartBlock } from "@/components/Renderers/ChartBlock";
import type { ChartData } from "@/lib/chart";
import type { UsageDay, UsageHistory, UsageTrends } from "@/lib/types";
import { UsageNudgeCard } from "../UsageNudge";

const CLI_LABELS: Record<string, string> = { claude: "Claude Code", codex: "Codex" };
const DAY_MS = 86_400_000;
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const pct = (x: number) => Math.round(x * 1000) / 10;

/** The local `YYYY-MM-DD` of `ms`, as the server keys `usage_daily`. */
function dayKey(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** The last `n` days, oldest first. */
const lastDays = (n: number) => Array.from({ length: n }, (_, i) => dayKey(Date.now() - (n - 1 - i) * DAY_MS));

const short = (day: string) => day.slice(5);

/** The four plan charts for one CLI: weekly use over 4 weeks, this week's 5-hour windows, by weekday, by hour. */
function planCharts(plan: UsageHistory["plans"][string] | undefined, t: UsageTrends[string]): ChartData[] {
  const days = lastDays(28);
  // The day's last weekly reading, carried over days with no turns while its week runs.
  const lastOfDay = new Map<string, { u: number; resetsAt: number }>();
  for (const s of plan?.samples ?? []) {
    if (s.window === "seven_day") lastOfDay.set(dayKey(s.seenAt), { u: s.utilization, resetsAt: s.resetsAt });
  }
  let carried: { u: number; resetsAt: number } | undefined;
  const weekly = days.map((d) => {
    carried = lastOfDay.get(d) ?? (carried && new Date(`${d}T00:00`).getTime() < carried.resetsAt * 1000 ? carried : undefined);
    return carried ? pct(carried.u) : null;
  });
  const weekStart = t.weekly ? t.weekly.resetsAt * 1000 - 7 * DAY_MS : Date.now() - 7 * DAY_MS;
  const windows = (plan?.windows ?? []).filter((w) => w.window === "five_hour" && w.resetsAt * 1000 > weekStart);
  const opened = (w: { resetsAt: number }) =>
    new Date(w.resetsAt * 1000 - 5 * 3_600_000).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
  return [
    {
      type: "line", title: "Weekly use, last 4 weeks", unit: "%", labels: days.map(short),
      series: [{ name: "Weekly use at the end of the day", values: weekly }],
    },
    {
      type: "bar", title: "This week's 5-hour windows", unit: "%",
      labels: windows.map((w) => `${opened(w)}${w.hitLimit ? " (limit)" : ""}`),
      series: [{ name: "Peak use", values: windows.map((w) => pct(w.peak)) }],
    },
    { type: "bar", title: "Weekly use by weekday", unit: "%", labels: WEEKDAYS, series: [{ name: "Rise in weekly use", values: t.byWeekday.map(pct) }] },
    {
      type: "bar", title: "Weekly use by hour", unit: "%", labels: t.byHour.map((_, h) => String(h).padStart(2, "0")),
      series: [{ name: "Rise in weekly use", values: t.byHour.map(pct) }],
    },
  ];
}

/** Tokens (input + output) per day for the last 30 days, one stacked series per provider. */
function tokensChart(daily: UsageDay[]): ChartData {
  const days = lastDays(30);
  const providers = [...new Set(daily.map((d) => d.providerName ?? d.providerId))];
  return {
    type: "bar", stacked: true, title: "Tokens per day by provider", labels: days.map(short),
    series: providers.map((p) => ({
      name: p,
      values: days.map((day) =>
        daily.filter((d) => d.day === day && (d.providerName ?? d.providerId) === p).reduce((n, d) => n + d.inputTokens + d.outputTokens, 0),
      ),
    })),
  };
}

/**
 * Settings → Usage (0.23.3, BL3): the plan trends in words and charts, the
 * unused-plan nudge, and tokens per day. Also a main-column tab
 * (`@settings:usage`).
 */
export function UsageTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [trends, setTrends] = useState<UsageTrends | null>(null);
  const [history, setHistory] = useState<UsageHistory | null>(null);
  const [nonce, setNonce] = useState(0);

  useEffect(() => {
    api.usageTrends().then(setTrends).catch(() => setTrends({}));
    api.usageHistory(30).then(setHistory).catch(() => setHistory({ since: null, plans: {}, daily: [] }));
  }, [nonce]);
  const spend = useMemo(() => (history?.daily.length ? tokensChart(history.daily) : null), [history]);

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
              {t.nudge && appSettings.usageNudge && (
                <div className="mt-3"><UsageNudgeCard nudge={t.nudge} onChange={() => setNonce((n) => n + 1)} /></div>
              )}
              <div className="mt-2 grid gap-x-3 lg:grid-cols-2">
                {planCharts(history?.plans[cli], t).map((c) => <ChartBlock key={c.title} data={c} />)}
              </div>
            </div>
          ))
        )}
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Tokens by day</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">The last 30 days, per provider, zone and model.</p>
        {spend && <ChartBlock data={spend} />}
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
          <ToggleRow
            label="Say when the plan is going unused"
            description="On this page and atop Schedules only, with a one-click night run. Never a notification."
            checked={appSettings.usageNudge}
            onChange={(v) => setAppSettings({ usageNudge: v })}
          />
          <div className="flex items-center gap-3">
            <NumberField
              value={appSettings.usageNudgeUnusedPct}
              min={1}
              max={100}
              onCommit={(usageNudgeUnusedPct) => setAppSettings({ usageNudgeUnusedPct })}
            />
            <span className="text-xs text-[var(--color-text-muted)]">% of the weekly plan projected unused before it says so</span>
          </div>
        </div>
      </section>
    </div>
  );
}
