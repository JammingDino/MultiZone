import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { backToComposer, isTyping } from "@/lib/keyboard";
import { draftOf } from "@/lib/drafts";
import { KeptScope, useKept } from "@/lib/kept";
import {
  Brain,
  CheckCircle2,
  AlertCircle,
  AlertTriangle,
  Loader2,
  HelpCircle,
  Send,
  Redo2,
  Square,
  ShieldQuestion,
} from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import type { Step, ToolStep, ThinkingStep } from "@/lib/grouping";
import { analyzeToolStep, setupIssueWords, runningWords } from "@/lib/stepSummary";
import { useToolName } from "@/lib/useToolName";
import { useAppWords } from "@/lib/useAppWords";
import { useThrottledStreaming } from "@/lib/useThrottledStreaming";
import { MathPlotBlock, toMathPlotData } from "@/components/Renderers/MathPlotBlock";
import { ChartBlock, ChartError } from "@/components/Renderers/ChartBlock";
import { toChartData } from "@/lib/chart";
import { MermaidBlock, type MermaidAutoFix } from "@/components/Renderers/MermaidBlock";
import { SavedFileChip } from "@/components/Renderers/SavedFileChip";
import { PlanBlock, PlanCard, toPlanData, toPlanProposal } from "@/components/Renderers/PlanBlock";
import { CheatsheetBlock, FlashcardDeckBlock, OnScratchpad, ProbeBlock, QuizBlock, toDeckData, toQuizData, toSheetData } from "@/components/Renderers/StudyBlocks";
import { ToolVisual, hasToolVisual } from "./visuals/ToolVisual";
import { BrowserVisual } from "./visuals/BrowserVisual";
import { RememberedLine } from "./visuals/StateVisual";
import { familyIcon } from "./visuals/familyIcon";
import { ToolChangedFiles, useToolChangeCount } from "./TurnChanges";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { refreshChatsSoon, useApp } from "@/store/app";
import { useDictation, MicButton, DictationMeter } from "@/components/Chat/useDictation";
import { prettyJson } from "@/lib/exactJson";
import { CHROME_OUTLINED, PRIMARY_ACTION } from "@/lib/chrome";

export function StepBlock({
  step,
  index,
  chatId,
  hideVisual = false,
  redone = false,
  held,
}: {
  step: Step;
  index: number;
  chatId: string;
  /**
   * Set when the turn already renders this step's visual output on its own
   * (compact mode lifts plans, diagrams, plots and files out of the rail), so
   * the expanded card doesn't show a second copy.
   */
  hideVisual?: boolean;
  /** A refused edit a later step redid (`redoneKeys`): shown as redone, not failed. */
  redone?: boolean;
  /** It hasn't begun: it "asks" for approval first, or comes "later" than one that does (`heldSteps`). */
  held?: "asks" | "later";
}) {
  if (step.kind === "thinking") {
    return <ThinkingStepView step={step} index={index} />;
  }
  return (
    <ToolStepView step={step} index={index} chatId={chatId} hideVisual={hideVisual} redone={redone} held={held} />
  );
}

/**
 * A tool step's rendered result on its own — the plan, diagram, plot or file
 * card — with no surrounding step chrome. Compact mode renders these beneath
 * the activity rail so the things the user asked to see never get collapsed
 * away with the mechanics that produced them.
 */
export function ToolStepVisual({ step, chatId }: { step: ToolStep; chatId: string }) {
  const [failed, setFailed] = useState(false);
  const { name, args, resultText } = analyzeToolStep(step);
  const view = renderToolOutput(name, args, resultText, chatId, () => setFailed(true), {
    chatId,
    messageId: step.messageId,
    toolCallId: step.toolCall.id,
  });
  if (!view) return null;
  return (
    <div
      className={
        failed
          ? "rounded-md border border-[var(--color-danger)]/40 p-2"
          : undefined
      }
    >
      {view}
    </div>
  );
}

