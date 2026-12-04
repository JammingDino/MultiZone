import {
  Check,
  Circle,
  CircleDot,
  ClipboardList,
  Minus,
} from "lucide-react";
import type { PlanStep as ArtifactStep } from "@/lib/types";
import { parsePlanSteps } from "@/lib/types";
import { useApp } from "@/store/app";
import { CodeSpans } from "@/components/common/CodeSpans";
import { openBeside, planTab } from "@/lib/tabLayout";

export interface PlanStep {
  step: string;
  status: "pending" | "in_progress" | "done" | "skipped";
}

/**
 * The model's own checklist for a multi-step task (0.9.3, `update_plan`).
 * Rendered inline in the tool step so the user can see the plan and its progress
 * rather than a raw JSON blob. Each call replaces the whole list, so the newest
 * plan block in a turn is the current one.
 */
export function PlanBlock({ steps, done, total }: { steps: PlanStep[]; done: number; total: number }) {
  const pct = total > 0 ? Math.round((done / total) * 100) : 0;

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
        <span className="font-medium text-[var(--color-text)]">Plan</span>
        <span>
          {done} of {total} done
        </span>
        <div className="ml-auto h-1 w-24 overflow-hidden rounded-full bg-[var(--color-border)]">
          <div
            className="h-full rounded-full bg-[var(--color-accent)] transition-[width] duration-300"
            style={{ width: `${pct}%` }}
          />
        </div>
      </div>

      <ul className="flex flex-col gap-1">
        {steps.map((s, i) => (
          <li key={i} className="flex items-start gap-2 text-xs">
            <StatusIcon status={s.status} />
            <span
              className={
                s.status === "done"
                  ? "text-[var(--color-text-muted)] line-through"
                  : s.status === "skipped"
                    ? "text-[var(--color-text-muted)] line-through opacity-60"
                    : s.status === "in_progress"
                      ? "font-medium text-[var(--color-text)]"
                      : "text-[var(--color-text-muted)]"
              }
            >
              {s.step}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function StatusIcon({ status }: { status: PlanStep["status"] }) {
  const cls = "mt-0.5 h-3.5 w-3.5 shrink-0";
  switch (status) {
    case "done":
      return <Check className={`${cls} text-green-500`} />;
    case "in_progress":
      return <CircleDot className={`${cls} animate-pulse text-[var(--color-accent)]`} />;
    case "skipped":
      return <Minus className={`${cls} text-[var(--color-text-muted)]`} />;
    default:
      return <Circle className={`${cls} text-[var(--color-text-muted)]`} />;
  }
}

/** Parse an `update_plan` tool result into props, or null if it isn't one. */
export function toPlanData(parsed: any): { steps: PlanStep[]; done: number; total: number } | null {
  if (!parsed || !Array.isArray(parsed.steps)) return null;
  const steps: PlanStep[] = parsed.steps
    .filter((s: any) => s && typeof s.step === "string")
    .map((s: any) => ({
      step: s.step,
      status: ["pending", "in_progress", "done", "skipped"].includes(s.status) ? s.status : "pending",
    }));
  if (steps.length === 0) return null;
  return {
    steps,
    done: typeof parsed.done === "number" ? parsed.done : steps.filter((s) => s.status === "done").length,
    total: typeof parsed.total === "number" ? parsed.total : steps.length,
  };
}

/** Parse an `exit_plan_mode` tool result, or null if it isn't one. */
export function toPlanProposal(parsed: any): {
  title?: string;
  goal?: string | null;
  context?: string | null;
  steps: ArtifactStep[];
  awaiting: boolean;
} | null {
  if (!parsed || !Array.isArray(parsed.steps) || parsed.rendered !== "plan_proposal") return null;
  const steps = parsed.steps.filter((s: any) => s && typeof s.step === "string");
  if (steps.length === 0) return null;
  return {
    title: typeof parsed.title === "string" ? parsed.title : undefined,
    goal: typeof parsed.goal === "string" ? parsed.goal : null,
    context: typeof parsed.context === "string" ? parsed.context : null,
    steps,
    awaiting: parsed.status === "waiting_for_user",
  };
}

/** The plan's state in words, from its row (or, before the row has loaded,
 *  from the filed result). `live` is a plan still waiting or running. */
export function planCardStatus(status: string | undefined, done: number, total: number): { label: string; live: boolean } {
  switch (status) {
    case "draft":
    case "waiting_for_user":
      return { label: "Waiting for you", live: true };
    case "drafting":
      return { label: "Drafting", live: true };
    case "approved":
    case "executing":
      return { label: `Running ${done}/${total}`, live: true };
    case "stopped":
      return { label: `Stopped at ${done}/${total}`, live: false };
    case "done":
      return { label: "Finished", live: false };
    case "superseded":
      return { label: "Replaced", live: false };
    case "rejected":
      return { label: "Declined", live: false };
    default:
      return { label: "Proposed", live: false };
  }
}

/**
 * A filed plan's card in the transcript (30 Nov review, BD 3): where the plan
 * is, so a reader (and a model scrolling back) finds it in the chat. A compact
 * summary, not a third copy of the steps (BU 2): the strip above the composer
 * is where the plan is decided, and Open plan opens the full panel. Its status
 * follows the plan's row, which the chat reloads with every tool result.
 */
export function PlanCard({ chatId, result }: { chatId: string; result: any }) {
  const proposal = toPlanProposal(result);
  const planId: string | undefined = typeof result?.planId === "string" ? result.planId : undefined;
  const row = useApp((s) => (planId ? s.planTreeByChat[chatId]?.find((p) => p.id === planId) : undefined));
  const updateTabLayout = useApp((s) => s.updateTabLayout);
  if (!proposal) return null;
  const steps = row ? parsePlanSteps(row) : proposal.steps;
  const done = steps.filter((s) => s.status === "done").length;
  const { label, live } = planCardStatus(row?.status ?? result.status, done, steps.length);
  const title = row?.title || proposal.title || "Plan";
  return (
    <div
      data-plan-card
      className={`flex items-center gap-2 rounded-lg border bg-[var(--color-panel)] px-3 py-1.5 text-xs ${
        live ? "border-[var(--color-accent)]/40" : "border-[var(--color-border)] opacity-70"
      }`}
    >
      <ClipboardList size={13} className="shrink-0 text-[var(--color-accent)]" />
      <span className="min-w-0 flex-1 truncate font-medium text-[var(--color-text)]"><CodeSpans text={title} /></span>
      <span className="shrink-0 text-[var(--color-text-muted)]">
        {steps.length} step{steps.length === 1 ? "" : "s"}
      </span>
      <span
        className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] ${
          live ? "bg-[var(--color-accent)]/15 text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"
        }`}
      >
        {label}
      </span>
      <button
        onClick={() => updateTabLayout((l) => openBeside(l, planTab(chatId)))}
        title="Open the plan in a tab beside the chat"
        className="shrink-0 text-[var(--color-accent)] hover:underline"
      >
        Open plan
      </button>
    </div>
  );
}
