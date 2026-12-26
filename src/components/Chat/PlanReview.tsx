import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  BookOpen,
  Check,
  ChevronLeft,
  ChevronRight,
  ClipboardList,
  FileText,
  List,
  MessageSquare,
  Pencil,
  Plus,
  RotateCcw,
  ShieldAlert,
  SquareArrowOutUpRight,
  Target,
  Trash2,
  X,
} from "lucide-react";
import type { Plan, PlanStep } from "@/lib/types";
import { parsePlanSteps } from "@/lib/types";
import { Markdown } from "@/components/Renderers/Markdown";
import { openPath } from "@/lib/tauri";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { usePersistentBool } from "@/lib/uiState";
import { reportError } from "@/lib/reportError";
import { approveLabel, mergeSteps, previousVersion, stepChanges } from "@/lib/planReview";
import { useApp } from "@/store/app";
import { CodeSpans } from "@/components/common/CodeSpans";

/**
 * The plan the model filed, waiting on the user (0.12.0, rebuilt in 0.14.6).
 *
 * Every planning harness worth copying ends with prose and a yes/no. This one
 * ends with the plan as a list the user can actually rewrite — reorder a step,
 * strike one, fix the wording, add the step the model missed — because a plan
 * you can only accept or reject is still the model's plan. What is approved is
 * what gets executed: the steps below are written back to the plan row and fed
 * to the executing turn from there, so an edit here is binding rather than a
 * comment the model may or may not honour.
 *
 * Two things changed in 0.14.6, both because a plan is now a document rather
 * than a list of headings.
 *
 * **It is paged.** A step carries a specification — several paragraphs, often a
 * table — and eight of those stacked vertically is a page nobody reads. One
 * step at a time, with the rail above it for jumping and reordering, is the
 * shape that matches how the thing is actually reviewed: you read step 3,
 * decide about step 3, move on.
 *
 * **It is bounded.** The card used to grow to whatever the plan needed and
 * shove the transcript off the top of the window, taking the composer with it —
 * so the only way to object was the "Keep planning" button (now "Comment"), and the wheel did
 * nothing anywhere near it because the region was not a scroll container at
 * all. It now has a ceiling and scrolls inside it, the detail pane scrolls
 * inside *that*, and the composer stays where it was: typing an objection is a
 * better answer than a button, and it was the one thing the layout forbade.
 */
