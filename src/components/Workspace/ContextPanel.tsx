import { useState } from "react";
import { ChevronRight, Gauge } from "lucide-react";
import { useApp } from "@/store/app";
import { formatTokens } from "@/lib/format";
import { hitRate, useContextUsage, type ContextUsage } from "@/lib/useContextUsage";
import { ALL_TOOLS, type McpServer, type OverheadPart } from "@/lib/types";
import { humanizeTool, mcpServerName, parseMcpName } from "@/lib/useToolName";
import { CompactControls } from "./CompactControls";
import { FirstRequestButton } from "@/components/Zones/FirstRequest";
import { resetAt, usePlanUse } from "@/components/Chat/planUse";

/**
 * The context readout as bars (0.17.9).
 *
 * The header meter's popover was a column of twenty numbers; the question it
 * answers — *what is the next request made of, and how much of the budget is
 * gone* — is a question of proportion, which a number column makes the reader
 * compute. So: one stacked bar for what the next request carries, one for what
 * has been spent, the limit as the one bar with an end, and the team as bars
 * on a common scale. The numbers are still here, as labels, for anyone who
 * wants them exact.
 *
 * Colour is by entity, in fixed order, and never carries the only meaning: every
 * segment is named in the legend with its value.
 */
export function ContextPanel({ chatId }: { chatId: string }) {
  const u = useContextUsage(chatId, true);
  const setActiveChat = useApp((s) => s.setActiveChat);
  const servers = useApp((s) => s.mcpServers);

  if (u.empty) {
    return (
      <div className="flex flex-col items-start gap-2">
        <div className="flex items-center gap-3">
          <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--color-accent)]/15 text-[var(--color-accent)]"><Gauge size={18} /></span>
          <div>
            <div className="text-[0.9375rem] font-semibold leading-snug">Nothing sent yet</div>
            <div className="text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">The context fills in after the first message.</div>
          </div>
        </div>
        <FirstRequestButton chatId={chatId} />
        <PlanUseSection chatId={chatId} />
      </div>
    );
  }

  const systemTokens = u.current?.systemTokens ?? Math.max(0, u.baseline - (u.current?.toolsTokens ?? 0));
  const toolsTokens = u.current?.toolsTokens ?? 0;
  const composition = [
    { key: "system", label: "Instructions", value: systemTokens, color: "var(--viz-1)" },
    { key: "tools", label: `Tools${u.current ? ` (${u.current.toolCount})` : ""}`, value: toolsTokens, color: "var(--viz-2)" },
    { key: "input", label: "Input (you, files, tools)", value: u.est.inputTokens, color: "var(--viz-3)" },
    { key: "output", label: "Output (answers, thinking)", value: u.est.outputTokens, color: "var(--viz-4)" },
  ];

  const win = u.contextWindow;
  const winPct = u.windowFraction ?? 0;
  const winTone = winPct >= 0.95 ? "var(--color-danger)" : winPct >= 0.8 ? "#f59e0b" : "var(--color-accent)";

  return (
    <div className="flex flex-col gap-3 text-xs">
      {/* ── Window ────────────────────────────────────────────────────── */}
      <div className={CARD}>
        <Heading
          title="Model window"
          right={
            win ? (
              <span className="font-mono" style={{ color: winPct >= 0.8 ? winTone : "var(--color-text)" }}>
                {Math.round(winPct * 100)}%
              </span>
            ) : (
              <span className="font-mono text-[var(--color-text-muted)]">unknown</span>
            )
          }
          sub={u.model ?? undefined}
        />
        {win ? (
          <>
            {/* The one bar with an end: the composition below, on the model's scale. */}
            <div className="flex h-2.5 w-full gap-[2px] overflow-hidden rounded-[0.25rem] bg-[var(--color-border)]" role="img" aria-label="Share of the model's context window in use">
              {composition
                .filter((s) => s.value > 0)
                .map((s) => (
                  <div
                    key={s.key}
                    title={`${s.label}: ${formatTokens(s.value)}`}
                    className="h-full"
                    style={{ width: `${(s.value / win.tokens) * 100}%`, background: s.color, minWidth: 1 }}
                  />
                ))}
            </div>
            <div className="mt-1 flex items-baseline justify-between font-mono text-2xs text-[var(--color-text-muted)]">
              <span>{formatTokens(u.chatTotal)} in use</span>
              <span>{formatTokens(win.tokens)} window</span>
            </div>
            <p className="mt-1 text-2xs leading-relaxed text-[var(--color-text-muted)]" title={WINDOW_SOURCE[win.source]}>
              {winPct >= 0.8 ? "Nearly full. Shorten it below, or start a new chat." : WINDOW_SOURCE_SHORT[win.source]}
            </p>
          </>
        ) : (
          <p className="text-2xs leading-relaxed text-[var(--color-text-muted)]">
            Not known: the provider doesn't say how much this model can hold.
          </p>
        )}
      </div>

      <PlanUseSection chatId={chatId} />

      {/* ── Compact ───────────────────────────────────────────────────── */}
      <div className={CARD}>
        <Heading title="Compact" />
        <CompactControls chatId={chatId} />
      </div>

      {/* ── Next request ──────────────────────────────────────────────── */}
      <div className={CARD}>
        <Heading
          title="Next request"
          right={<span className="font-mono text-[var(--color-text)]">{formatTokens(u.chatTotal)}</span>}
          sub="estimated"
        />
        <StackedBar segments={composition} total={u.chatTotal} />
        <div className="mt-1 text-right"><FirstRequestButton chatId={chatId} /></div>
        <Legend items={composition} total={u.chatTotal} />
        {u.current && (
          <div className="mt-3 flex flex-col gap-1.5 coarse:gap-2">
            <PartRow
              part={{ label: "Instructions", tokens: systemTokens, parts: u.current.overheadParts }}
              max={u.chatTotal}
              color="var(--viz-1)"
            />
            <PartRow
              part={{
                label: `Tools · ${u.current.toolCount}`,
                tokens: toolsTokens,
                parts: u.current.toolParts.map((g) => namedGroup(g, servers)),
              }}
              max={u.chatTotal}
              color="var(--viz-2)"
            />
          </div>
        )}
        {u.est.compacted && (
          <p className="mt-1.5 text-2xs leading-relaxed text-[var(--color-text-muted)]">
            {u.est.compacted.messages} earlier message{u.est.compacted.messages === 1 ? "" : "s"} summed up in a{" "}
            {formatTokens(u.est.compacted.summaryTokens)} summary
            {u.est.compacted.savedTokens >= 0
              ? `, saving ${formatTokens(u.est.compacted.savedTokens)}`
              : `, costing ${formatTokens(-u.est.compacted.savedTokens)}`}{" "}
            of {formatTokens(u.est.compacted.wasTokens)}.
          </p>
        )}
        {u.measuredLast > 0 && (
          <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
            Last request measured by the provider: <span className="font-mono">{formatTokens(u.measuredLast)}</span>
          </p>
        )}
      </div>

      {/* ── Spent ─────────────────────────────────────────────────────── */}
      {u.hasSpend && u.chatSpent && (
        <div className={CARD}>
          <Heading
            title={`Spent${u.spendIsMeasured ? "" : " (part est.)"}`}
            right={<span className="font-mono text-[var(--color-text)]">{formatTokens(u.chatSpent.totalTokens)}</span>}
            sub={`${u.chatSpent.requests} request${u.chatSpent.requests === 1 ? "" : "s"}`}
          />
          <div className="flex flex-col gap-2 coarse:gap-2.5">
            <MiniBar
              label={`Input${u.chatSpent.cachedInputTokens > 0 ? ` · ${formatTokens(u.chatSpent.cachedInputTokens)} cached${hitRate(u.chatSpent)}` : ""}`}
              value={u.chatSpent.inputTokens}
              max={u.chatSpent.totalTokens}
              color="var(--viz-3)"
              fillLabel={
                u.chatSpent.cachedInputTokens > 0
                  ? { fraction: u.chatSpent.cachedInputTokens / Math.max(1, u.chatSpent.inputTokens) }
                  : undefined
              }
            />
            <MiniBar label="Output" value={u.chatSpent.outputTokens} max={u.chatSpent.totalTokens} color="var(--viz-4)" />
          </div>
          {!u.spendIsMeasured && (
            <p className="mt-1 text-2xs text-[var(--color-text-muted)]">Estimated — this provider reports no counts.</p>
          )}
        </div>
      )}

      {/* ── Session limit ─────────────────────────────────────────────── */}
      {u.limitState && (
        <div className={CARD}>
          <Heading
            title="Chat token limit"
            right={
              <span
                className={`font-mono ${
                  u.limitState === "over"
                    ? "text-[var(--color-danger-ink)]"
                    : u.limitState === "near"
                      ? "text-amber-400"
                      : "text-[var(--color-text)]"
                }`}
              >
                {Math.round(u.limitPct * 100)}%
              </span>
            }
            sub={u.limitFrom === "chat" ? "this chat's own" : u.limitFrom === "project" ? "from the project" : "default from Settings"}
          />
          <div className="h-2 w-full overflow-hidden rounded-[0.25rem] bg-[var(--color-border)]">
            <div
              className={`h-full rounded-[0.25rem] transition-[translate,background-color] ${
                u.limitState === "over"
                  ? "bg-[var(--color-danger)]"
                  : u.limitState === "near"
                    ? "bg-amber-400"
                    : "bg-[var(--color-accent)]"
              }`}
              style={{ translate: `${Math.max(2, u.limitPct * 100) - 100}%` }}
            />
          </div>
          <div className="mt-1 flex items-baseline justify-between font-mono text-2xs text-[var(--color-text-muted)]">
            <span>{formatTokens(u.limitSpent)} spent</span>
            <span>{formatTokens(u.spendLimit)} limit</span>
          </div>
          {u.limitState === "over" && (
            <p className="mt-1 text-2xs text-[var(--color-danger-ink)]">
              Reached. Nothing runs until the limit is raised.
            </p>
          )}
        </div>
      )}

      {/* ── Team ──────────────────────────────────────────────────────── */}
      {u.showTeam && u.usage && (
        <div className={CARD}>
          <Heading
            title="Across the team"
            right={<span className="font-mono text-[var(--color-text)]">{formatTokens(u.sessionTotal ?? 0)}</span>}
            sub={`${u.usage.agents.length} agents`}
          />
          <div className="flex flex-col gap-2 coarse:gap-2.5">
            {u.usage.agents.map((a) => {
              const value = a.isCurrent ? u.chatTotal : a.totalTokens;
              const max = Math.max(...u.usage!.agents.map((x) => (x.isCurrent ? u.chatTotal : x.totalTokens)), 1);
              return (
                <button
                  key={a.chatId}
                  onClick={() => setActiveChat(a.chatId)}
                  title={`${a.messages} message(s), ${formatTokens(a.overheadTokens)} before you type. Open this chat`}
                  className="rounded text-left coarse:flex coarse:min-h-11 coarse:flex-col coarse:justify-center hover:bg-[var(--color-panel-hover)]"
                  style={{ paddingLeft: `${Math.min(a.depth, 4) * 10}px` }}
                >
                  <MiniBar
                    label={`${a.depth > 0 ? `↳ ${a.title.replace(/^↳ /, "")}` : (a.zoneName ?? a.title)}${a.isCurrent ? " · here" : ""}`}
                    value={value}
                    max={max}
                    color={a.isCurrent ? "var(--color-accent)" : "var(--viz-1)"}
                  />
                </button>
              );
            })}
          </div>
          {u.sessionSpent && u.sessionSpent.requests > 0 && (
            <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
              Used by this chat: <span className="font-mono">{formatTokens(u.sessionSpent.totalTokens)}</span> tokens in{" "}
              {u.sessionSpent.requests} requests{hitRate(u.sessionSpent) && `, ${hitRate(u.sessionSpent).trim()} cached`}.
            </p>
          )}
        </div>
      )}

    </div>
  );
}

