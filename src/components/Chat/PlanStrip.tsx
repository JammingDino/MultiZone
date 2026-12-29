import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronUp,
  CircleDot,
  ClipboardList,
  Maximize2,
  MessageSquare,
  Minus,
  Pencil,
  Play,
  Plus,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import type { Plan, PlanStep } from "@/lib/types";
import { parsePlanSteps } from "@/lib/types";
import { PLAN_APPROVED, PLAN_CONTINUE, systemTurnParts } from "@/lib/systemTurn";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { reportError } from "@/lib/reportError";
import { classifyUnreachable } from "@/lib/unreachable";
import { phoneNow } from "@/lib/mobileLayout";
import { ChangeTag, DiscardPlan, RemovedSteps, RiskChip, SkipToggle, useRevision } from "./PlanReview";
import { CodeSpans } from "@/components/common/CodeSpans";
import { chatTab, openTab } from "@/lib/tabLayout";
import { approveLabel } from "@/lib/planReview";

/** Approve a waiting plan and start the run — the button's path, shared with
 *  the Plan panel. The approval turn is a system line, not words in the
 *  user's mouth (see `systemTurn.ts`). */
export async function approveAndRun(chatId: string, plan: Plan, steps: PlanStep[] | null, edited: boolean) {
  await useApp.getState().approvePlan(chatId, plan.id, steps, edited || plan.editedByUser);
  // The Approve button went with the waiting plan, dropping keyboard focus to the page.
  setTimeout(() => { if (document.activeElement === document.body) useApp.getState().focusComposer(); }, 0);
  await startRun(chatId, PLAN_APPROVED);
}

/** The turn that starts the run. The link dropping right after the approval must not leave a plan nobody carries out: it waits like a message. */
async function startRun(chatId: string, words: string) {
  const parts = systemTurnParts(words), opts = { clientId: crypto.randomUUID() };
  await api.sendMessage(chatId, parts, opts).catch((e) => {
    if (classifyUnreachable(e)?.kind !== "computer") throw e;
    useApp.getState().holdUnsent(chatId, { parts, opts, text: words, at: Date.now() });
  });
}

/** "Continue" on a plan a turn left unfinished: back on the task list, then a system turn to run it. */
export async function continuePlanRun(chatId: string, plan: Plan) {
  await api.continuePlan(plan.id);
  await useApp.getState().loadPlanTree(chatId);
  await startRun(chatId, PLAN_CONTINUE);
}

/** A turn ended with this plan's steps left (paused by itself, or stopped by Stop): Continue picks it up. */
export const planHalted = (plan: Plan) => plan.status === "paused" || plan.status === "stopped";

/** "Comment" (was "Keep planning", BU 4): the plan stays waiting and the cursor goes to the chat's
 *  composer, since a reply is what the model revises from. It used to decline
 *  the plan, after which nothing happened (4 Dec plan-mode run). */
export function keepPlanning(chatId: string) {
  useApp.getState().updateTabLayout((l) => openTab(l, chatTab(chatId)));
  // After the chat tab is on screen (on a phone the plan tab covered it).
  setTimeout(() => useApp.getState().focusComposer(), 0);
}

/** The plan the strip shows: the one waiting on the user, else (with no side
 *  panel to hold it, i.e. on a phone) this chat's own plan that is running or
 *  stopped. A finished plan leaves the strip. */
export function stripPlan(pending: Plan | null, tree: Plan[] | undefined, chatId: string, side: boolean): Plan | null {
  if (pending || side) return pending;
  const live = (tree ?? []).filter(
    (p) => p.chatId === chatId && !p.parentPlanId && ["approved", "executing", "paused", "stopped"].includes(p.status),
  );
  return live.sort((a, b) => b.createdAt - a.createdAt)[0] ?? null;
}

/**
 * The plan, pinned above the composer (0.22.1, reviews R and T).
 *
 * One line while it is out of the way — title, progress, the step in hand —
 * and the whole list when opened, with the controls a plan needs: approve,
 * edit, reorder, strike, stop after this step. It never takes the composer's
 * place: typing a reply is a first-class answer to a plan ("looks good, go
 * ahead" approves it; anything else goes to the model as feedback), so the
 * strip says which of the two a reply turned out to be.
 *
 * Edits save as they are made (`POST /api/plans/:id/steps`), so whichever way
 * the plan is then approved — this button, the Plan panel, a reply, the API —
 * it is the edited plan that runs. The Plan panel keeps the paged, full-detail
 * review for a plan whose steps carry real specifications.
 */