function ThinkingStepView({ step, index }: { step: ThinkingStep; index: number }) {
  const expandByDefault = useApp((s) => s.appSettings.expandThinkingByDefault);
  // Open while streaming, or if the user has opted into default-expanded.
  const [open, setOpen] = useKept(`think${index}`, step.streaming || expandByDefault);
  // Reasoning arrives token by token like the answer does, and a long think
  // repainted per token is the same jitter for a cheaper node — throttle it
  // onto the shared stream tick so it repaints with everything else.
  const text = useThrottledStreaming(step.text, Boolean(step.streaming));

  return (
    <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-panel)]">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center gap-2 px-3 py-2 text-left text-xs hover:bg-[var(--color-panel-hover)]"
      >
        <Disclosure open={open} size={12} />
        <Brain size={12} className="text-violet-400" />
        <span className="text-[var(--color-text-muted)]">
          Step {index} · <span className="text-[var(--color-text)]">{step.label ?? "Thinking"}</span>
        </span>
        <span className="ml-auto flex items-center gap-1">
          {step.streaming ? (
            <Loader2 size={12} className="mz-live animate-spin text-violet-400" />
          ) : (
            <CheckCircle2 size={12} className="text-emerald-400" />
          )}
        </span>
      </button>
      {open && (
        <div className="border-t border-[var(--color-border)] p-3">
          <div className="max-h-[17.5rem] overflow-y-auto pr-1">
            <pre className="whitespace-pre-wrap text-xs leading-relaxed text-[var(--color-text-muted)]">
              {text}
              {step.streaming && (
                <span className="mz-live animate-pulse text-violet-400">▌</span>
              )}
            </pre>
          </div>
        </div>
      )}
    </div>
  );
}