/** Where the ceiling came from, said in the panel so a catalogue figure is
 *  not mistaken for something the server promised. */
const WINDOW_SOURCE: Record<NonNullable<ContextUsage["contextWindow"]>["source"], string> = {
  provider: "Reported by the provider.",
  ollama: "Reported by Ollama: the size set for this model, or its own limit.",
  lmstudio: "Reported by LM Studio for this model.",
  koboldcpp: "Reported by KoboldCpp for this model.",
  catalog: "From the models.dev list; the provider doesn't say.",
  heuristic: "Guessed from the model's name — the usual figure for its family.",
};

const WINDOW_SOURCE_SHORT: Record<NonNullable<ContextUsage["contextWindow"]>["source"], string> = {
  provider: "From the provider.",
  ollama: "From Ollama.",
  lmstudio: "From LM Studio.",
  koboldcpp: "From KoboldCpp.",
  catalog: "From the models.dev list.",
  heuristic: "Guessed from the model's name.",
};

/** A tool group as a person reads it: its settings label, or its MCP server's
 *  name — and each tool in it by its own name rather than its wire id. */
function namedGroup(g: OverheadPart, servers: McpServer[]): OverheadPart {
  const short = g.label.startsWith("mcp: ") ? g.label.slice(5) : null;
  const label = short
    ? `${mcpServerName(servers, short) ?? "MCP server"} (MCP)`
    : ALL_TOOLS.find((t) => t.id === g.label)?.label ?? humanizeTool(g.label);
  return {
    label,
    tokens: g.tokens,
    parts: g.parts?.map((t) => ({ label: humanizeTool(parseMcpName(t.label)?.tool ?? t.label), tokens: t.tokens })),
  };
}

