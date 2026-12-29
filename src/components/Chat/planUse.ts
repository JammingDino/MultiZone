import { useApp } from "@/store/app";
import { resolveBaseProvider } from "@/lib/baseZone";
import type { PlanWindow } from "@/lib/types";
import { useToday } from "@/lib/today";
import { zoneById } from "@/lib/zoneById";

/** "9:01 pm" today, "Thu 9:01 pm" any other day; `s` is in seconds. */
export function resetAt(s: number | undefined): string {
  if (!s) return "unknown";
  const d = new Date(s * 1000);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? time : `${d.toLocaleDateString([], { weekday: "short" })} ${time}`;
}

const pct = (x?: PlanWindow) => Math.round((x?.utilization ?? 0) * 100);

export interface PlanUse {
  /** The provider the chat runs on, for the tooltip. */
  name: string;
  windows: { label: string; short: string; pct: number; resetsAt?: number }[];
  /** Either window at 90% or more, or the plan refusing requests. */
  warn: boolean;
}

/**
 * The plan's 5-hour and weekly use (0.23.0) for a chat whose provider is a CLI
 * that reports it (Claude Code); null otherwise. Since the 3 Dec review it sits
 * under the context meter — in its tooltip and the Context section, and beside
 * the ring only from 90% — rather than as a chip of its own in the header.
 */
export function usePlanUse(chatId: string): PlanUse | null {
  useToday(); // the time of a reset is another one in another time zone
  const usage = useApp((s) => s.planUsage);
  const provider = useApp((s) => {
    const zone = zoneById(s, s.chats.find((c) => c.id === chatId)?.zoneId);
    const own = zone?.providerId ? s.providers.find((p) => p.id === zone.providerId) : null;
    return own ?? resolveBaseProvider(s.providers, s.zones, s.appSettings.baseZoneId);
  });
  const url = provider?.baseUrl.toLowerCase() ?? "";
  if (!url.startsWith("cli://")) return null;
  const info = usage[url.slice("cli://".length).replace(/\/+$/, "")];
  const w = info?.unifiedWindows;
  if (!w || (!w.five_hour && !w.seven_day)) return null;
  return {
    name: provider?.name ?? "CLI",
    windows: [
      { label: "5-hour", short: "5h", pct: pct(w.five_hour), resetsAt: w.five_hour?.resetsAt },
      { label: "Weekly", short: "wk", pct: pct(w.seven_day), resetsAt: w.seven_day?.resetsAt },
    ],
    warn: pct(w.five_hour) >= 90 || pct(w.seven_day) >= 90 || info.status === "rejected",
  };
}

/** The tooltip's lines: "Plan use (Claude Code)", then one per window. */
export const planUseLines = (p: PlanUse) => [
  `Plan use (${p.name})`,
  ...p.windows.map((w) => `${w.label}: ${w.pct}%, resets ${resetAt(w.resetsAt)}`),
];
