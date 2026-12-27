import { useApp } from "@/store/app";
import { CHROME_ACTIVE, CHROME_QUIET } from "@/lib/chrome";
import { formatTokens } from "@/lib/format";
import { useContextUsage } from "@/lib/useContextUsage";
import { isShowing, sectionTab } from "@/lib/tabLayout";
import { planUseLines, usePlanUse } from "./planUse";

/**
 * The header's context gauge (0.17.9): a ring filled to how much of the
 * model's window the next request would take, and the two numbers beside it.
 *
 * It was a row of figures — context, team context, spend, limit — each a
 * different kind of number, sharing one button. The one thing worth reading
 * at a glance is *how close to the edge is this conversation*, and that is a
 * proportion, which a ring shows before the eye has found the digits. The
 * rest is drawn properly in the workspace panel's Context section, which this
 * opens. Without a known window the ring is a dashed outline and only the
 * load is shown; the panel says why.
 *
 * The plan's 5-hour and weekly use live here too (3 Dec review): in the
 * tooltip, and beside the numbers in amber only once one reaches 90%.
 */
export function ContextMeter({ chatId }: { chatId: string }) {
  const shown = useApp((s) => s.workspaceOpen && isShowing(s.tabLayout, sectionTab("context")));
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  const u = useContextUsage(chatId, false);
  const plan = usePlanUse(chatId);
  // Not before the backend has counted: the messages alone are a tenth of it, and the number jumped a moment after a chat opened.
  const empty = u.empty || !u.usage;
  if (empty && !plan?.warn) return null;
  // The fuller of the two windows, the one to name when it is close.
  const planTop = plan?.warn ? plan.windows.reduce((a, b) => (b.pct > a.pct ? b : a)) : null;

  const window = u.contextWindow?.tokens ?? null;
  const fraction = window ? Math.min(1, u.chatTotal / window) : null;
  const tone =
    fraction === null
      ? "var(--color-text-muted)"
      : fraction >= 0.95
        ? "var(--color-danger)"
        : fraction >= 0.8
          ? "#f59e0b"
          : "var(--color-accent)";

  return (
    <div className="mz-meter shrink-0">
      <button
        onClick={() => focusWorkspace("context")}
        className={`flex items-center gap-1.5 rounded px-1.5 py-0.5 text-xs ${shown ? CHROME_ACTIVE : CHROME_QUIET}`}
        data-testid="context-meter"
        aria-label={empty ? "Context: nothing sent yet" : window ? `Context: ${formatTokens(u.chatTotal)} of ${formatTokens(window)} tokens used. Opens the breakdown.` : `Context: ${formatTokens(u.chatTotal)} ${u.chatTotal === 1 ? "token" : "tokens"} so far, window unknown. Opens the breakdown.`}
        title={[
          empty
            ? "Nothing sent yet. Opens the context breakdown."
            : window
            ? `Context: ${formatTokens(u.chatTotal)} of the model's ${formatTokens(window)} window (${Math.round((fraction ?? 0) * 100)}%, estimated). Opens the breakdown.`
            : `Context: ${formatTokens(u.chatTotal)} — this model's window is not known. Opens the breakdown.`,
          u.buttonSpend &&
            `Spent: ${formatTokens(u.buttonSpend.totalTokens)} over ${u.buttonSpend.requests} request(s).`,
          plan && ["", ...planUseLines(plan)].join("\n"),
        ]
          .filter(Boolean)
          .join("\n")}
      >
        {!empty && (
          <>
            <Ring fraction={fraction} color={tone} />
            <span className="mz-meter-num font-mono tabular-nums">
              <span className="font-sans text-[var(--color-text-muted)]">Context </span>
              <span style={fraction !== null && fraction >= 0.8 ? { color: tone } : undefined}>{formatTokens(u.chatTotal)}</span>
              {window ? <span className="text-[var(--color-text-muted)]"> / {formatTokens(window)}</span> : <span className="font-sans text-[var(--color-text-muted)]"> {u.chatTotal === 1 ? "token" : "tokens"}</span>}
            </span>
          </>
        )}
        {planTop && (
          <span data-testid="plan-usage" className="mz-meter-num font-mono tabular-nums">
            {!empty && <span className="text-[var(--color-text-muted)]">· </span>}
            <span style={{ color: "#f59e0b" }}>{planTop.short} {planTop.pct}%</span>
          </span>
        )}
      </button>
    </div>
  );
}

/** A 16px ring. `fraction` null draws a dashed track: the ceiling is unknown. */
function Ring({ fraction, color }: { fraction: number | null; color: string }) {
  const size = 16;
  const stroke = 2.5;
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="shrink-0" aria-hidden>
      <circle
        cx={size / 2}
        cy={size / 2}
        r={r}
        fill="none"
        stroke="var(--color-border-strong)"
        strokeWidth={stroke}
        strokeDasharray={fraction === null ? "2 2" : undefined}
      />
      {fraction !== null && (
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke={color}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={`${Math.max(0.01, fraction) * c} ${c}`}
          transform={`rotate(-90 ${size / 2} ${size / 2})`}
          style={{ transition: "stroke-dasharray 300ms ease" }}
        />
      )}
    </svg>
  );
}
