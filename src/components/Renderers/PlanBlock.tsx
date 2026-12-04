import { useState } from "react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Circle,
  CircleDot,
  ClipboardList,
  FileText,
  Minus,
} from "lucide-react";
import type { PlanStep as ArtifactStep } from "@/lib/types";
import { parsePlanSteps } from "@/lib/types";
import { useApp } from "@/store/app";
import { CodeSpans } from "@/components/common/CodeSpans";
import { openBeside, planTab } from "@/lib/tabLayout";
import { Markdown } from "./Markdown";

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

/**
 * A filed plan, as it appears in the transcript (0.12.0, `exit_plan_mode`).
 *
 * Read-only on purpose: the editable copy is the card at the composer, which is
 * the one place a decision is being asked for. Once that decision is made this
 * block is the record of what was proposed — which is worth keeping visible
 * even (especially) when the user approved something different.
 */
export function PlanProposalBlock({
  title,
  goal,
  context,
  steps,
  awaiting,
}: {
  title?: string;
  goal?: string | null;
  context?: string | null;
  steps: ArtifactStep[];
  awaiting?: boolean;
}) {
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-xs">
        <ClipboardList size={12} className="text-[var(--color-accent)]" />
        <span className="font-medium text-[var(--color-text)]"><CodeSpans text={title || "Plan"} /></span>
        <span className="text-[var(--color-text-muted)]">
          {steps.length} step{steps.length === 1 ? "" : "s"}
        </span>
        {awaiting && (
          <span className="ml-auto text-[10px] uppercase tracking-wide text-[var(--color-accent)]">
            waiting for you
          </span>
        )}
      </div>
      {goal && <div className="text-xs text-[var(--color-text-muted)]"><CodeSpans text={goal} /></div>}
      {context && <PlanFold label="Context and assumptions" body={context} />}
      <ol className="flex flex-col gap-1">
        {steps.map((s, i) => (
          <li key={s.id ?? i} className="flex items-start gap-2 text-xs">
            <span className="mt-0.5 w-4 shrink-0 text-right text-[11px] text-[var(--color-text-muted)]">
              {i + 1}
            </span>
            <div className="min-w-0 flex-1">
              <span className="text-[var(--color-text)]"><CodeSpans text={s.step} /></span>
              {s.intent && (
                <span className="text-[var(--color-text-muted)]"> — {s.intent}</span>
              )}
              {(s.files?.length ?? 0) > 0 && (
                <span className="ml-1 inline-flex flex-wrap gap-1 align-middle">
                  {s.files.map((f) => (
                    <span
                      key={f}
                      className="inline-flex items-center gap-1 rounded bg-[var(--color-panel-hover)] px-1 py-0.5 text-[10px] text-[var(--color-text-muted)]"
                    >
                      <FileText size={8} /> {f}
                    </span>
                  ))}
                </span>
              )}
              {/* The specification, folded. It is the substance of the plan and
                  the reason the record is worth keeping — but the transcript is
                  scrolled past, not read, so it opens on request (0.14.6). */}
              {s.detail?.trim() && <PlanFold label="Detail" body={s.detail} />}
              {s.acceptance?.trim() && (
                <div className="mt-0.5 text-[11px] text-[var(--color-text-muted)]">
                  <span className="font-medium text-[var(--color-text)]">Done when </span>
                  {s.acceptance}
                </div>
              )}
            </div>
            {s.risk && s.risk !== "low" && (
              <span
                className={`flex shrink-0 items-center gap-1 rounded px-1 py-0.5 text-[10px] ${
                  s.risk === "high"
                    ? "bg-[var(--color-danger)]/15 text-[var(--color-danger)]"
                    : "bg-amber-400/15 text-amber-400"
                }`}
              >
                <AlertTriangle size={8} /> {s.risk}
              </span>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}

/** A collapsed block of plan prose — bounded and scrolling once opened, so a
 *  long specification cannot turn one transcript row into a page of its own. */
function PlanFold({ label, body }: { label: string; body: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="mt-1">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex items-center gap-1 text-[10px] uppercase tracking-wide text-[var(--color-text-muted)] transition hover:text-[var(--color-text)]"
      >
        {open ? <ChevronDown size={10} /> : <ChevronRight size={10} />}
        {label}
      </button>
      {open && (
        <div className="mt-1 max-h-72 overflow-y-auto rounded border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-2 py-1.5">
          <Markdown source={body} className="mz-plan-prose" fontSize="0.75rem" plainTables />
        </div>
      )}
    </div>
  );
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
 * is, so a reader (and a model scrolling back) finds it in the chat. Its status
 * follows the plan's row, which the chat reloads with every tool result; the
 * steps, as edited since, fold under it, and Open plan opens it in a tab (BD 7).
 */
export function PlanCard({ chatId, result }: { chatId: string; result: any }) {
  const proposal = toPlanProposal(result);
  const planId: string | undefined = typeof result?.planId === "string" ? result.planId : undefined;
  const row = useApp((s) => (planId ? s.planTreeByChat[chatId]?.find((p) => p.id === planId) : undefined));
  const updateTabLayout = useApp((s) => s.updateTabLayout);
  const [open, setOpen] = useState(false);
  if (!proposal) return null;
  const steps = row ? parsePlanSteps(row) : proposal.steps;
  const done = steps.filter((s) => s.status === "done").length;
  const { label, live } = planCardStatus(row?.status ?? result.status, done, steps.length);
  const title = row?.title || proposal.title || "Plan";
  const goal = row?.goal ?? proposal.goal;
  return (
    <div
      data-plan-card
      className={`rounded-lg border bg-[var(--color-panel)] px-3 py-2 text-xs ${
        live ? "border-[var(--color-accent)]/40" : "border-[var(--color-border)] opacity-70"
      }`}
    >
      <div className="flex items-center gap-2">
        <ClipboardList size={13} className="shrink-0 text-[var(--color-accent)]" />
        <span className="min-w-0 flex-1 truncate font-medium text-[var(--color-text)]"><CodeSpans text={title} /></span>
        <span
          className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] ${
            live ? "bg-[var(--color-accent)]/15 text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"
          }`}
        >
          {label}
        </span>
      </div>
      {goal && <div className="mt-0.5 pl-5 text-[var(--color-text-muted)]"><CodeSpans text={goal} /></div>}
      <div className="mt-2 flex items-center gap-3 pl-5">
        <div
          className="h-1 min-w-0 flex-1 overflow-hidden rounded bg-[var(--color-border)]"
          role="progressbar"
          aria-label="Steps done"
          aria-valuenow={done}
          aria-valuemax={steps.length}
        >
          <div className="h-full bg-[var(--color-accent)]" style={{ width: `${steps.length ? (done / steps.length) * 100 : 0}%` }} />
        </div>
        <button
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          className="shrink-0 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
        >
          {open ? "Hide" : "Show"} {steps.length} step{steps.length === 1 ? "" : "s"}
        </button>
        <button
          onClick={() => updateTabLayout((l) => openBeside(l, planTab(chatId)))}
          title="Open the plan in a tab beside the chat"
          className="shrink-0 text-[var(--color-accent)] hover:underline"
        >
          Open plan
        </button>
      </div>
      {open && (
        <div className="mt-2 border-t border-[var(--color-border)] pt-2">
          {/* The plan as it stands (edits in the strip or panel), not as first filed. */}
          <PlanProposalBlock {...proposal} title={title} goal={goal} context={row?.context ?? proposal.context} steps={steps} awaiting={false} />
        </div>
      )}
    </div>
  );
}
