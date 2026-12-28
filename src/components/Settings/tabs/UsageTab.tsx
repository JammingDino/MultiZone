import { usageMoney } from "@/lib/format";
import { useEffect, useMemo, useState } from "react";
import { Sparkles } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ToggleRow } from "@/components/common/Toggle";
import { NumberField } from "../controls";
import { formatTokens } from "@/lib/format";
import { ChartBlock } from "@/components/Renderers/ChartBlock";
import type { ChartData } from "@/lib/chart";
import type { LifetimeUsage, ModelPrice, ProjectUsage, UsageDay, UsageHistory, UsageTrends } from "@/lib/types";
import { UsageNudgeCard } from "../UsageNudge";
import { dayKey, lastDays, noonOf, projection } from "@/lib/usagePace";
import { useToday } from "@/lib/today";
import { reportError } from "@/lib/reportError";
import { ErrorNote } from "@/components/common/ErrorNote";

const CLI_LABELS: Record<string, string> = { claude: "Claude Code", codex: "Codex" };
const DAY_MS = 86_400_000;
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const pct = (x: number) => Math.round(x * 1000) / 10;

/** "7 Nov": a day the axis and the table can both print. */
const short = (day: string) => new Date(`${day}T00:00`).toLocaleDateString([], { day: "numeric", month: "short" });