export function PlanReview({
  plan,
  busy,
  onApprove,
  onKeepPlanning,
  full,
}: {
  plan: Plan;
  busy?: boolean;
  onApprove: (steps: PlanStep[], edited: boolean) => void;
  onKeepPlanning: () => void;
  /** In a tab of its own (BD 7): every step at once by default, and no ceiling. */
  full?: boolean;
}) {
  // Keyed on the plan and its saved steps, not the object: a reload of the
  // same plan (the plan tab opening) must not throw away edits made here.
  const original = useMemo(() => parsePlanSteps(plan), [plan.id, plan.steps]); // eslint-disable-line react-hooks/exhaustive-deps
  const [steps, setSteps] = useState<PlanStep[]>(original);
  const [editingId, setEditingId] = useState<string | null>(null);
  // Focus is in the open step's fields.
  const [typing, setTyping] = useState(false);
  // Which step is on screen. Held by id rather than index so reordering the
  // list keeps the reader on the step they were reading.
  const [cursorId, setCursorId] = useState<string | null>(original[0]?.id ?? null);
  const [onContext, setOnContext] = useState(false);
  // Paged or all-at-once. Persisted: someone who prefers the whole list should
  // not have to say so again on the next plan.
  const [storedList, setStoredList] = usePersistentBool("planReviewList", false);
  const [tabList, setTabList] = useState(true);
  const [listView, setListView] = full ? [tabList, setTabList] : [storedList, setStoredList];
  const scrollRef = useRef<HTMLDivElement>(null);

  const context = plan.context?.trim() || "";

  // The plan as the model proposed it, for "Reset to the proposal": edits are
  // saved as they are made (below), so the saved steps stop being that.
  const proposal = useRef<{ id: string; steps: PlanStep[] }>({ id: plan.id, steps: original });
  if (proposal.current.id !== plan.id) proposal.current = { id: plan.id, steps: original };

  // A newer plan replacing this one (the model revised after a rejection)
  // resets the editor — otherwise the user would be editing the old proposal.
  // The same plan's steps changing (an edit saved here or in the strip) only
  // refreshes them: the reader keeps their place (4 Dec plan-mode run).
  useEffect(() => {
    setSteps(original);
    setEditingId(null);
    setCursorId(original[0]?.id ?? null);
    // The steps first, not Context (BU 5): the steps are what is being
    // decided; Context stays a click away in the rail.
    setOnContext(false);
  }, [plan.id]); // eslint-disable-line react-hooks/exhaustive-deps
  // An open step keeps what is typed in it; what was changed elsewhere (the strip, another screen) comes in around it.
  const agreed = useRef({ id: plan.id, steps: original });
  useEffect(() => {
    const was = agreed.current;
    agreed.current = { id: plan.id, steps: original };
    if (was.id !== plan.id) return;
    const next = mergeSteps(was.steps, steps, original);
    setSteps(next);
    if (!next.some((s) => s.id === editingId)) setEditingId(null);
  }, [original]); // eslint-disable-line react-hooks/exhaustive-deps

  // Edits are saved to the plan as they are made, as the strip's are, so every
  // way of approving it ("Approve" in the strip, "go ahead" in the composer)
  // runs what is on screen, and a reload keeps them. Not while a step's fields
  // are being typed in; leaving them is enough, as pressing "Approve" does.
  const setPlanSteps = useApp((s) => s.setPlanSteps);
  useEffect(() => {
    if ((editingId && typing) || JSON.stringify(steps) === JSON.stringify(original)) return;
    if (!steps.every((s) => s.step.trim())) return;
    void setPlanSteps(plan.chatId, plan.id, steps).catch(reportError("Couldn't save the plan"));
  }, [steps, editingId, typing]); // eslint-disable-line react-hooks/exhaustive-deps

  const changedHere = useMemo(
    () => JSON.stringify(steps) !== JSON.stringify(proposal.current.steps),
    [steps, plan.id], // eslint-disable-line react-hooks/exhaustive-deps
  );
  // Edited before this panel opened (the strip, a reload): the saved plan says so.
  const edited = changedHere || plan.editedByUser;
  const revision = useRevision(plan);

  const index = Math.max(0, steps.findIndex((s) => s.id === cursorId));
  const current = steps[index] ?? null;

  function go(to: number) {
    if (to < 0) {
      if (context) setOnContext(true);
      return;
    }
    const clamped = Math.min(Math.max(to, 0), steps.length - 1);
    const next = steps[clamped];
    if (!next) return;
    setOnContext(false);
    setEditingId(null);
    setCursorId(next.id);
    // A long step scrolled halfway down should not leave the next one opening
    // mid-paragraph.
    scrollRef.current?.scrollTo({ top: 0 });
  }

  function move(i: number, delta: number) {
    const to = i + delta;
    if (to < 0 || to >= steps.length) return;
    const next = [...steps];
    [next[i], next[to]] = [next[to], next[i]];
    setSteps(next);
  }
  function remove(id: string) {
    setSteps((s) => {
      const next = s.filter((x) => x.id !== id);
      if (id === cursorId) setCursorId(next[Math.min(index, next.length - 1)]?.id ?? null);
      return next;
    });
  }
  function patch(id: string, fields: Partial<PlanStep>) {
    setSteps((s) => s.map((x) => (x.id === id ? { ...x, ...fields } : x)));
  }
  function add() {
    // A locally-minted id is fine: the backend keeps whatever id it is given
    // and only ever uses it to match a step to its live status.
    const id = `new-${Date.now()}-${steps.length}`;
    setSteps((s) => [...s, { id, step: "", files: [], risk: "low", status: "pending" }]);
    setEditingId(id);
    setCursorId(id);
    setOnContext(false);
    if (listView && !full) setListView(false);
  }

  const allSkipped = steps.length > 0 && steps.every((s) => s.status === "skipped");
  const canApprove = steps.length > 0 && !allSkipped && steps.every((s) => s.step.trim().length > 0);
  const thin = steps.filter((s) => !s.detail?.trim()).length;

  return (
    /* A fixed height: without one the card resizes on every page turn — tall
       for a step with three screens of specification, short for the next one —
       and the Approve button moves under the pointer between them. It is the
       Plan panel's height, not a fraction of it: at 46vh the heading and the
       buttons left a step's specification about 60px while the panel stood
       empty below (4 Dec plan-mode run). */
    <div
      className={`flex flex-col overflow-hidden rounded-lg border border-[var(--color-accent)]/40 bg-[var(--color-panel)] ${
        full ? "min-h-0 flex-1" : "h-[min(calc(100dvh-11rem),760px)] min-h-[15rem]"
      }`}
    >
      {/* ── Header ─────────────────────────────────────────────────────── */}
      <div className="shrink-0 border-b border-[var(--color-border)] px-3 pb-2 pt-2.5">
        <div className="flex items-start gap-2">
          <ClipboardList size={16} className="mt-0.5 shrink-0 text-[var(--color-accent)]" />
          <div className="min-w-0 flex-1">
            <div className="truncate text-sm font-medium"><CodeSpans text={plan.title || "Plan"} /></div>
            {plan.goal && (
              <div className="mt-0.5 text-xs text-[var(--color-text-muted)]"><CodeSpans text={plan.goal} /></div>
            )}
          </div>
          {plan.docPath && (
            <button
              onClick={() => void openPath(plan.docPath!).catch(reportError("Couldn't open it"))}
              title={`Open the plan document — ${plan.docPath}`}
              className={`shrink-0 rounded p-1 ${CHROME_QUIET}`}
              aria-label="Open the plan document"
            >
              <SquareArrowOutUpRight size={12} />
            </button>
          )}
          <button
            onClick={() => setListView(!listView)}
            title={listView ? "Read the steps one at a time" : "See every step at once"}
            className={`shrink-0 rounded p-1 ${CHROME_QUIET}`}
            aria-label={listView ? "Paged view" : "List view"}
          >
            {listView ? <BookOpen size={12} /> : <List size={12} />}
          </button>
        </div>

        {!listView && (
          <StepRail
            steps={steps}
            index={index}
            onContext={onContext}
            hasContext={!!context}
            onPick={(i) => go(i)}
            onPickContext={() => setOnContext(true)}
          />
        )}
      </div>

      {/* ── Body: bounded, and where all the scrolling happens ──────────
          `overflow-hidden` rather than `overflow-y-auto`, because the paged
          view wants its *detail pane* to take the leftover height and scroll
          there — so the step's heading, its risk chip and its move/edit/remove
          buttons stay pinned while you read three screens of specification.
          The other views scroll as a whole, which is right for them.

          A flex column, and every view below is a flex *item* of it — not a
          `h-full` block. `height: 100%` against a parent whose height came from
          the flex algorithm does not resolve here: it falls back to auto, the
          view grows past its container, and `overflow-hidden` clips the
          specification instead of scrolling it. A flex item's main size is
          definite, so `min-h-0 flex-1` gets the height `h-full` only appeared
          to. */}
      <div ref={scrollRef} className="flex min-h-0 flex-1 flex-col overflow-hidden px-3 py-2.5">
        {listView && full ? (
          // The tab has the room the panel lacks: every step's whole page, one column.
          <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
            {context && (
              <div>
                <SectionLabel icon={<BookOpen size={11} />} text="Context, assumptions and open questions" />
                <Markdown source={context} className="mz-plan-prose" fontSize="0.78rem" plainTables />
              </div>
            )}
            {steps.map((s, i) => (
              <div key={s.id} data-plan-step className="flex flex-col not-first:border-t not-first:border-[var(--color-border)] not-first:pt-3">
                {editingId === s.id ? (
                  <StepEditor step={s} index={i} onChange={(fields) => patch(s.id, fields)} onDone={() => setEditingId(null)} onTyping={setTyping} />
                ) : (
                  <StepPage
                    mark={revision?.marks[s.id]}
                    step={s}
                    index={i}
                    count={steps.length}
                    onEdit={() => setEditingId(s.id)}
                    onMove={(d) => move(i, d)}
                    onRemove={() => remove(s.id)}
                    onSkip={(on) => patch(s.id, { status: on ? "skipped" : "pending" })}
                  />
                )}
              </div>
            ))}
          </div>
        ) : listView ? (
          <ol className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto">
            {steps.map((s, i) => (
              <li key={s.id}>
                <CompactRow
                  mark={revision?.marks[s.id]}
                  step={s}
                  index={i}
                  count={steps.length}
                  onOpen={() => { setListView(false); go(i); }}
                  onMove={(d) => move(i, d)}
                  onRemove={() => remove(s.id)}
                  onSkip={(on) => patch(s.id, { status: on ? "skipped" : "pending" })}
                />
              </li>
            ))}
            {steps.length === 0 && (
              <li className="py-4 text-center text-xs italic text-[var(--color-text-muted)]">
                Every step was removed — add one, or comment on the plan.
              </li>
            )}
          </ol>
        ) : onContext && context ? (
          <div className="min-h-0 flex-1 overflow-y-auto">
            <SectionLabel icon={<BookOpen size={11} />} text="Context, assumptions and open questions" />
            <Markdown source={context} className="mz-plan-prose" fontSize="0.78rem" plainTables />
          </div>
        ) : current ? (
          editingId === current.id ? (
            <div className="min-h-0 flex-1 overflow-y-auto">
              <StepEditor
                step={current}
                index={index}
                onChange={(fields) => patch(current.id, fields)}
                onDone={() => setEditingId(null)}
                onTyping={setTyping}
              />
            </div>
          ) : (
            <StepPage
              mark={revision?.marks[current.id]}
              step={current}
              index={index}
              count={steps.length}
              onEdit={() => setEditingId(current.id)}
              onMove={(d) => move(index, d)}
              onRemove={() => remove(current.id)}
              onSkip={(on) => patch(current.id, { status: on ? "skipped" : "pending" })}
            />
          )
        ) : (
          <div className="py-4 text-center text-xs italic text-[var(--color-text-muted)]">
            Every step was removed — add one, or comment on the plan.
          </div>
        )}
      </div>

      {/* ── Footer ─────────────────────────────────────────────────────── */}
      <div className="shrink-0 border-t border-[var(--color-border)] px-3 py-2">
        {!listView && steps.length > 0 && (
          <div className="mb-2 flex items-center gap-2">
            <button
              onClick={() => (onContext ? undefined : go(index - 1))}
              disabled={onContext || (index === 0 && !context)}
              className={`flex items-center gap-1 rounded px-2 py-1 text-xs ${CHROME_QUIET} disabled:opacity-30`}
            >
              <ChevronLeft size={12} /> Back
            </button>
            <span className="text-2xs text-[var(--color-text-muted)]">
              {onContext ? "Context" : `Step ${index + 1} of ${steps.length}`}
            </span>
            <button
              onClick={() => (onContext ? go(0) : go(index + 1))}
              disabled={!onContext && index >= steps.length - 1}
              className={`flex items-center gap-1 rounded px-2 py-1 text-xs ${CHROME_QUIET} disabled:opacity-30`}
            >
              Next <ChevronRight size={12} />
            </button>
          </div>
        )}

        <RemovedSteps removed={revision?.removed} className="mb-1.5" />
        {/* One row down to a narrow panel: below 26rem the secondary buttons
            drop their words and keep their icons (mz-plan-foot in styles.css);
            only a pane too thin for that wraps. */}
        <div className="mz-plan-foot">
        <div className="mz-plan-foot-row flex flex-wrap items-center gap-2">
          <button
            onClick={add}
            aria-label="Add step"
            title="Add step"
            className={`flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-xs ${CHROME_QUIET}`}
          >
            <Plus size={11} /> <span className="mz-plan-foot-label">Add step</span>
          </button>
          {changedHere && (
            <button
              onClick={() => { setSteps(proposal.current.steps); setEditingId(null); }}
              aria-label="Reset to the proposal"
              title="Reset to the proposal"
              className={`flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-xs ${CHROME_QUIET}`}
            >
              <RotateCcw size={11} /> <span className="mz-plan-foot-label">Reset to the proposal</span>
            </button>
          )}
          <div className="ml-auto flex flex-wrap items-center justify-end gap-2">
            <DiscardPlan plan={plan} className="text-xs" />
            <button
              onClick={onKeepPlanning}
              title="Say what to change; the plan waits for you"
              aria-label="Comment"
              disabled={busy}
              className={`flex items-center gap-1 rounded border border-[var(--color-border)] px-2.5 py-1 text-xs ${CHROME_QUIET} disabled:opacity-50`}
            >
              <MessageSquare size={11} /> <span className="mz-plan-foot-label">Comment</span>
            </button>
            <button
              onClick={() => onApprove(steps, edited)}
              disabled={busy || !canApprove}
              title={canApprove ? undefined : allSkipped ? "Every step is skipped: bring one back, or discard the plan" : "Every step needs some text"}
              aria-label={approveLabel(edited)}
              className={`flex items-center gap-1 whitespace-nowrap rounded px-3 py-1 text-xs font-medium ${PRIMARY_ACTION}`}
            >
              <Check size={12} /> <span className="mz-plan-foot-long">{approveLabel(edited)}</span>
              <span className="mz-plan-foot-short">Approve</span>
            </button>
          </div>
        </div>
        </div>

        <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
          {edited
            ? "Approving runs your edited steps, not the model's original."
            : thin > 0 && thin * 2 > steps.length
              ? "Most steps have no detail. Say what is missing in the chat and the model fills it in."
              : "Approving runs these steps in order. Say what is wrong in the chat to revise."}
        </p>
      </div>
    </div>
  );
}

