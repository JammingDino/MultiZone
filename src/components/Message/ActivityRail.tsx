import { useMemo, useState } from "react";
import { useKept } from "@/lib/kept";
import { Activity, AlertCircle, AlertTriangle, Loader2, ShieldQuestion } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import type { Step } from "@/lib/grouping";
import { analyzeToolStep, neverRan, askLabel, stepLabel, pastTense, summarizeRun, redoneKeys, type heldSteps } from "@/lib/stepSummary";
import { StepBlock, ToolStepVisual } from "./StepBlock";
import { useApp, type PendingApproval } from "@/store/app";
import { useAppWords } from "@/lib/useAppWords";
import { missingConnection, searchFound } from "@/lib/connect";
import { openConnections } from "@/lib/connections";

/** "Gmail isn't connected. Connect": under a run whose tool failed for want of a connection, folded or not.
 *  `turn`: every step of the answer. A search that found something there, before or after this run, means the engines did answer. */
function ConnectNotice({ steps, turn }: { steps: Step[]; turn: Step[] }) {
  const servers = useApp((s) => s.mcpServers);
  const missing = useMemo(() => {
    const now = servers.map((s) => ({ id: s.id, name: s.name, state: s.status.state, pending: s.trust?.state === "pending" }));
    let missing: ReturnType<typeof missingConnection> = null;
    for (const step of steps) {
      if (step.kind !== "tool") continue;
      const { name, parsed } = analyzeToolStep(step);
      const m = missingConnection(name, parsed, now);
      if (!m) continue;
      if (m.target !== "search") return m;
      missing = m;
    }
    const found = (s: Step) => { if (s.kind !== "tool" || s.toolCall.function.name !== "smart_search") return false; const { name, parsed } = analyzeToolStep(s); return searchFound(name, parsed); };
    return missing && turn.some(found) ? null : missing;
  }, [steps, turn, servers]);
  if (!missing) return null;
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border border-amber-500/40 bg-amber-500/5 px-3 py-2 text-xs" data-connect-notice>
      <span className="min-w-0 flex-1">{missing.text}</span>
      <button type="button" onClick={() => openConnections(missing.target)} className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2.5 py-1 coarse:min-h-10 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
        {missing.button}
      </button>
    </div>
  );
}

/**
 * One run of consecutive thinking/tool steps, collapsed into a single
 * horizontal strip — the counterpart to the vertical accent line beside a
 * response. While the model is working the strip names the step it is on
 * ("Reading file · notes.md"); once done it reports the run as a whole. Click
 * expands the full per-step cards, which is the same view compact mode off
 * shows all the time.
 *
 * Anything the run produced that the user actually asked for — a plan, a
 * diagram, a plot, a presented file — is rendered beneath the strip and is
 * never hidden by collapsing it.
 */