/** The plan charts for one CLI: weekly use over 4 weeks with the week projected, use per day with its average, this week's 5-hour windows, by weekday, by hour. */
function planCharts(plan: UsageHistory["plans"][string] | undefined, t: UsageTrends[string]): ChartData[] {
  const ahead = projection(t);
  const days = [...lastDays(28), ...ahead.slice(1).map((p) => p.day)];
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
  const projected = new Map(ahead.map((p) => [p.day, p.pct]));
  const perDay = t.daily ?? [];
  return [
    {
      type: "line", title: "Weekly use, last 4 weeks", unit: "%", zero: true, labels: days.map(short),
      series: [
        { name: "Weekly use at the end of the day", values: weekly.map((v, i) => (i < 28 ? v : null)) },
        ...(ahead.length ? [{ name: "Projected at the daily average", values: days.map((d) => projected.get(d) ?? null) }] : []),
      ],
    },
    {
      type: "line", title: "Weekly use per day", unit: "%", zero: true, labels: perDay.map((d) => short(d.day)),
      series: [
        { name: "Rise that day", values: perDay.map((d) => d.pct) },
        { name: "Daily average", values: perDay.map((d) => d.avgPct) },
      ],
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

/** Tokens (input + output) per day for the last 30 days, one stacked series per provider. Days before the first use are left off, down to a week. */
function tokensChart({ daily, today }: UsageHistory): ChartData {
  const all = lastDays(30, noonOf(today));
  const first = all.findIndex((day) => daily.some((d) => d.day === day));
  const days = all.slice(Math.min(first < 0 ? 0 : first, 23));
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


function Headline({ label, value, hint }: { label: string; value: string; hint: string }) {
  return (
    <div className="min-w-0">
      <div className="text-2xs text-[var(--color-text-muted)]">{label}</div>
      <div className="text-lg font-semibold tabular-nums">{value}</div>
      <div className="text-2xs text-[var(--color-text-muted)]">{hint}</div>
    </div>
  );
}

/** Today, the last week and the last 30 days, before any chart or table. */
function Sums({ of: { daily, today } }: { of: UsageHistory }) {
  return (
    <div data-usage-sums className="mb-3 grid max-w-xl grid-cols-3 gap-3">
      {([["Today", 1], ["Last 7 days", 7], ["Last 30 days", 30]] as const).map(([label, n]) => {
        const from = lastDays(n, noonOf(today))[0], rows = daily.filter((d) => d.day >= from);
        const sum = (of: (d: UsageDay) => number) => rows.reduce((t, d) => t + of(d), 0);
        const requests = sum((d) => d.requests), cost = sum((d) => d.cost ?? 0), unpriced = rows.some((d) => d.cost === null);
        return (
          <Headline key={label} label={label} value={formatTokens(sum((d) => d.inputTokens + d.outputTokens))}
            hint={`tokens · ${requests} request${requests === 1 ? "" : "s"}${cost || (requests && !unpriced) ? ` · ${usageMoney(cost)}${unpriced ? "+" : ""}` : ""}`} />
        );
      })}
    </div>
  );
}

/** A chart with nothing in it yet (no windows this week, a CLI that reports no limits) isn't drawn. */
const hasData = (c: ChartData) => c.series.some((s) => s.values.some((v) => v !== null && v > 0));

/** Marks the row of a zone that is gone: one each, told apart by its id. */
const DELETED = "deleted:";

/** Tokens and cost over the 30 days, one row per zone or model, busiest first. */
function TotalsTable({ title, rows, keyOf, priced, onPriced }: {
  title: string;
  rows: UsageDay[];
  keyOf: (d: UsageDay) => string;
  priced?: boolean;
  onPriced?: () => void;
}) {
  const groups = new Map<string, { requests: number; input: number; cached: number; writes: number; writes1h: number; output: number; cost: number; unpriced: number }>();
  for (const d of rows) {
    const g = groups.get(keyOf(d)) ?? { requests: 0, input: 0, cached: 0, writes: 0, writes1h: 0, output: 0, cost: 0, unpriced: 0 };
    g.requests += d.requests;
    g.input += d.inputTokens;
    g.cached += d.cachedInputTokens;
    // cacheWriteTokens counts both lengths; the hour's are also in cacheWrite1hTokens.
    g.writes += d.cacheWriteTokens ?? 0;
    g.writes1h += d.cacheWrite1hTokens ?? 0;
    g.output += d.outputTokens;
    if (d.cost === null) g.unpriced++;
    else g.cost += d.cost;
    groups.set(keyOf(d), g);
  }
  const sorted = [...groups].sort((a, b) => b[1].input + b[1].output - (a[1].input + a[1].output));
  const heads = [title.replace("By ", "").replace(/^./, (c) => c.toUpperCase()), "Requests", "Input", "Cached", "Cache writes", "Output", "Cost", ...(priced ? ["Price, $ per 1M tokens"] : [])];
  return (
    <div className="mt-4">
      <div className="mb-1 text-xs font-medium">{title}</div>
      <div className="mz-totals overflow-x-auto rounded-md border border-[var(--color-border)]">
      <table className="w-full text-xs tabular-nums">
        <thead className="text-left text-[var(--color-text-muted)]">
          <tr>{heads.map((h, i) => <th key={h} className={`border-b border-[var(--color-border)] px-2 py-1 font-normal ${i >= 1 && i <= 6 ? "text-right" : ""}`}>{h}</th>)}</tr>
        </thead>
        <tbody>
          {sorted.map(([key, g]) => (
            <tr key={key} className="border-b border-[var(--color-border)]/50 last:border-b-0">
              <td className="px-2 py-1">
                {key.startsWith(DELETED) ? <span title={key.slice(DELETED.length)}>Deleted zone</span> : key}
                {priced && <ZoneLinks zones={[...new Map(rows.filter((d) => keyOf(d) === key && d.zoneId && d.zoneName).map((d) => [d.zoneId, d.zoneName!]))]} />}
              </td>
              <td className="px-2 py-1 text-right">{g.requests}</td>
              <td className="px-2 py-1 text-right">{formatTokens(g.input)}</td>
              <td className="px-2 py-1 text-right">{formatTokens(g.cached)}</td>
              <td className="px-2 py-1 text-right" title={`Kept 5 minutes: ${formatTokens(g.writes - g.writes1h)} · kept an hour: ${formatTokens(g.writes1h)}`}>
                {formatTokens(g.writes)}
              </td>
              <td className="px-2 py-1 text-right">{formatTokens(g.output)}</td>
              <td className="px-2 py-1 text-right" title={g.unpriced && g.cost ? "Some days have no price or reported cost" : undefined}>
                {g.unpriced && !g.cost ? "—" : `${usageMoney(g.cost)}${g.unpriced ? "+" : ""}`}
              </td>
              {priced && <td className="px-2 py-1"><PriceCell model={key} onSaved={onPriced} /></td>}
            </tr>
          ))}
        </tbody>
      </table>
      </div>
    </div>
  );
}

/** The zones that ran a model, each a link to its editor, where the same price can be set. */
function ZoneLinks({ zones }: { zones: [string, string][] }) {
  const openZoneEditor = useApp((s) => s.openZoneEditor);
  if (!zones.length) return null;
  return (
    <div className="text-2xs text-[var(--color-text-muted)]">
      Zones:{" "}
      {zones.slice(0, 4).map(([id, name], i) => (
        <span key={id}>
          {i > 0 && ", "}
          <button data-zone-link="" onClick={() => openZoneEditor(id)} className="text-[var(--color-accent)] hover:underline">{name}</button>
        </span>
      ))}
      {zones.length > 4 && ` +${zones.length - 4}`}
    </div>
  );
}

/** A model's price, edited in place: input, cached input and output, dollars per million tokens. Clearing it removes it. */
export function PriceCell({ model, onSaved }: { model: string; onSaved?: () => void }) {
  const prices = useApp((s) => s.appSettings.modelPrices) ?? {};
  const setAppSettings = useApp((s) => s.setAppSettings);
  const price = prices[model];
  const [draft, setDraft] = useState<string[] | null>(null);
  const [bad, setBad] = useState(false);
  const field = "w-16 rounded border bg-[var(--color-panel)] px-1 py-0.5 text-right outline-none focus:border-[var(--color-accent)]";
  if (!draft) {
    return (
      <button
        onClick={() => setDraft([price?.input, price?.cachedInput, price?.output].map((n) => (n === undefined ? "" : String(n))))}
        className="mz-hit text-[var(--color-accent)] hover:underline"
      >
        {price ? `${price.input} · ${price.cachedInput ?? price.input} · ${price.output}` : "Add price"}
      </button>
    );
  }
  async function save() {
    const [input, cachedInput, output] = draft!.map((v) => (v.trim() === "" ? undefined : Number(v)));
    const valid = input !== undefined && output !== undefined && [input, output, cachedInput ?? 0].every((n) => Number.isFinite(n) && n >= 0);
    // Only all three cleared removes the price; a typo ("1,5", a blank output) stays open to fix.
    if (!valid && draft!.some((v) => v.trim() !== "")) return setBad(true);
    await setAppSettings(({ modelPrices }) => {
      const { [model]: old, ...others } = modelPrices ?? {};
      // Cache-write prices aren't edited here; an edit keeps any the API set (an undefined field isn't saved).
      const next: Record<string, ModelPrice> = valid ? { ...others, [model]: { ...old, input: input!, output: output!, cachedInput } } : others;
      return { modelPrices: next };
    });
    const now = useApp.getState().appSettings.modelPrices?.[model];
    if (now?.input !== input || now?.output !== output) return; // refused, and said so: what was typed stays to save again
    setBad(false);
    setDraft(null);
    onSaved?.();
  }
  return (
    <span className="flex flex-wrap items-center gap-1">
      {["input", "cached", "output"].map((label, i) => (
        <input
          key={label}
          aria-label={`${label} price`}
          placeholder={label}
          inputMode="decimal"
          aria-invalid={bad}
          className={`${field} ${bad ? "border-red-500" : "border-[var(--color-border)]"}`}
          value={draft[i]}
          onChange={(e) => setDraft(draft.map((v, j) => (j === i ? e.target.value : v)))}
          onKeyDown={(e) => e.key === "Enter" && save()}
        />
      ))}
      <button onClick={save} className="rounded px-1.5 py-0.5 text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)]">Save</button>
      <button onClick={() => { setDraft(null); setBad(false); }} className="rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
      {bad && <span role="alert" className="w-full text-red-500">Numbers of 0 or more; input and output are required.</span>}
    </span>
  );
}

/** The Monday that starts `day`'s week, as a day key. */
function weekOf(day: string): string {
  const d = new Date(`${day}T00:00`);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return dayKey(d.getTime());
}

/** Rises in each CLI's weekly use, summed per period (`periodOf` a day key). Falls at a reset are not use. */
function planRises(plans: UsageHistory["plans"], periodOf: (day: string) => string): Map<string, Record<string, number>> {
  const out = new Map<string, Record<string, number>>();
  for (const [cli, plan] of Object.entries(plans)) {
    const weekly = plan.samples.filter((s) => s.window === "seven_day");
    for (let i = 1; i < weekly.length; i++) {
      const [a, b] = [weekly[i - 1], weekly[i]];
      const rise = b.utilization - (a.resetsAt === b.resetsAt ? a.utilization : 0);
      if (rise <= 0) continue;
      const key = periodOf(dayKey(b.seenAt));
      const row = out.get(key) ?? {};
      row[cli] = (row[cli] ?? 0) + rise;
      out.set(key, row);
    }
  }
  return out;
}

/** All time, from every chat's running total: the cache writes start at 0.23.2, so older chats aren't in them. */
function AllTime({ lifetime: l }: { lifetime: LifetimeUsage }) {
  const writes = l.cacheWriteTokens === null ? "—" : formatTokens(l.cacheWriteTokens);
  return (
    <p data-usage-all-time className="mt-3 text-xs text-[var(--color-text-muted)]">
      All time: {formatTokens(l.spent.inputTokens)} input, {formatTokens(l.spent.cachedInputTokens)} cached,{" "}
      <span title="Counted since 0.23.2">
        {writes} cache writes{l.cacheWrite1hTokens ? ` (${formatTokens(l.cacheWrite1hTokens)} kept an hour)` : ""}
      </span>
      , {formatTokens(l.spent.outputTokens)} output, across {l.chats} chat{l.chats === 1 ? "" : "s"}{l.deletedChats > 0 ? ", including deleted chats" : ""}.
    </p>
  );
}

interface Totals { requests: number; tokens: number; cost: number; unpriced: boolean }
const costText = (t: Totals) => (t.unpriced && !t.cost ? "—" : `${usageMoney(t.cost)}${t.unpriced ? "+" : ""}`);

/**
 * Per day or week: the plan use it took, then each provider and model with
 * its tokens, its share of the period's tokens, and its cost. Newest first.
 */
function PeriodTable({ daily, plans }: { daily: UsageDay[]; plans: UsageHistory["plans"] }) {
  const [by, setBy] = useState<"day" | "week">("day");
  const periodOf = by === "day" ? (d: string) => d : weekOf;
  const rows = useMemo(() => {
    const periods = new Map<string, { total: Totals; models: Map<string, Totals> }>();
    const add = (t: Totals, d: UsageDay) => {
      t.requests += d.requests;
      t.tokens += d.inputTokens + d.outputTokens;
      if (d.cost === null) t.unpriced = true;
      else t.cost += d.cost;
    };
    const blank = (): Totals => ({ requests: 0, tokens: 0, cost: 0, unpriced: false });
    for (const d of daily) {
      const p = periods.get(periodOf(d.day)) ?? { total: blank(), models: new Map() };
      const name = `${d.providerName ?? d.providerId} · ${d.model}`;
      const m = p.models.get(name) ?? blank();
      add(m, d);
      add(p.total, d);
      p.models.set(name, m);
      periods.set(periodOf(d.day), p);
    }
    const rises = planRises(plans, periodOf);
    const keys = [...new Set([...periods.keys(), ...rises.keys()])].sort().reverse();
    return keys.map((key) => ({ key, rise: rises.get(key) ?? {}, ...(periods.get(key) ?? { total: blank(), models: new Map<string, Totals>() }) }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [daily, plans, by]);

  const tab = (v: "day" | "week", label: string) => (
    <button
      onClick={() => setBy(v)}
      aria-pressed={by === v}
      className={`rounded px-2 py-0.5 ${by === v ? "bg-[var(--color-panel-hover)] text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}
    >
      {label}
    </button>
  );
  const cell = "px-2 py-1.5 text-right";
  const onPlan = Object.keys(plans).length > 0; // no plan, no column of dashes
  return (
    <div className="mt-4">
      <div className="mb-1 flex items-center justify-between">
        <div className="text-xs font-medium">By {by}</div>
        <div className="flex gap-0.5 rounded-md border border-[var(--color-border)] p-0.5 text-xs">{tab("day", "Day")}{tab("week", "Week")}</div>
      </div>
      <div className="max-h-96 overflow-auto rounded-md border border-[var(--color-border)]">
        <table className="w-full text-xs tabular-nums">
          <thead className="sticky top-0 z-[1] bg-[var(--color-panel)] text-left text-[var(--color-text-muted)]">
            <tr>
              {["", ...(onPlan ? ["Plan use"] : []), "Requests", "Tokens", "Share", "Cost"].map((h, i) => (
                <th key={h || i} className={`border-b border-[var(--color-border)] px-2 py-1.5 font-normal ${i ? "text-right" : ""}`}
                  title={h === "Plan use" ? "How much the weekly plan rose this period" : undefined}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ key, rise, total, models }) => (
              <PeriodRows key={key} label={by === "day" ? short(key) : `Week of ${short(key)}`} rise={rise} total={total} models={models} cell={cell} onPlan={onPlan} />
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function PeriodRows({ label, rise, total, models, cell, onPlan }: { onPlan: boolean; label: string; rise: Record<string, number>; total: Totals; models: Map<string, Totals>; cell: string }) {
  const sorted = [...models].sort((a, b) => b[1].tokens - a[1].tokens);
  const plan = Object.entries(rise).map(([cli, r]) => `${Object.keys(rise).length > 1 ? `${CLI_LABELS[cli] ?? cli} ` : ""}+${pct(r)}%`).join(" · ");
  return (
    <>
      <tr className="bg-[var(--color-panel-hover)]/40 font-medium">
        <td className="px-2 py-1.5">{label}</td>
        {onPlan && <td className={cell}>{plan || "—"}</td>}
        <td className={cell}>{total.requests}</td>
        <td className={cell}>{formatTokens(total.tokens)}</td>
        <td className={cell} />
        <td className={cell}>{costText(total)}</td>
      </tr>
      {sorted.map(([name, m]) => {
        const share = total.tokens ? (m.tokens / total.tokens) * 100 : 0;
        return (
          <tr key={name} className="border-b border-[var(--color-border)]/40 text-[var(--color-text-muted)]">
            <td className="py-1 pl-5 pr-2 [overflow-wrap:anywhere] sm:min-w-[10rem]">{name}</td>
            {onPlan && <td className={cell} />}
            <td className={cell}>{m.requests}</td>
            <td className={cell}>{formatTokens(m.tokens)}</td>
            <td className={cell}>
              <span className="inline-flex items-center justify-end gap-1.5">
                <span className="hidden h-1.5 w-12 sm:inline-block overflow-hidden rounded-full bg-[var(--color-border)]">
                  <span className="block h-full rounded-full bg-[var(--color-accent)]" style={{ width: `${share}%` }} />
                </span>
                <span className="w-9 whitespace-nowrap">{Math.round(share)}%</span>
              </span>
            </td>
            <td className={cell}>{costText(m)}</td>
          </tr>
        );
      })}
    </>
  );
}

const RANGES = [["Today", 1], ["7 days", 7], ["30 days", 30], ["All time", null]] as const;

/** What each project's chats used, highest cost first; the rest under "No project". */
function ByProject({ nonce }: { nonce: number }) {
  const [days, setDays] = useState<number | null>(30);
  const [usage, setUsage] = useState<ProjectUsage | null>(null);
  useEffect(() => {
    let live = true;
    api.usageByProject(days).then((u) => { if (live) setUsage(u); }, (e) => {
      if (live) setUsage(null); // not the last range's numbers under this one's name
      reportError("Couldn't read the usage by project")(e);
    });
    return () => { live = false; };
  }, [days, nonce]);
  const short_of = days !== null && usage?.since && usage.since > lastDays(days)[0] ? usage.since : null;
  return (
    <div className="mt-4" data-testid="usage-by-project">
      <div className="mb-1 flex flex-wrap items-center justify-between gap-1">
        <div className="text-xs font-medium">By project</div>
        <div className="flex gap-0.5 rounded-md border border-[var(--color-border)] p-0.5 text-xs">
          {RANGES.map(([label, n]) => (
            <button key={label} onClick={() => setDays(n)} aria-pressed={days === n}
              className={`rounded px-2 py-0.5 coarse:min-h-10 ${days === n ? "bg-[var(--color-panel-hover)] text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
              {label}
            </button>
          ))}
        </div>
      </div>
      {usage && !usage.projects.length ? (
        <p className="text-xs text-[var(--color-text-muted)]">Nothing recorded yet.</p>
      ) : usage && (
        <div className="max-h-96 overflow-auto rounded-md border border-[var(--color-border)]">
          <table className="w-full text-xs tabular-nums">
            <thead className="sticky top-0 bg-[var(--color-panel)] text-left text-[var(--color-text-muted)]">
              <tr>{["Project", "Cost", "Tokens"].map((h, i) => <th key={h} className={`border-b border-[var(--color-border)] px-2 py-1 font-normal ${i ? "text-right" : ""}`}>{h}</th>)}</tr>
            </thead>
            <tbody>
              {usage.projects.map((p) => (
                <tr key={p.projectId ?? ""} className="border-b border-[var(--color-border)]/50 last:border-b-0">
                  <td className="px-2 py-1 [overflow-wrap:anywhere]">{p.name ?? "No project"}</td>
                  <td className="px-2 py-1 text-right" title={p.unpriced && p.cost !== null ? "Some of it has no cost" : undefined}>
                    {p.cost === null ? "—" : `${usageMoney(p.cost)}${p.unpriced ? "+" : ""}`}
                  </td>
                  <td className="px-2 py-1 text-right">{formatTokens(p.tokens)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
        A chat counts under the project it is in now; deleted chats count under No project.
        {days === null ? " For the oldest use (mostly before 0.23.13), All time has only costs the provider reported." : short_of ? ` Counted by project since ${short(short_of)}.` : ""}
      </p>
    </div>
  );
}

/** Where the numbers come from and what each word means. */
function HowItWorks() {
  return (
    <details className="rounded border border-[var(--color-border)] px-3 py-2 text-xs text-[var(--color-text-muted)]">
      <summary className="cursor-pointer text-[var(--color-text)] coarse:py-2">What these numbers mean</summary>
      <ul className="mt-2 flex flex-col gap-1.5">
        <li><b className="font-medium text-[var(--color-text)]">Plan use</b> is what Claude Code and Codex report with each answer; the app never probes your plan.</li>
        <li><b className="font-medium text-[var(--color-text)]">Tokens and cost</b> count the requests the app makes.</li>
        <li><b className="font-medium text-[var(--color-text)]">Daily average</b> is how much of the weekly limit a day uses. Recent days count most.</li>
        <li><b className="font-medium text-[var(--color-text)]">Projected week</b> assumes every day to the reset is average.</li>
        <li><b className="font-medium text-[var(--color-text)]">Headroom</b> is what that leaves of 100% at the reset. It doesn't carry over.</li>
        <li><b className="font-medium text-[var(--color-text)]">A 5-hour window</b> opens with the first message and resets 5 hours later. The week resets at a fixed time.</li>
      </ul>
    </details>
  );
}

/** Opens a new chat in which an agent reviews the plan's use and plans the week around it. */
function ReviewButton() {
  const [busy, setBusy] = useState(false);
  async function review() {
    setBusy(true);
    try {
      const chatId = await api.usageReview();
      const st = useApp.getState();
      await st.refreshChats();
      await st.setActiveChat(chatId);
      st.closeSettings();
    } catch (e) {
      reportError("Couldn't start the usage review")(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <button
      onClick={review}
      disabled={busy}
      title="Start a chat that reviews your plan use and makes a plan"
      className="flex shrink-0 items-center gap-1.5 rounded-md border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10 text-xs hover:bg-[var(--color-panel-hover)] disabled:opacity-50"
    >
      <Sparkles size={13} className="text-[var(--color-accent)]" />
      {busy ? "Starting…" : "Review my usage"}
    </button>
  );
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
  const [lifetime, setLifetime] = useState<LifetimeUsage | null>(null);
  const [nonce, setNonce] = useState(0);
  const today = useToday(); // left open past midnight, "Today" was yesterday
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    setError(null);
    api.usageTrends().then(setTrends).catch(setError);
    api.usageHistory(30).then(setHistory).catch(setError);
    api.lifetimeTokenUsage().then(setLifetime).catch(() => setLifetime(null));
  }, [nonce, today]);
  const spend = useMemo(() => (history?.daily.length ? tokensChart(history) : null), [history]);

  const clis = Object.entries(trends ?? {});
  const days = [...(history?.daily ?? [])].reverse();

  // Nothing in it comes from the numbers, so it is there when they can't be read.
  const keeping = (
    <section>
      <h3 className="mb-1 text-sm font-medium">Usage history</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Kept on your computer only.
      </p>
      <div className="flex flex-col gap-2">
        <ToggleRow
          label="Keep usage history"
          description="Plan use and tokens per day, for this page and the API."
          checked={appSettings.usageHistory}
          onChange={(v) => setAppSettings({ usageHistory: v })}
        />
        <label className="flex items-center gap-3">
          <NumberField
            value={appSettings.usageRetentionDays}
            min={1}
            max={366}
            onCommit={(usageRetentionDays) => setAppSettings({ usageRetentionDays })}
          />
          <span className="text-xs text-[var(--color-text-muted)]">days kept</span>
        </label>
        <ToggleRow
          label="Warn when plan goes unused"
          description="Shown here and on Automations only. Never a notification."
          checked={appSettings.usageNudge}
          onChange={(v) => setAppSettings({ usageNudge: v })}
        />
        <label className="flex items-center gap-3">
          <NumberField
            value={appSettings.usageNudgeUnusedPct}
            min={1}
            max={100}
            onCommit={(usageNudgeUnusedPct) => setAppSettings({ usageNudgeUnusedPct })}
          />
          <span className="text-xs text-[var(--color-text-muted)]">% of the weekly plan projected unused before it says so</span>
        </label>
      </div>
    </section>
  );
  if (error && (!trends || !history)) return (
    <div className="flex flex-col gap-8">
      <ErrorNote error={error} context="Couldn't read your usage" onRetry={() => setNonce((n) => n + 1)} />
      {keeping}
    </div>
  );
  if (!trends || !history) return null; // both are read from this computer: a frame or two, and nothing moves once drawn

  // Plans lead for someone on one; for everyone else what the app used does.
  const plans = (
    <section>
      <div className="mb-1 flex items-start justify-between gap-3">
        <h3 className="text-sm font-medium">Plans</h3>
        <ReviewButton />
      </div>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Claude Code's 5-hour and weekly use, kept over time{history?.since && ` since ${short(history.since)}`}.
      </p>
      {clis.length === 0 ? (
        <p className="text-xs text-[var(--color-text-muted)]">No plan use seen yet: it appears after a turn on a Claude Code zone.</p>
      ) : (
        clis.map(([cli, t]) => (
          <div key={cli} className="mb-3">
            <div className="mb-1 text-xs font-medium">
              {CLI_LABELS[cli] ?? cli}
              {t.weekly && <span className="font-normal text-[var(--color-text-muted)]"> · week resets {new Date(t.weekly.resetsAt * 1000).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}</span>}
            </div>
            {t.dailyAvgPct !== null && t.projectedWeekPct !== null && (
              <div className="mb-2 grid max-w-xl grid-cols-3 gap-3">
                <Headline label="Daily average" value={`${t.dailyAvgPct}%`} hint="of the weekly limit a day; recent days count most" />
                <Headline label="Projected week" value={`${Math.round(t.projectedWeekPct)}%`} hint="if every day to the reset is average" />
                <Headline label="Headroom" value={`${Math.max(0, 100 - Math.round(t.projectedWeekPct))}%`} hint="left for background and scheduled runs" />
              </div>
            )}
            <ul className="flex flex-col gap-1 text-xs text-[var(--color-text-muted)]">
              {t.sentences.length === 0 ? <li>Not enough seen yet for a trend.</li> : t.sentences.map((s) => <li key={s}>{s}</li>)}
            </ul>
            {t.nudge && appSettings.usageNudge && (
              <div className="mt-3"><UsageNudgeCard nudge={t.nudge} onChange={() => setNonce((n) => n + 1)} /></div>
            )}
            <div className="mt-2 grid gap-x-3 lg:grid-cols-2">
              {planCharts(history?.plans[cli], t).filter(hasData).map((c) => <ChartBlock key={c.title} data={c} height={240} />)}
            </div>
          </div>
        ))
      )}
    </section>
  );
  return (
    <div className="flex flex-col gap-8">
      {clis.length > 0 && plans}
      <section data-search="openrouter|price list">
        <h3 className="mb-1 text-sm font-medium">Tokens and cost</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The last 30 days by provider, zone and model. Cost is the provider's figure, else your price, else $0.00 for a model on your own computer or network.
        </p>
        {spend && <Sums of={history} />}
        {spend && <ChartBlock data={spend} height={260} />}
        {days.length === 0 ? (
          <p className="text-xs text-[var(--color-text-muted)]">Nothing recorded yet.</p>
        ) : (
          <>
            <PeriodTable daily={history.daily} plans={history.plans} />
            <TotalsTable title="By zone" rows={days} keyOf={(d) => d.zoneName ?? (d.zoneId ? DELETED + d.zoneId : "Quick chat (no zone)")} />
            <TotalsTable title="By model" rows={days} keyOf={(d) => d.model} priced onPriced={() => setNonce((n) => n + 1)} />
            {lifetime && <AllTime lifetime={lifetime} />}
          </>
        )}
        <ByProject nonce={nonce + today} />
      </section>

      {clis.length === 0 && plans}
      <HowItWorks />

      {keeping}
    </div>
  );
}