function ToolStepView({
  step,
  index,
  chatId,
  hideVisual = false,
  redone = false,
  held,
}: {
  step: ToolStep;
  index: number;
  chatId: string;
  hideVisual?: boolean;
  redone?: boolean;
  held?: "asks" | "later";
}) {
  // Auto-expand while tool args are streaming so the user can see them build up.
  // Kept by its call (lib/kept.tsx): opened, it stays open when the turn scrolls out and back.
  const stepKey = `tool:${step.toolCall.id || index}`;
  const [open, setOpen, restored] = useKept(stepKey, step.pending);
  const [mermaidFailed, setMermaidFailed] = useState(false);
  const { toolCall, toolResult, pending } = step;

  // Keep open while running so the user sees the executing indicator.
  // Collapse once the result is in. Not on drawing a turn again: it opens as the reader left it.
  const leaveAsKept = useRef(restored);
  useEffect(() => {
    if (leaveAsKept.current) { leaveAsKept.current = false; return; }
    if (!pending && !toolResult) {
      setOpen(true); // show executing state
    } else if (!pending && toolResult) {
      setOpen(false); // collapse when done
    }
  }, [pending, !!toolResult]);

  const {
    name,
    args,
    resultText,
    parsed: parsedResult,
    isError,
    errorKind,
    isSetupIssue,
    status: baseStatus,
  } = analyzeToolStep(step);

  const renderedView =
    toolResult && !hideVisual
      ? renderToolOutput(name, args, resultText, chatId, () => setMermaidFailed(true), {
          chatId,
          messageId: step.messageId,
          toolCallId: toolCall.id,
        })
      : null;

  // Read beside a slower call: done, though its result is saved only after that one's.
  const ready = useApp((s) => baseStatus === "running" && [s.streamingByChat[chatId], ...Object.values(s.perspectiveStreamsByChat[chatId] ?? {})].some((l) => l?.readyCalls?.includes(toolCall.id)));
  const status = ready ? "done" : baseStatus === "done" && mermaidFailed ? "error" : baseStatus;
  const shown = useToolName(name);
  const words = useAppWords(toolCall, chatId);
  const changedCount = useToolChangeCount(chatId, toolCall.id);
  // A run of twenty steps was a column of identical wrenches; the family glyph
  // is the one thing that makes a collapsed rail scannable.
  const StepIcon = familyIcon(name);

  const statusIcon =
    held ? (
      held === "asks" && <ShieldQuestion size={12} className="text-[var(--color-accent)]" />
    ) : status === "running" || status === "pending" ? (
      <Loader2 size={12} className="mz-live animate-spin text-[var(--color-accent)]" />
    ) : status === "error" && redone ? (
      <span className="flex items-center gap-1 text-2xs text-amber-500" title="Refused, then done again in a later step">
        <Redo2 size={12} /> redone
      </span>
    ) : status === "error" ? (
      <AlertCircle size={12} className="text-[var(--color-danger-ink)]" aria-label="Failed" />
    ) : status === "warning" ? (
      <AlertTriangle size={12} className="text-amber-400" />
    ) : status === "stopped" ? (
      <Square size={11} className="text-[var(--color-text-muted)]" aria-label="Stopped" />
    ) : (
      <CheckCircle2 size={12} className="text-emerald-400" />
    );

  return (
    <KeptScope id={stepKey}>
    <div className="rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)]">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2 text-left text-[0.8125rem] hover:bg-[var(--color-panel-hover)] coarse:min-h-11"
      >
        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-[var(--color-accent)]/15">
          <StepIcon
            size={14}
            className={`text-[var(--color-accent)]${pending ? " animate-pulse" : ""}`}
          />
        </span>
        <span className="flex min-w-0 flex-col leading-snug" title={name}>
          <span className="flex min-w-0 items-center gap-1.5">
          <span className="truncate font-medium text-[var(--color-text)]">{words ?? shown.label}</span>
          {shown.server && (
            <span className="shrink-0 rounded-full border border-[var(--color-border)] px-1.5 text-2xs leading-4">
              {shown.server}
            </span>
          )}
          {pending && (
            <span className="ml-1 text-2xs text-[var(--color-accent)]">
              streaming
            </span>
          )}
          </span>
          <span className="text-xs text-[var(--color-text-muted)]">Step {index}</span>
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-2">
          {changedCount > 0 && (
            <span className="text-2xs text-[var(--color-text-muted)]">
              {changedCount} file{changedCount === 1 ? "" : "s"} changed
            </span>
          )}
          {statusIcon}
          <span className="text-[var(--color-text-muted)]"><Disclosure open={open} size={14} /></span>
        </span>
      </button>

      {typeof parsedResult?.cantUndo === "string" && (
        <div className="flex items-center gap-1.5 px-2.5 py-2 text-xs text-amber-600 dark:text-amber-400">
          <AlertTriangle size={12} className="shrink-0" /> This change can't be undone: {parsedResult.cantUndo}.
        </div>
      )}

      {open && <ToolChangedFiles chatId={chatId} toolCallId={toolCall.id} />}

      {/* Live streaming args — visible while the model is still generating them */}
      {pending && open && (
        <div className="border-t border-[var(--color-border)] p-2 text-xs">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">
            Getting ready…
          </div>
          <pre className="max-h-[9.375rem] overflow-y-auto whitespace-pre-wrap text-[var(--color-text-muted)]">
            {toolCall.function.arguments || ""}
            <span className="mz-live animate-pulse text-[var(--color-accent)]">▌</span>
          </pre>
        </div>
      )}

      {/* Executing indicator — shown while the tool is running (args done, no result yet) */}
      {status === "running" && held && (
        <div className="border-t border-[var(--color-border)] px-3 py-2.5 text-xs text-[var(--color-text-muted)]">
          {held === "asks" ? "Waiting for your approval" : "Not started yet"}
        </div>
      )}
      {status === "running" && !held && (
        <div className="border-t border-[var(--color-border)] px-3 py-2.5 text-xs">
          <div className="flex items-center gap-2 text-[var(--color-text-muted)]">
            <Loader2 size={12} className="mz-live animate-spin text-[var(--color-accent)]" />
            {shown.server ? <span>Running <span className="text-[var(--color-text)]">{shown.label}</span> on {shown.server}…</span> : <span>{runningWords(toolCall.function.name)}</span>}
          </div>
        </div>
      )}

      {renderedView && (
        <div className="border-t border-[var(--color-border)] p-2">{renderedView}</div>
      )}

      {isSetupIssue && parsedResult && (
        <SetupIssueBanner
          kind={errorKind!}
          message={String(parsedResult.error ?? "")}
          hint={
            typeof parsedResult.hint === "string" ? parsedResult.hint : undefined
          }
          language={
            typeof parsedResult.language === "string"
              ? parsedResult.language
              : undefined
          }
        />
      )}

      {open && (
        <ToolTabs
          name={name}
          args={args}
          argumentsText={toolCall.function.arguments}
          resultText={resultText}
          parsedResult={parsedResult}
          isError={isError}
          isSetupIssue={isSetupIssue || status === "stopped"} /* a Stop reads as details, not a red error */
          /* Only a visual rendered *by this card* counts as already on screen.
             `hideVisual` must not be included: the activity rail sets it on
             every step, and the lifting it refers to only ever applies to the
             `existing` family (plans, diagrams, plots, saved files) — which
             `ToolVisual` returns nothing for anyway. Including it suppressed
             every family card in the rail, which is the whole chat. */
          hasOwnVisual={!!renderedView}
        />
      )}
    </div>
    </KeptScope>
  );
}