export function ActivityRail({
  steps,
  startIndex,
  chatId,
  asked,
  held,
  turn,
}: {
  steps: Step[];
  /** Every step of the answer this run is part of. */
  turn: Step[];
  /** Step number of the first step in this run, so numbering spans the turn. */
  startIndex: number;
  chatId: string;
  /** The approval this turn waits for, and which steps it holds. */
  asked?: PendingApproval;
  held: ReturnType<typeof heldSteps>;
}) {
  const [open, setOpen] = useKept(`rail${startIndex}`, false);
  const { current, errors, warnings, stopped, declined, unanswered, toolCount, active, visualSteps } = useMemo(
    () => summarizeRun(steps),
    [steps],
  );
  const redone = useMemo(() => redoneKeys(steps), [steps]);

  const issues = errors + warnings;
  // A change to the app says what it does in the approval's own words, not the route it calls.
  const words = useAppWords(current.kind === "tool" ? current.toolCall : null, chatId);
  const servers = useApp((s) => s.mcpServers);
  const asking = !!asked && steps.some((s) => s.key === held.waits);
  const label = asking
    ? askLabel("Wants", asked.name, asked.arguments, servers)
    : active
    ? words ?? stepLabel(current)
    : steps.length === 1
      ? words ?? (current.kind === "tool" && (declined || unanswered.length || neverRan(analyzeToolStep(current)))
        ? askLabel("Wanted", current.toolCall.function.name, current.toolCall.function.arguments, servers)
        : issues ? stepLabel(current) : pastTense(stepLabel(current))) // "Edited file" says it was done
      : `Worked through ${steps.length} steps`;

  /**
   * One failed step out of twenty-seven is not a failed run — the model usually
   * reads the error and carries on, and painting the whole strip red reports a
   * working turn as a broken one. So the alarm is reserved for a run where every
   * tool failed; anything short of that is a count against the run's total
   * steps, and the strip stays neutral.
   *
   * The count is out of *steps*, matching the "N steps" the strip already
   * reports, rather than out of tool calls alone — two denominators for the same
   * strip would just invite the reader to work out why they disagree.
   */
  const allFailed = toolCount > 0 && errors === toolCount;
  const issueText =
    errors > 0
      ? steps.length === 1 ? "Failed" : `${errors}/${steps.length} steps failed`
      : unanswered.length > 0
        ? (steps.length === 1 ? "Not answered" : `${unanswered.length}/${steps.length} steps waited for approval and didn't run`)
        : declined === warnings ? (steps.length === 1 ? "Declined" : `${declined}/${steps.length} steps declined`)
        : steps.length === 1 ? "Needs setup" : `${warnings}/${steps.length} steps needed setup`;

  const icon = asking ? (
    <ShieldQuestion size={14} className="text-[var(--color-accent)]" />
  ) : active ? (
    <Loader2 size={14} className="mz-live animate-spin text-[var(--color-accent)]" />
  ) : allFailed ? (
    <AlertCircle size={14} className="text-[var(--color-danger-ink)]" />
  ) : issues > 0 ? (
    <AlertTriangle size={14} className="text-amber-400" />
  ) : (
    <Activity size={14} className="text-[var(--color-text-muted)]" />
  );
  const tint = active ? "bg-[var(--color-accent)]/15" : allFailed ? "bg-[var(--color-danger)]/15" : issues > 0 ? "bg-amber-400/15" : "bg-[var(--color-panel-hover)]";

  return (
    <div className="flex flex-col gap-2">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        title={open ? "Hide the steps" : "Show the steps"}
        className="group flex w-full items-center gap-2.5 rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] px-2.5 py-2 text-left text-[0.8125rem] hover:bg-[var(--color-panel-hover)] coarse:min-h-11"
      >
        <span className={`flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-lg ${tint}`}>{icon}</span>
        <span className={`min-w-0 flex-1 truncate font-medium ${active ? "text-[var(--color-text)]" : "text-[var(--color-text)]"}`}>
          {label}
        </span>
        {issues > 0 && (
          <span
            className={`flex-shrink-0 rounded-full px-2 py-0.5 text-xs tabular-nums ${allFailed ? "bg-[var(--color-danger)]/15 text-[var(--color-danger-ink)]" : "bg-amber-400/15 text-amber-400"}`}
          >
            {issueText}
          </span>
        )}
        {/* The issue count already names the total, so a second "N steps" here
            would just repeat it. */}
        {issues === 0 && stopped > 0 && <span className="flex-shrink-0 text-xs text-[var(--color-text-muted)]">stopped</span>}
        {active && issues === 0 && stopped === 0 && steps.length > 1 && ( // done, the label itself counts them
          <span className="flex-shrink-0 rounded-full bg-[var(--color-panel-hover)] px-2 py-0.5 text-xs tabular-nums text-[var(--color-text-muted)]">{steps.length} steps</span>
        )}
        <span className="flex-shrink-0 text-[var(--color-text-muted)]">
          <Disclosure open={open} size={14} />
        </span>
      </button>

      {open && (
        <div className="flex flex-col gap-2 border-l border-[var(--color-border)] pl-3">
          {steps.map((step, i) => (
            <StepBlock
              key={step.key}
              step={step}
              index={startIndex + i}
              chatId={chatId}
              hideVisual
              redone={redone.has(step.key)}
              held={step.key === held.waits ? "asks" : held.later.has(step.key) ? "later" : undefined}
            />
          ))}
        </div>
      )}

      <ConnectNotice steps={steps} turn={turn} />
      {visualSteps.map((step) => (
        <ToolStepVisual key={`visual-${step.key}`} step={step} chatId={chatId} />
      ))}
    </div>
  );
}
