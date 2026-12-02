import { useApp } from "@/store/app";
import { resolveBaseProvider } from "@/lib/baseZone";
import type { PlanWindow } from "@/lib/types";

/** "9:01 pm" today, "Thu 9:01 pm" any other day; `s` is in seconds. */
function resetAt(s: number | undefined): string {
  if (!s) return "unknown";
  const d = new Date(s * 1000);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? time : `${d.toLocaleDateString([], { weekday: "short" })} ${time}`;
}

/**
 * The plan's 5-hour and weekly use, beside the zone picker (0.23.0), for a
 * chat whose provider is a CLI that reports it (Claude Code). Amber from 90%.
 */
export function PlanUsageMeter({ chatId }: { chatId: string }) {
  const usage = useApp((s) => s.planUsage);
  const provider = useApp((s) => {
    const zone = s.zones.find((z) => z.id === s.chats.find((c) => c.id === chatId)?.zoneId);
    const own = zone?.providerId ? s.providers.find((p) => p.id === zone.providerId) : null;
    return own ?? resolveBaseProvider(s.providers, s.zones, s.appSettings.baseZoneId);
  });
  const url = provider?.baseUrl.toLowerCase() ?? "";
  if (!url.startsWith("cli://")) return null;
  const info = usage[url.slice("cli://".length).replace(/\/+$/, "")];
  const w = info?.unifiedWindows;
  if (!w || (!w.five_hour && !w.seven_day)) return null;

  const pct = (x?: PlanWindow) => Math.round((x?.utilization ?? 0) * 100);
  const warn = pct(w.five_hour) >= 90 || pct(w.seven_day) >= 90 || info.status === "rejected";
  return (
    <span
      data-testid="plan-usage"
      className="shrink-0 rounded px-1.5 py-0.5 font-mono text-xs tabular-nums"
      style={{ color: warn ? "#f59e0b" : "var(--color-text-muted)" }}
      title={`Plan use (${provider?.name ?? "CLI"})\n5-hour: ${pct(w.five_hour)}%, resets ${resetAt(w.five_hour?.resetsAt)}\nWeekly: ${pct(w.seven_day)}%, resets ${resetAt(w.seven_day?.resetsAt)}`}
    >
      5h {pct(w.five_hour)}% · wk {pct(w.seven_day)}%
    </span>
  );
}