/**
 * The numbered rail. Doubles as the overview a paged view otherwise loses: how
 * many steps there are, which ones are risky, and where you are among them.
 */
function StepRail({
  steps,
  index,
  onContext,
  hasContext,
  onPick,
  onPickContext,
}: {
  steps: PlanStep[];
  index: number;
  onContext: boolean;
  hasContext: boolean;
  onPick: (index: number) => void;
  onPickContext: () => void;
}) {
  if (steps.length === 0) return null;
  return (
    <div className="mt-2 flex items-center gap-1 overflow-x-auto pb-0.5">
      {hasContext && (
        <button
          onClick={onPickContext}
          title="Context, assumptions and open questions"
          className={`flex h-5 shrink-0 items-center rounded px-1.5 text-2xs transition ${
            onContext
              ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]"
              : `border border-[var(--color-border)] ${CHROME_QUIET}`
          }`}
        >
          Context
        </button>
      )}
      {steps.map((s, i) => {
        const active = !onContext && i === index;
        const risky = s.risk === "high" || s.risk === "medium";
        return (
          <button
            key={s.id}
            aria-current={active || undefined} onClick={() => onPick(i)}
            title={s.step || "empty step"}
            className={`flex h-5 w-5 shrink-0 items-center justify-center rounded text-2xs transition ${
              active
                ? "bg-[var(--color-accent-fill)] font-medium text-[var(--color-on-accent)]"
                : risky
                  ? `border ${s.risk === "high" ? "border-[var(--color-danger)]/60" : "border-amber-400/60"} ${CHROME_QUIET}`
                  : `border border-[var(--color-border)] ${CHROME_QUIET}`
            }`}
          >
            {i + 1}
          </button>
        );
      })}
    </div>
  );
}