/**
 * Visual · Input · Output (0.13.0).
 *
 * The expanded card used to be two `<pre>` blocks of escaped JSON, which is the
 * right thing to have available and the wrong thing to land on. The visual
 * leads; the exact arguments and the exact result string stay one click away,
 * because when something has gone wrong they are what you need — and on an
 * error the Input tab is where the answer usually is, so that is where the card
 * opens.
 */
function ToolTabs({
  name,
  args,
  argumentsText,
  resultText,
  parsedResult,
  isError,
  isSetupIssue,
  hasOwnVisual,
}: {
  name: string;
  args: any;
  argumentsText: string;
  resultText: string | null;
  parsedResult: any;
  isError: boolean;
  isSetupIssue: boolean;
  hasOwnVisual: boolean;
}) {
  const showVisual = !hasOwnVisual && hasToolVisual(name, parsedResult, isError);
  const visual = showVisual ? (
    <ToolVisual name={name} args={args} parsed={parsedResult} isError={isError} />
  ) : null;
  // Visual is the landing tab whenever there is one — expanding a step is a
  // request to see what the tool did, not to read its arguments back.
  const [tab, setTab] = useKept<"visual" | "input" | "output">("tab", visual ? "visual" : "input");
  const active = tab === "visual" && !visual ? "input" : tab;

  return (
    <div className="border-t border-[var(--color-border)] text-xs">
      <div className="flex items-center gap-1 px-2 pt-2">
        {visual && <Tab id="visual" active={active} onPick={setTab} label="Visual" />}
        <Tab id="input" active={active} onPick={setTab} label="Input" />
        {resultText !== null && (
          <Tab
            id="output"
            active={active}
            onPick={setTab}
            label={isError ? (isSetupIssue ? "Details" : "Error") : "Output"}
          />
        )}
      </div>
      <div className="p-2">
        {active === "visual" && visual}
        {active === "input" && (
          <pre className="max-h-[20rem] overflow-auto whitespace-pre-wrap text-[var(--color-text-muted)]">
            {argumentsText ? prettyJson(argumentsText) : "(none)"}
          </pre>
        )}
        {active === "output" && resultText !== null && (
          <pre
            className={`max-h-[20rem] overflow-auto whitespace-pre-wrap ${
              isError && !isSetupIssue
                ? "text-[var(--color-danger-ink)]"
                : "text-[var(--color-text-muted)]"
            }`}
          >
            {prettyJson(resultText)}
          </pre>
        )}
      </div>
    </div>
  );
}

function Tab({
  id,
  active,
  onPick,
  label,
}: {
  id: "visual" | "input" | "output";
  active: string;
  onPick: (t: "visual" | "input" | "output") => void;
  label: string;
}) {
  const on = active === id;
  return (
    <button
      onClick={() => onPick(id)}
      aria-pressed={on}
      className={`rounded px-2 py-1 text-2xs transition-colors ${
        on
          ? "bg-[var(--color-panel-hover)] text-[var(--color-text)]"
          : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      }`}
    >
      {label}
    </button>
  );
}