/** One line of the breakdown; a line with parts opens to show them. */
function PartRow({ part, max, color, depth = 0 }: { part: OverheadPart; max: number; color: string; depth?: number }) {
  const [open, setOpen] = useState(false);
  const kids = part.parts ?? [];
  const bar = <MiniBar label={part.label} value={part.tokens} max={max} color={color} />;
  if (kids.length === 0) return <div style={{ paddingLeft: depth * 12 + 14 }}>{bar}</div>;
  return (
    <div>
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center gap-1 rounded text-left coarse:min-h-11 hover:bg-[var(--color-panel-hover)]"
        style={{ paddingLeft: depth * 12 }}
      >
        <ChevronRight
          size={11}
          className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "rotate-90" : ""}`}
        />
        <div className="min-w-0 flex-1">{bar}</div>
      </button>
      {open && (
        <div className="mt-1 flex flex-col gap-1.5 coarse:gap-2">
          {kids.map((k) => (
            <PartRow key={k.label} part={k} max={part.tokens} color={color} depth={depth + 1} />
          ))}
        </div>
      )}
    </div>
  );
}

/** The plan's 5-hour and weekly use (3 Dec review: moved here from its own header chip), as two plain bars. */
function PlanUseSection({ chatId }: { chatId: string }) {
  const plan = usePlanUse(chatId);
  if (!plan) return null;
  return (
    <div className={`w-full ${CARD}`} data-testid="plan-use-section">
      <Heading title="Plan use" sub={plan.name} />
      <div className="flex flex-col gap-2.5 coarse:gap-3">
        {plan.windows.map((w) => {
          const tone = w.pct >= 90 ? "#f59e0b" : "var(--color-accent)";
          return (
            <div key={w.label}>
              <div className="flex items-baseline justify-between text-2xs text-[var(--color-text-muted)]">
                <span>{w.label}</span>
                <span className="font-mono" style={w.pct >= 90 ? { color: tone } : undefined}>
                  {w.pct}% · resets {resetAt(w.resetsAt)}
                </span>
              </div>
              <div className="mt-0.5 h-1.5 w-full overflow-hidden rounded-[0.25rem] bg-[var(--color-border)]" role="img" aria-label={`${w.label} plan use: ${w.pct}%`}>
                <div className="h-full rounded-[0.25rem]" style={{ width: `${Math.min(100, w.pct)}%`, background: tone }} />
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

const CARD = "rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]/40 p-3.5";

function Heading({ title, right, sub }: { title: string; right?: React.ReactNode; sub?: string }) {
  return (
    <div className="mb-2 flex items-baseline gap-2">
      <span className="text-[0.8125rem] font-semibold text-[var(--color-text)]">{title}</span>
      {sub && <span className="text-2xs text-[var(--color-text-muted)]">{sub}</span>}
      <span className="ml-auto">{right}</span>
    </div>
  );
}

type Segment = { key: string; label: string; value: number; color: string };

/** One bar, segments in fixed order, a 2px surface gap between fills. */
function StackedBar({ segments, total }: { segments: Segment[]; total: number }) {
  const t = Math.max(total, 1);
  return (
    <div className="flex h-2.5 w-full gap-[2px] overflow-hidden rounded-[0.25rem]" role="img" aria-label="Composition of the next request">
      {segments
        .filter((s) => s.value > 0)
        .map((s) => (
          <div
            key={s.key}
            title={`${s.label}: ${formatTokens(s.value)} (${Math.round((s.value / t) * 100)}%)`}
            className="h-full rounded-[2px]"
            style={{ width: `${(s.value / t) * 100}%`, background: s.color, minWidth: 2 }}
          />
        ))}
    </div>
  );
}

function Legend({ items, total }: { items: Segment[]; total: number }) {
  const t = Math.max(total, 1);
  return (
    <div className="mt-1 grid grid-cols-[auto_1fr_auto_auto] items-baseline gap-x-2 gap-y-0.5 text-2xs">
      {items.map((s) => (
        <div key={s.key} className="contents">
          <span className="inline-block h-2 w-2 self-center rounded-[2px]" style={{ background: s.color }} />
          <span className="truncate text-[var(--color-text-muted)]">{s.label}</span>
          <span className="font-mono text-[var(--color-text)]">{formatTokens(s.value)}</span>
          <span className="w-8 text-right font-mono text-[var(--color-text-muted)]">
            {Math.round((s.value / t) * 100)}%
          </span>
        </div>
      ))}
    </div>
  );
}

/** A labelled horizontal bar on a shared scale; optionally a lighter sub-fill
 *  (the cached share of input) drawn inside it. */
function MiniBar({
  label,
  value,
  max,
  color,
  fillLabel,
}: {
  label: string;
  value: number;
  max: number;
  color: string;
  fillLabel?: { fraction: number };
}) {
  const pct = Math.max(0, Math.min(100, (value / Math.max(max, 1)) * 100));
  return (
    <div className="min-w-0">
      <div className="flex items-baseline justify-between gap-2 text-2xs">
        <span className="truncate text-[var(--color-text-muted)]">{label}</span>
        <span className="shrink-0 font-mono text-[var(--color-text)]">{formatTokens(value)}</span>
      </div>
      <div className="relative mt-0.5 h-1.5 w-full overflow-hidden rounded-[0.1875rem] bg-[var(--color-border)]">
        <div className="h-full rounded-[0.1875rem]" style={{ width: `${pct}%`, background: color, opacity: fillLabel ? 0.45 : 1 }} />
        {fillLabel && (
          <div
            className="absolute inset-y-0 left-0 rounded-[0.1875rem]"
            title="cached"
            style={{ width: `${pct * Math.min(1, fillLabel.fraction)}%`, background: color }}
          />
        )}
      </div>
    </div>
  );
}