/** One step, read in full: the heading, then the specification under it. */
function StepPage({
  step,
  index,
  count,
  onEdit,
  onMove,
  onRemove,
  onSkip,
  mark,
}: {
  step: PlanStep;
  index: number;
  count: number;
  mark?: StepMark;
  onEdit: () => void;
  onMove: (delta: number) => void;
  onRemove: () => void;
  onSkip: (on: boolean) => void;
}) {
  const detail = step.detail?.trim() || "";
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {/* Too narrow for both: the buttons go under the title, which was squeezed to a letter a line on a phone. */}
      <div className="flex shrink-0 flex-wrap items-start gap-x-2">
        <span className="mt-[0.1875rem] shrink-0 text-2xs tabular-nums text-[var(--color-text-muted)]">
          {index + 1}.
        </span>
        <div className="min-w-0 flex-1 basis-48">
          <div className={`text-sm font-medium ${step.status === "skipped" ? "text-[var(--color-text-muted)] line-through" : "text-[var(--color-text)]"}`}>
            {step.step ? <CodeSpans text={step.step} /> : <span className="italic text-[var(--color-text-muted)]">empty step</span>}
            <ChangeTag mark={mark} />
          </div>
          {step.intent && (
            <div className="mt-0.5 text-2xs text-[var(--color-text-muted)]">{step.intent}</div>
          )}
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          <RiskChip risk={step.risk} />
          <SkipToggle skipped={step.status === "skipped"} index={index} onToggle={onSkip} />
          <IconBtn label="Move up" onClick={() => onMove(-1)} disabled={index === 0}>
            <ArrowUp size={11} />
          </IconBtn>
          <IconBtn label="Move down" onClick={() => onMove(1)} disabled={index === count - 1}>
            <ArrowDown size={11} />
          </IconBtn>
          <IconBtn label="Edit" onClick={onEdit}>
            <Pencil size={11} />
          </IconBtn>
          <IconBtn label="Remove" onClick={onRemove}>
            <Trash2 size={11} />
          </IconBtn>
        </div>
      </div>

      {/* Everything except the heading scrolls together in what is left of the
          card. Only the heading and its buttons are pinned, because those are
          the navigation — pinning the acceptance line and the file chips too
          looked tidier and left the specification about 90px to live in, which
          is the one thing on this card anybody came to read. */}
      <div className="flex min-h-[4rem] flex-1 flex-col gap-2 overflow-y-auto overscroll-contain">
        {detail ? (
          <div className="rounded border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-2.5 py-2">
            <Markdown source={detail} className="mz-plan-prose" fontSize="0.78rem" plainTables />
          </div>
        ) : (
          <div className="rounded border border-dashed border-[var(--color-border)] px-2.5 py-2 text-2xs italic text-[var(--color-text-muted)]">
            No detail — the model gave this step a heading and nothing else.
          </div>
        )}

        {step.acceptance && (
          <div className="flex shrink-0 items-start gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-2.5 py-1.5">
            <Target size={11} className="mt-[0.1875rem] shrink-0 text-[var(--color-accent)]" />
            <div className="min-w-0 text-2xs text-[var(--color-text-muted)]">
              <span className="font-medium text-[var(--color-text)]">Done when </span>
              {step.acceptance}
            </div>
          </div>
        )}

        {(step.files?.length ?? 0) > 0 && (
          <div className="flex shrink-0 flex-wrap gap-1">
            {step.files.map((f) => (
              <span
                key={f}
                className="inline-flex items-center gap-1 rounded bg-[var(--color-panel-hover)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]"
              >
                <FileText size={9} /> {f}
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

/** The whole plan at a glance — for reordering and striking, not for reading. */
function CompactRow({
  step,
  index,
  count,
  onOpen,
  onMove,
  onRemove,
  onSkip,
  mark,
}: {
  step: PlanStep;
  index: number;
  count: number;
  mark?: StepMark;
  onOpen: () => void;
  onMove: (delta: number) => void;
  onRemove: () => void;
  onSkip: (on: boolean) => void;
}) {
  const detailLen = step.detail?.trim().length ?? 0;
  return (
    <div className="group flex items-start gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-2.5 py-1.5">
      <span className="mt-0.5 w-4 shrink-0 text-right text-2xs tabular-nums text-[var(--color-text-muted)]">
        {index + 1}
      </span>
      <button onClick={onOpen} className="min-w-0 flex-1 text-left">
        <div className={`truncate text-xs ${step.status === "skipped" ? "text-[var(--color-text-muted)] line-through" : "text-[var(--color-text)]"}`}>
          {step.step ? <CodeSpans text={step.step} /> : <span className="italic text-[var(--color-text-muted)]">empty step</span>}
          <ChangeTag mark={mark} />
        </div>
        <div className="truncate text-2xs text-[var(--color-text-muted)]">
          {detailLen > 0 ? `${step.intent ? `${step.intent} · ` : ""}${detailLen} characters of detail` : "no detail"}
        </div>
      </button>
      <SkipToggle skipped={step.status === "skipped"} index={index} onToggle={onSkip} />
      <RiskChip risk={step.risk} />
      <div className="mz-reveal flex shrink-0 items-center gap-0.5 opacity-0 transition coarse:opacity-100 group-hover:opacity-100">
        <IconBtn label="Move up" onClick={() => onMove(-1)} disabled={index === 0}>
          <ArrowUp size={11} />
        </IconBtn>
        <IconBtn label="Move down" onClick={() => onMove(1)} disabled={index === count - 1}>
          <ArrowDown size={11} />
        </IconBtn>
        <IconBtn label="Remove" onClick={onRemove}>
          <Trash2 size={11} />
        </IconBtn>
      </div>
    </div>
  );
}

function SectionLabel({ icon, text }: { icon: React.ReactNode; text: string }) {
  return (
    <div className="mb-1.5 flex items-center gap-1.5 text-2xs font-medium text-[var(--color-text-muted)]">
      {icon}
      {text}
    </div>
  );
}

function StepEditor({
  step,
  index,
  onChange,
  onDone,
  onTyping,
}: {
  step: PlanStep;
  index: number;
  onChange: (fields: Partial<PlanStep>) => void;
  onDone: () => void;
  onTyping: (on: boolean) => void;
}) {
  return (
    <div className="flex flex-col gap-1.5" onFocus={() => onTyping(true)} onBlur={() => onTyping(false)}>
      <div className="flex items-center gap-2">
        <span className="text-2xs tabular-nums text-[var(--color-text-muted)]">{index + 1}.</span>
        <input
          autoFocus
          value={step.step}
          placeholder="What is done in this step"
          onChange={(e) => onChange({ step: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Enter") onDone();
          }}
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
        />
        <button
          onClick={onDone}
          className={`rounded p-1 ${CHROME_QUIET}`}
          aria-label="Done editing"
          title="Done editing"
        >
          <X size={12} />
        </button>
      </div>
      <input
        value={step.intent ?? ""}
        placeholder="Why this step exists (one line)"
        onChange={(e) => onChange({ intent: e.target.value })}
        className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-2xs outline-none focus:border-[var(--color-accent)]"
      />
      <textarea
        value={step.detail ?? ""}
        placeholder="The specification — approach, alternatives rejected, concrete parameters. Markdown."
        onChange={(e) => onChange({ detail: e.target.value })}
        rows={8}
        className="w-full resize-y rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 font-mono text-2xs leading-relaxed outline-none focus:border-[var(--color-accent)]"
      />
      <input
        value={step.acceptance ?? ""}
        placeholder="Done when… (how anyone tells this step is actually finished)"
        onChange={(e) => onChange({ acceptance: e.target.value })}
        className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-2xs outline-none focus:border-[var(--color-accent)]"
      />
      <div className="flex items-center gap-2">
        <input
          // Not `value`: the list drops an empty last name, and with it the comma just typed.
          defaultValue={step.files?.join(", ") ?? ""}
          placeholder="Files (comma separated)"
          onChange={(e) =>
            onChange({
              files: e.target.value
                .split(",")
                .map((f) => f.trim())
                .filter(Boolean),
            })
          }
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-2xs outline-none focus:border-[var(--color-accent)]"
        />
        <select
          value={step.risk}
          onChange={(e) => onChange({ risk: e.target.value as PlanStep["risk"] })}
          className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-1.5 py-1 text-2xs outline-none"
        >
          <option value="low">low risk</option>
          <option value="medium">medium risk</option>
          <option value="high">high risk</option>
        </select>
      </div>
    </div>
  );
}

/** Risk is the column the user reads first, so it is a chip and not a word. */
/** A step's Skip toggle (BU 1), in the strip and the panel: a skipped step is shown as skipped and not run. */
/** "Discard plan" (BU 4): the user's "never mind", confirmed in place rather
 *  than in a dialog. The plan is declined and the chat leaves plan mode. */
export function DiscardPlan({ plan, className = "" }: { plan: Plan; className?: string }) {
  const [asking, setAsking] = useState(false);
  const discard = useApp((s) => s.discardPlan);
  if (!asking)
    return (
      <button
        onClick={() => setAsking(true)}
        title="Throw this plan away and leave plan mode"
        aria-label="Discard plan"
        className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET} ${className}`}
      >
        <Trash2 size={11} /> <span className="mz-plan-foot-label">Discard plan</span>
      </button>
    );
  return (
    <span
      role="group"
      aria-label="Discard the plan?"
      onKeyDown={(e) => e.key === "Escape" && setAsking(false)}
      className={`flex items-center gap-1 ${className}`}
    >
      <span className="mz-plan-foot-label text-[var(--color-text-muted)]">Discard the plan?</span>
      <button
        onClick={() => discard(plan.chatId, plan.id).catch(reportError("Couldn't discard the plan"))}
        className="rounded px-1.5 py-0.5 font-medium text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)]/10"
      >
        Discard
      </button>
      <button autoFocus onClick={() => setAsking(false)} className={`rounded px-1.5 py-0.5 ${CHROME_QUIET}`}>
        Cancel
      </button>
    </span>
  );
}

type StepMark = "new" | "changed";

/** What a revised plan changed against the version before it, until it is
 *  approved (BU 3). */
export function useRevision(plan: Plan | null) {
  const tree = useApp((s) => (plan ? s.planTreeByChat[plan.chatId] : undefined));
  return useMemo(() => {
    if (!plan || plan.status !== "draft") return null;
    const prev = previousVersion(tree, plan);
    return prev ? stepChanges(parsePlanSteps(prev), parsePlanSteps(plan)) : null;
  }, [plan, tree]);
}

/** A small "new" or "changed" tag beside a revised step's title (BU 3). */
export function ChangeTag({ mark }: { mark?: StepMark }) {
  if (!mark) return null;
  return (
    <span
      title={mark === "new" ? "Not in the version before this one" : "Different from the version before this one"}
      className="ml-1.5 inline-block shrink-0 rounded bg-[var(--color-accent)]/15 px-1 align-middle text-2xs font-normal not-italic text-[var(--color-accent)] no-underline"
    >
      {mark}
    </span>
  );
}

/** The steps a revision dropped, under its list (BU 3). */
export function RemovedSteps({ removed, className = "" }: { removed?: string[]; className?: string }) {
  if (!removed?.length) return null;
  return (
    <div className={`text-2xs text-[var(--color-text-muted)] ${className}`}>
      Removed since the last version: {removed.map((t, i) => (
        <span key={i}>{i > 0 && "; "}<CodeSpans text={t} /></span>
      ))}
    </div>
  );
}

export function SkipToggle({ skipped, index, onToggle, className = "" }: { skipped: boolean; index: number; onToggle: (on: boolean) => void; className?: string }) {
  return (
    <button
      type="button"
      onClick={() => onToggle(!skipped)}
      aria-pressed={skipped}
      title={skipped ? `Step ${index + 1} is skipped: click to run it after all` : `Skip step ${index + 1}: it won't be run`}
      className={`shrink-0 rounded px-1.5 py-px text-2xs ${
        skipped ? "bg-[var(--color-panel-hover)] text-[var(--color-text-muted)] hover:text-[var(--color-text)]" : CHROME_QUIET
      } ${className}`}
    >
      {skipped ? "Skipped" : "Skip"}
    </button>
  );
}

export function RiskChip({ risk }: { risk: PlanStep["risk"] }) {
  if (risk === "low") return null;
  const high = risk === "high";
  return (
    <span
      title={high ? "Getting this wrong is expensive" : undefined}
      className={`flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-2xs ${
        high
          ? "bg-[var(--color-danger)]/15 text-[var(--color-danger-ink)]"
          : "bg-amber-400/15 text-amber-400"
      }`}
    >
      <ShieldAlert size={9} /> {high ? "High risk" : "Medium risk"}
    </span>
  );
}

function IconBtn({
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
      className={`rounded p-1 ${CHROME_QUIET} disabled:opacity-30`}
    >
      {children}
    </button>
  );
}