function SetupIssueBanner({
  kind,
  message,
  hint,
  language,
}: {
  kind: string;
  message: string;
  hint?: string;
  language?: string;
}) {
  const { title, text } = setupIssueWords(kind, message, hint, language && capitalize(language));

  return (
    <div className="flex items-start gap-2 border-t border-[var(--color-border)] bg-amber-500/5 p-3 text-xs">
      <AlertTriangle size={14} className="mt-0.5 flex-shrink-0 text-amber-400" />
      <div className="flex-1">
        <div className="font-medium text-[var(--color-text)]">{title}</div>
        <div className="mt-0.5 text-[var(--color-text-muted)]">
          {text}
        </div>
      </div>
    </div>
  );
}

function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function renderToolOutput(
  name: string,
  args: any,
  resultText: string | null,
  chatId: string,
  onMermaidError?: () => void,
  mermaidAutoFix?: MermaidAutoFix,
): React.ReactNode {
  if (!resultText) return null;
  let parsed: any;
  try {
    parsed = JSON.parse(resultText);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== "object" || "error" in parsed) return null;

  if (name === "plot_function") {
    // The result carries the normalised expressions (0.18.1); older calls only echo.
    const data = toMathPlotData(parsed?.functions ? parsed : args);
    if (!data) return <ChartError title="Plot error:" message="There is nothing here that can be drawn as a plot." />;
    return (
      <>
        <MathPlotBlock data={data} />
        {parsed.caption && (
          <div className="mt-1 text-center text-xs text-[var(--color-text-muted)]">
            {parsed.caption}
          </div>
        )}
      </>
    );
  }
  if (name === "render_chart") {
    const data = toChartData(args) ?? toChartData(parsed);
    if (!data) return <ChartError message="There is nothing here that can be drawn as a chart." />;
    const caption = typeof parsed.caption === "string" ? parsed.caption : undefined;
    return <ChartBlock data={data} caption={caption} />;
  }
  if (name === "ask_user" && Array.isArray(parsed.answers) && "skipped" in parsed) {
    // An answered (or skipped) question stays in the thread as what was asked and what came back.
    return (
      <div className="my-1 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs" data-testid="ask-answered">
        {parsed.skipped ? <div className="text-[var(--color-text-muted)]">Skipped: the assistant decided for itself.</div> : parsed.answers.map((a: any, i: number) => (
          <div key={i}><span className="text-[var(--color-text-muted)]">{String(a.question)}</span>{" "}<span className="font-medium">{Array.isArray(a.answer) ? a.answer.join(", ") : String(a.answer ?? "")}</span></div>
        ))}
      </div>
    );
  }
  if (name === "update_plan") {
    const data = toPlanData(parsed);
    return data ? <PlanBlock {...data} /> : <ChartError title="Plan error:" message="There is nothing here that can be shown as a plan." />;
  }
  if (name === "make_flashcards") {
    const deck = toDeckData(parsed);
    return deck ? <FlashcardDeckBlock {...deck} /> : null;
  }
  if (name === "make_quiz") {
    const quiz = toQuizData(parsed);
    if (quiz && parsed.kind === "probe") return <ProbeBlock setId={quiz.setId} title={quiz.title} />;
    return quiz ? <QuizBlock {...quiz} /> : null;
  }
  if (name === "make_cheatsheet") {
    const sheet = toSheetData(parsed);
    return sheet ? <CheatsheetBlock {...sheet} /> : null;
  }
  if (name === "scratchpad_write") {
    return typeof parsed.set_id === "string" ? <OnScratchpad setId={parsed.set_id} title={typeof args?.title === "string" ? args.title : ""} /> : null;
  }
  if (name === "save_memory") {
    return <RememberedLine result={parsed} />;
  }
  if (name === "exit_plan_mode") {
    return toPlanProposal(parsed) ? <PlanCard chatId={chatId} result={parsed} /> : null;
  }
  if (name === "browser_show") {
    return <BrowserVisual name={name} args={args} result={parsed} />;
  }
  if (name === "present_file") {
    if (typeof parsed.path !== "string") return null;
    const output = {
      path: parsed.path as string,
      filename: typeof parsed.filename === "string" ? parsed.filename : undefined,
      format: typeof parsed.format === "string" ? parsed.format : undefined,
    };
    return <SavedFileChip output={output} />;
  }
  if (name === "draw_diagram") {
    const source =
      (args && typeof args.source === "string" && args.source) ||
      (typeof parsed.source === "string" && parsed.source) ||
      "";
    if (!source) return null;
    return (
      <>
        <MermaidBlock source={source} onRenderError={onMermaidError} autoFix={mermaidAutoFix} />
        {parsed.caption && (
          <div className="mt-1 text-center text-xs text-[var(--color-text-muted)]">
            {parsed.caption}
          </div>
        )}
      </>
    );
  }
  return null;
}