export function PlanStrip({ chatId }: { chatId: string }) {
  const pending = useApp((s) => s.pendingPlanByChat[chatId] ?? null);
  const tree = useApp((s) => s.planTreeByChat[chatId]);
  // On a desktop an approved plan moves to the Plan panel, so the chat keeps
  // the biggest view (30 Nov review, AN); a phone has no side to move it to.
  const side = !phoneNow();
  const plan = stripPlan(pending, tree, chatId, side);
  const waited = useRef<string | null>(null);
  const messages = useApp((s) => s.messagesByChat[chatId]);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  const unsent = useApp((s) => !!s.unsentByChat[chatId]?.length);
  const byMessage = useApp((s) => s.appSettings.planApproveByMessage);
  const setPlanSteps = useApp((s) => s.setPlanSteps);
  const requestPlanStop = useApp((s) => s.requestPlanStop);
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  const [open, setOpenRaw] = useState(false);
  // Opened through "Edit": the row buttons show without hovering, since after
  // pressing Edit nothing looked editable (and touch has no hover).
  const [editMode, setEditMode] = useState(false);
  const setOpen = (v: boolean) => {
    setOpenRaw(v);
    if (!v) setEditMode(false);
  };
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const steps = useMemo(() => (plan ? parsePlanSteps(plan) : []), [plan]);
  const revision = useRevision(plan);
  const allSkipped = steps.length > 0 && steps.every((s) => s.status === "skipped");

  // A reply to a waiting plan that did not approve it went to the model as
  // feedback; say so, so "why didn't it start?" has its answer on screen.
  const lastUserAt = useMemo(() => {
    const users = (messages ?? []).filter((m) => m.role === "user" && !m.zoneId);
    return users.at(-1)?.createdAt ?? 0;
  }, [messages]);

  // The waiting plan just left: if it is now running, open the Plan panel.
  useEffect(() => {
    if (pending) waited.current = pending.id;
    else if (side && waited.current && stripPlan(null, tree, chatId, false)?.id === waited.current) {
      waited.current = null;
      focusWorkspace("plan");
    }
  }, [pending, tree, chatId, side, focusWorkspace]);

  if (!plan) return null;
  const draft = plan.status === "draft";
  const done = steps.filter((s) => s.status === "done" || s.status === "skipped").length;
  const current = steps.find((s) => s.status === "in_progress") ?? steps.find((s) => s.status === "pending");
  const feedback = draft && lastUserAt >= plan.createdAt;

  const status = draft
    ? feedback
      ? streaming
        ? "Revising from your reply"
        : "Your reply went to the agent as feedback"
      : "Waiting for you"
    : plan.stopRequested
      ? "Stopping after this step"
      : planHalted(plan)
        ? plan.status === "paused" ? "Paused" : "Stopped"
        : plan.approvedVia === "message"
          ? "Approved from your message"
          : plan.status === "approved"
            ? "Approved"
            : "Running";

  const save = (next: PlanStep[]) =>
    setPlanSteps(chatId, plan.id, next).catch(reportError("Couldn't change the plan"));
  // Only a step not yet started is the user's to change mid-run; a draft's
  // steps are all pending.
  const editable = (s: PlanStep) => s.status === "pending";
  function move(i: number, d: number) {
    const j = i + d;
    if (j < 0 || j >= steps.length || !editable(steps[i]) || !editable(steps[j])) return;
    const next = [...steps];
    [next[i], next[j]] = [next[j], next[i]];
    void save(next);
  }
  function add() {
    const id = `new-${Date.now()}`;
    void save([...steps, { id, step: "New step", files: [], risk: "low", status: "pending" }]);
    setEditing(id);
    setOpen(true);
  }
  async function act(f: () => Promise<void>, what: string) {
    setBusy(true);
    try {
      await f();
    } catch (e) {
      reportError(what)(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div
      data-plan-strip
      className="@container mx-auto mb-2 max-w-3xl overflow-hidden rounded-lg border border-[var(--color-accent)]/35 bg-[var(--color-panel)] text-xs"
    >
      {/* On a phone in portrait the title and its status take the first row
          and the actions wrap beneath; one row left both cut to a few letters. */}
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-2.5 py-1.5">
        <button
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          title={open ? "Hide the steps" : "Show every step"}
          className="flex min-w-0 flex-1 basis-full items-center gap-2 overflow-hidden text-left sm:basis-0"
        >
          <ClipboardList size={13} className="shrink-0 text-[var(--color-accent)]" />
          <span className="min-w-[3rem] flex-1 truncate font-medium text-[var(--color-text)] sm:max-w-[14rem] sm:flex-initial"><CodeSpans text={plan.title || "Plan"} /></span>
          <span
            className={`min-w-0 max-w-[60%] shrink-0 truncate whitespace-nowrap rounded px-1.5 py-0.5 text-2xs sm:max-w-none ${
              draft ? "bg-[var(--color-accent)]/15 text-[var(--color-accent)]" : "bg-[var(--color-panel-hover)] text-[var(--color-text-muted)]"
            }`}
          >
            {status}
          </span>
          <span className="hidden shrink-0 tabular-nums text-[var(--color-text-muted)] sm:inline @max-[28rem]:hidden">
            {draft ? `${steps.length} steps` : `${done}/${steps.length}`}
          </span>
          {!draft && (
            <span className="h-1 w-12 shrink-0 overflow-hidden rounded-full bg-[var(--color-border)]">
              <span
                className="block h-full rounded-full bg-[var(--color-accent)] transition-transform"
                style={{ translate: `${steps.length ? (done / steps.length) * 100 - 100 : -100}%` }}
              />
            </span>
          )}
          {current && !open && (
            <span className="hidden min-w-0 shrink-[999] truncate text-[var(--color-text-muted)] sm:inline">
              {draft ? "1. " : "Now: "}
              {draft ? steps[0]?.step : current.step}
            </span>
          )}
        </button>
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {draft ? (
            <>
              <button
                onClick={() => {
                  setOpen(true);
                  setEditMode(true);
                }}
                className={`flex items-center gap-1 rounded px-2 py-0.5 coarse:min-h-11 coarse:min-w-11 coarse:justify-center ${CHROME_QUIET}`}
                title="Reorder, edit or remove steps"
                aria-label="Edit the plan"
              >
                <Pencil size={11} /> <span className="hidden sm:inline">Edit</span>
              </button>
              <button
                onClick={() => act(() => approveAndRun(chatId, plan, null, false), "Couldn't approve the plan")}
                disabled={busy || streaming || steps.length === 0 || allSkipped}
                title={allSkipped ? "Every step is skipped: bring one back, or discard the plan" : undefined}
                className={`flex items-center gap-1 rounded px-2.5 py-0.5 font-medium coarse:min-h-11 coarse:px-4 ${PRIMARY_ACTION}`}
              >
                <Check size={11} /> {approveLabel(plan.editedByUser)}
              </button>
            </>
          ) : plan.status === "approved" && !streaming && !busy && !unsent ? (
            // Approved, and the turn that carries it out never came: the link or the app went in between.
            <button onClick={() => act(() => startRun(chatId, PLAN_APPROVED), "Couldn't start the plan")} className={`flex items-center gap-1 rounded px-2.5 py-0.5 font-medium coarse:min-h-11 coarse:px-4 ${PRIMARY_ACTION}`}>
              <Play size={10} /> Start
            </button>
          ) : planHalted(plan) ? (
            <button
              onClick={() => act(() => continuePlanRun(chatId, plan), "Couldn't continue the plan")}
              disabled={busy || streaming}
              title="Carry on with the steps left"
              className={`flex items-center gap-1 rounded px-2.5 py-0.5 font-medium coarse:min-h-11 coarse:px-4 ${PRIMARY_ACTION}`}
            >
              <Play size={10} /> Continue
            </button>
          ) : (
            ["approved", "executing"].includes(plan.status) &&
            !plan.stopRequested && (
              <button
                onClick={() => act(() => requestPlanStop(chatId, plan.id), "Couldn't ask the run to stop")}
                disabled={busy}
                title="Let the step in hand finish, then stop"
                aria-label="Stop after step"
                className={`flex items-center gap-1 rounded px-2 py-0.5 coarse:min-h-11 coarse:min-w-11 coarse:justify-center ${CHROME_QUIET}`}
              >
                <Square size={10} /> <span className="hidden sm:inline">Stop after step</span>
              </button>
            )
          )}
          <button
            aria-expanded={open} onClick={() => setOpen(!open)}
            aria-label={open ? "Collapse the plan" : "Expand the plan"}
            className={`rounded p-1 coarse:flex coarse:size-11 coarse:items-center coarse:justify-center ${CHROME_QUIET}`}
          >
            {open ? <ChevronDown size={12} /> : <ChevronUp size={12} />}
          </button>
        </div>
      </div>

      {open && (
        <div className="border-t border-[var(--color-border)]">
          <ol className="max-h-[min(40vh,420px)] overflow-y-auto overscroll-contain px-2.5 py-1.5">
            {steps.map((s, i) => (
              <li key={s.id} className="group flex items-center gap-2 rounded px-1 py-0.5 hover:bg-[var(--color-panel-hover)]">
                <StepIcon status={s.status} index={i} />
                {editing === s.id ? (
                  <input
                    autoFocus
                    defaultValue={s.step}
                    aria-label={`Step ${i + 1}`}
                    onBlur={(e) => {
                      const text = e.target.value.trim();
                      setEditing(null);
                      if (text && text !== s.step) void save(steps.map((x) => (x.id === s.id ? { ...x, step: text } : x)));
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") e.currentTarget.blur();
                      if (e.key === "Escape") setEditing(null);
                    }}
                    className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]"
                  />
                ) : (
                  <span
                    title={s.intent ?? undefined}
                    className={`min-w-0 flex-1 truncate ${
                      s.status === "done" || s.status === "skipped"
                        ? "text-[var(--color-text-muted)] line-through"
                        : s.status === "in_progress"
                          ? "font-medium text-[var(--color-text)]"
                          : "text-[var(--color-text)]"
                    }`}
                  >
                    <CodeSpans text={s.step} />
                  </span>
                )}
                {editing !== s.id && (
                  <ChangeTag mark={revision?.marks[s.id]} />
                )}
                {(editable(s) || s.status === "skipped") && editing !== s.id && (
                  <SkipToggle
                    skipped={s.status === "skipped"}
                    index={i}
                    onToggle={(on) => useApp.getState().skipPlanStep(chatId, plan.id, s.id, on).catch(reportError("Couldn't skip the step"))}
                    className={s.status === "skipped" ? "" : `transition group-focus-within:opacity-100 group-hover:opacity-100 [@media(hover:none)]:opacity-100 ${editMode ? "opacity-100" : "opacity-0"}`}
                  />
                )}
                <RiskChip risk={s.risk} />
                {editable(s) && editing !== s.id && (
                  <span className={`flex shrink-0 items-center transition group-focus-within:opacity-100 group-hover:opacity-100 [@media(hover:none)]:opacity-100 ${editMode ? "opacity-100" : "opacity-0"}`}>
                    <Icon label={`Move step ${i + 1} up`} onClick={() => move(i, -1)} disabled={i === 0 || !editable(steps[i - 1])}>
                      <ArrowUp size={11} />
                    </Icon>
                    <Icon label={`Move step ${i + 1} down`} onClick={() => move(i, 1)} disabled={i === steps.length - 1}>
                      <ArrowDown size={11} />
                    </Icon>
                    <Icon label={`Edit step ${i + 1}`} onClick={() => setEditing(s.id)}>
                      <Pencil size={11} />
                    </Icon>
                    <Icon label={`Remove step ${i + 1}`} onClick={() => void save(steps.filter((x) => x.id !== s.id))}>
                      <Trash2 size={11} />
                    </Icon>
                  </span>
                )}
              </li>
            ))}
          </ol>
          <RemovedSteps removed={revision?.removed} className="px-2.5 pb-1.5" />
          <div className="flex flex-wrap items-center gap-2 border-t border-[var(--color-border)] px-2.5 py-1.5">
            <button onClick={add} className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}>
              <Plus size={11} /> Add step
            </button>
            <button
              onClick={() => focusWorkspace("plan")}
              title="Step details, in the Plan panel"
              className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
            >
              <Maximize2 size={10} /> Full detail
            </button>
            {draft && (
              <button
                onClick={() => keepPlanning(chatId)}
                title="Say what to change; the plan waits for you"
                className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
              >
                <MessageSquare size={11} /> Comment
              </button>
            )}
            {draft && <DiscardPlan plan={plan} />}
            <span className="ml-auto text-2xs text-[var(--color-text-muted)]">
              {draft
                ? byMessage
                  ? "Or reply: “go ahead” approves, anything else is feedback."
                  : "Or reply with what to change."
                : "Edits reach the run at its next step."}
            </span>
          </div>
        </div>
      )}
    </div>
  );
}

function StepIcon({ status, index }: { status: PlanStep["status"]; index: number }) {
  const cls = "h-3.5 w-3.5 shrink-0";
  if (status === "done") return <Check className={`${cls} text-green-500`} />;
  if (status === "in_progress") return <CircleDot className={`${cls} animate-pulse text-[var(--color-accent)]`} />;
  if (status === "skipped") return <Minus className={`${cls} text-[var(--color-text-muted)]`} />;
  if (status === "failed") return <X className={`${cls} text-[var(--color-danger-ink)]`} />;
  return <span className="w-4 shrink-0 text-right text-2xs tabular-nums text-[var(--color-text-muted)]">{index + 1}</span>;
}

function Icon({
  label,
  onClick,
  disabled,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      title={label}
      className={`rounded p-0.5 ${CHROME_QUIET} disabled:opacity-30`}
    >
      {children}
    </button>
  );
}