interface AskQuestion {
  question: string;
  options?: unknown[];
  allow_free_text?: boolean;
  recommended?: string | null;
  multi_select?: boolean;
}

/** One option as text, whether it arrived as a string or as an object. */
function optionLabel(o: unknown): string | null {
  if (typeof o === "string") return o.trim() || null;
  if (typeof o === "number" || typeof o === "boolean") return String(o);
  if (o && typeof o === "object") {
    for (const k of ["label", "value", "text", "title", "option"]) {
      const v = (o as Record<string, unknown>)[k];
      if (typeof v === "string" && v.trim()) return v.trim();
      if (typeof v === "number") return String(v);
    }
  }
  return null;
}

/** What is typed and picked for a question that waits, by its id: its card goes and comes as you move about a board, change tab, or go into the chat. */
const typedFor = new Map<string, { answers: string[]; picks: string[][]; idx: number }>();
useApp.subscribe((s, was) => {
  if (s.questionsByChat === was.questionsByChat || !typedFor.size) return;
  const waits = new Set(Object.values(s.questionsByChat).flat().map((q) => q.id));
  for (const id of typedFor.keys()) if (!waits.has(id)) typedFor.delete(id); // answered, stopped or timed out
});

export function AskUserCard({
  chatId,
  questions,
  questionId,
  quiet = false,
}: {
  chatId: string;
  questions: AskQuestion[];
  /** Set when the turn is paused on this question: answering resumes it, no new message. */
  questionId?: string;
  /** Don't take the keys as it appears (a card on a board comes into sight as you move about). */
  quiet?: boolean;
}) {
  const was = questionId ? typedFor.get(questionId) : undefined;
  const [answers, setAnswers] = useState<string[]>(() => was?.answers ?? questions.map(() => ""));
  const [picks, setPicks] = useState<string[][]>(() => was?.picks ?? questions.map(() => []));
  const [idx, setIdx] = useState(was?.idx ?? 0);
  useEffect(() => { if (questionId) typedFor.set(questionId, { answers, picks, idx }); }, [questionId, answers, picks, idx]);
  const [sent, setSent] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const isStreamingNow = useApp((s) => Boolean(s.streamingByChat[chatId]));
  // A paused turn is streaming by definition; only a card for a finished turn waits for it to end.
  const isStreaming = isStreamingNow && !questionId;

  const total = questions.length;
  const isLast = idx === total - 1;
  const q = questions[idx];
  const allowFreeText = q.allow_free_text !== false;
  // Old transcripts hold results from before the backend normalised these
  // (0.17.9), and a model may yet send `{label, value}` objects: read a
  // string out of whatever is there rather than hand React an object.
  const opts = (q.options ?? []).map(optionLabel).filter((o): o is string => !!o);
  const currentAnswer = answers[idx] ?? "";
  const multi = q.multi_select === true;
  const hasAnswer = (i: number) => !!(answers[i] ?? "").trim() || (picks[i]?.length ?? 0) > 0;
  const hasCurrent = hasAnswer(idx);

  // Shaped like a useState setter so `useDictation` can splice a transcript into
  // whatever is already typed. `idx` is the one from the render that stopped the
  // recording, so a transcript lands in the question that is on screen.
  const setAnswer: Dispatch<SetStateAction<string>> = (val) => {
    setAnswers((prev) =>
      prev.map((a, i) => (i === idx ? (typeof val === "function" ? val(a) : val) : a)),
    );
  };

  // Dictation (0.9.13): a question is asked mid-conversation, and the answer is
  // as speakable as anything typed in the composer — so the same mic lives here.
  const answerRef = useRef<HTMLInputElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  // It takes the message box's place, whenever the agent asks: half-way through a message, the rest of the words and the
  // Enter meant for it would be the answer. Then the card itself takes the focus, and a box in another chat keeps it.
  useEffect(() => {
    if (quiet || isTyping(document.activeElement)) return;
    (draftOf(chatId).trim() || !answerRef.current ? cardRef : answerRef).current?.focus();
  }, []);
  const dictation = useDictation({ taRef: answerRef, setText: setAnswer, cancelKey: chatId });

  // A paused turn takes its answers (or "decide yourself") by id and carries on itself.
  async function resume(final: (string | string[])[], skip = false) {
    setSubmitting(true);
    setSent(true);
    backToComposer(chatId);
    try {
      await api.answerQuestion(questionId!, final, skip);
      useApp.setState((st) => ({ questionsByChat: { ...st.questionsByChat, [chatId]: (st.questionsByChat[chatId] ?? []).filter((x) => x.id !== questionId) } }));
    } catch (e) {
      reportError("Your answer wasn't sent")(e); // what was typed stays on the card
      setSent(false);
    } finally {
      setSubmitting(false);
    }
  }
  const finalAnswers = (a: string[], pk: string[][]): (string | string[])[] =>
    questions.map((qq, i) => (qq.multi_select ? [...(pk[i] ?? []), ...(a[i]?.trim() ? [a[i].trim()] : [])] : a[i]?.trim() ?? ""));

  async function submit() {
    if (sent || submitting || (isStreaming && !questionId)) return;
    if (questionId) return resume(finalAnswers(answers, picks));
    setSubmitting(true);
    setSent(true);
    try {
      let text: string;
      if (total === 1) {
        text = answers[0].trim();
      } else {
        text = questions
          .map((q, i) => `Q: ${q.question}\nA: ${answers[i].trim()}`)
          .join("\n\n");
      }
      await api.sendMessage(chatId, [{ type: "text", text }]);
      void refreshChatsSoon();
    } catch (e) {
      reportError("Your answer wasn't sent")(e);
      setSent(false);
    } finally {
      setSubmitting(false);
    }
  }

  async function pickOption(opt: string) {
    if (sent || submitting || (isStreaming && !questionId)) return;
    if (multi) {
      setPicks((prev) => prev.map((p, i) => (i === idx ? (p.includes(opt) ? p.filter((x) => x !== opt) : [...p, opt]) : p)));
      return;
    }
    if (questionId && total === 1) {
      setAnswers([opt]);
      return resume([opt]);
    }
    if (total === 1) {
      // Single question: selecting an option submits immediately.
      setAnswers([opt]);
      setSubmitting(true);
      setSent(true);
      try {
        await api.sendMessage(chatId, [{ type: "text", text: opt }]);
        void refreshChatsSoon();
      } catch (e) {
        reportError("Your answer wasn't sent")(e);
        setSent(false);
      } finally {
        setSubmitting(false);
      }
    } else {
      // Multi-question: fill the slot and advance.
      setAnswers((prev) => prev.map((a, i) => (i === idx ? opt : a)));
      if (!isLast) setIdx((v) => v + 1);
    }
  }

  return (
    <div ref={cardRef} role="group" aria-label={q.question} tabIndex={-1} className="my-1 wrap-anywhere rounded-md border border-[var(--color-accent)] bg-[var(--color-panel)] p-3">
      {/* Header */}
      <div className="mb-3 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
        <div className="flex items-center gap-2">
          <HelpCircle size={12} className="text-[var(--color-accent)]" />
          <span>
            {total > 1
              ? `The assistant has ${total} questions for you`
              : "The assistant is asking you a question"}
          </span>
        </div>
        {total > 1 && (
          <span className="tabular-nums">
            {idx + 1} / {total}
          </span>
        )}
      </div>

      {/* Question */}
      <div className="mb-3 text-sm font-medium">{q.question}</div>

      {/* Options */}
      {opts.length > 0 && (
        <div className="mb-3 flex flex-wrap gap-1.5">
          {opts.map((opt) => (
            <button
              key={opt}
              onClick={() => pickOption(opt)}
              disabled={sent || submitting || isStreaming}
              data-testid="ask-option"
              className={`rounded border px-2.5 py-1 text-left text-xs transition coarse:min-h-11 coarse:px-3 coarse:text-sm
                ${(multi ? picks[idx]?.includes(opt) : currentAnswer === opt)
                  ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10 text-[var(--color-accent)]"
                  : "border-[var(--color-border)] bg-[var(--color-bg)] hover:border-[var(--color-accent)] hover:bg-[var(--color-panel-hover)]"
                } disabled:cursor-not-allowed disabled:opacity-50`}
            >
              {multi && <span className="mr-1">{picks[idx]?.includes(opt) ? "☑" : "☐"}</span>}
              {opt}
              {q.recommended === opt && <span className="ml-1.5 text-2xs text-[var(--color-accent)]">recommended</span>}
            </button>
          ))}
        </div>
      )}
      {multi && <div className="mb-2 text-2xs text-[var(--color-text-muted)]">Pick as many as you like.</div>}

      {/* Free text input — type it or say it */}
      {allowFreeText && (
        <>
          <DictationMeter dictation={dictation} />
          <div className="mb-3 flex items-center gap-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] pr-1 focus-within:border-[var(--color-accent)]">
            <input
              ref={answerRef}
              value={currentAnswer}
              onChange={(e) => setAnswer(e.target.value)}
              onKeyDown={(e) => {
                // An empty box is no answer: "Decide yourself" is its own button.
                if (e.key !== "Enter" || !hasCurrent) return;
                if (isLast) submit();
                else setIdx((v) => v + 1);
              }}
              aria-label="Your answer"
              placeholder={sent ? "Answer sent…" : opts.length ? "Or type your own answer…" : "Type your answer…"}
              disabled={sent || submitting || isStreaming}
              className="min-w-0 flex-1 bg-transparent px-2 py-1 text-sm outline-none disabled:opacity-50"
            />
            <MicButton
              dictation={dictation}
              disabled={sent || submitting || isStreaming}
              size={14}
            />
          </div>
        </>
      )}

      {/* Navigation row */}
      {!sent && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <button
            onClick={() => setIdx((v) => v - 1)}
            disabled={idx === 0 || submitting || isStreaming}
            className={`rounded px-3 py-1.5 text-xs ${CHROME_OUTLINED} disabled:cursor-not-allowed disabled:opacity-30`}
          >
            ← Back
          </button>
          {questionId && (
            <button
              onClick={() => resume([], true)}
              disabled={submitting}
              data-testid="ask-skip"
              title="Let the assistant choose for itself and carry on"
              className={`rounded px-3 py-1.5 text-xs ${CHROME_OUTLINED} disabled:opacity-40`}
            >
              Decide yourself
            </button>
          )}

          {isLast ? (
            <button
              onClick={submit}
              disabled={!hasCurrent || submitting || isStreaming}
              data-testid="ask-submit"
              className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
            >
              {submitting ? <Loader2 size={11} className="animate-spin" /> : <Send size={11} />}
              {total > 1 ? "Submit all" : "Submit"}
            </button>
          ) : (
            <button
              onClick={() => setIdx((v) => v + 1)}
              disabled={!hasCurrent || submitting || isStreaming}
              className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
            >
              Next →
            </button>
          )}
        </div>
      )}

      {sent && (
        <div className="text-xs text-[var(--color-text-muted)]">{questionId ? "Answered. The assistant is carrying on…" : "Answers sent to the model."}</div>
      )}
    </div>
  );
}

