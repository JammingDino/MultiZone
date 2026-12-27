import { runningWords } from "@/lib/stepSummary";
import { useContext, useState } from "react";
import { Loader2, Wrench, Cog, Brain, ShieldQuestion, CloudOff } from "lucide-react";
import { LIVE_RATE_WINDOW_MS, useApp, type StreamingState, type TurnAggregate } from "@/store/app";
import { formatTokens } from "@/lib/format";
import { CardDrawn, useInFront } from "@/lib/paneChat";
import { usePoll } from "@/lib/usePoll";
import { onNextTick } from "@/lib/streamTick";
import { laneZone } from "@/lib/grouping";
import { zoneById } from "@/lib/zoneById";
import { helperAsks } from "@/lib/chatMaps";

/** The tools a run waits on its sub-agents in. */
const HANDS_ON = new Set(["spawn_subagent", "send_subchat_message", "collect_subagents", "compete"]);

/**
 * Live status line for one participant in a turn — the primary or a
 * perspective zone. Both go through this single component so every zone in a
 * multi-zone turn reports the same things about its own generation: the phase
 * it is actually in (thinking / requesting a tool / running one / writing),
 * plus a timer, token count and throughput read from *that zone's* turn
 * aggregate.
 *
 * It renders inside the answering zone's own response block, so in a
 * side-by-side turn each column carries its own numbers instead of the whole
 * set piling up under the thread.
 */
function ZoneStatusLine({
  streaming,
  turn,
  zoneId,
  approving,
  queued,
  asking,
  helper,
}: {
  streaming: StreamingState;
  /** This participant's whole-turn totals; undefined only on a first-paint race. */
  turn: TurnAggregate | undefined;
  zoneId: string | null;
  /** The tool waiting on the user's approval, if one is. */
  approving?: string;
  /** The provider this run waits on for a free slot. */
  queued?: string;
  /** A question of this run waits for an answer: known to a page opened meanwhile too. */
  asking?: boolean;
  /** A sub-agent of this chat waits for an approval. */
  helper?: boolean;
}) {
  // Prefer the turn-level aggregate so timer + token count survive across
  // iterations of the agentic loop. With none (a joined turn not yet told), nothing is counted:
  // the text so far was not written since this window's clock began.
  const firstTokenAt = turn?.firstTokenAt ?? streaming.firstTokenAt;
  const contentChars = turn?.contentChars ?? 0;
  const reasoningChars = turn?.reasoningChars ?? 0;
  const toolCallChars = turn?.toolCallChars ?? 0;
  const toolMs = turn?.toolMs ?? 0;
  const toolStartedAt = turn?.toolStartedAt ?? null;
  const approvalMs = turn?.approvalMs ?? 0;
  const approvalStartedAt = turn?.approvalStartedAt ?? null;
  const prefillMs = turn?.prefillMs ?? 0;
  const prefillStartedAt = turn?.prefillStartedAt ?? null;
  const recentChars = turn?.recentChars;
  const elapsed = useLiveElapsed(firstTokenAt);
  // A request that has brought nothing yet: the first of the turn, or a later step's.
  const waited = useLiveElapsed(firstTokenAt === null ? streaming.startedAt : prefillStartedAt);
  const accent = useApp((s) => zoneById(s, zoneId)?.accentColor ?? null);

  let icon = <Loader2 size={12} className="animate-spin" />;
  let label = "Generating…";
  const away = streaming.phase === "away";
  if (away) {
    icon = <CloudOff size={12} />;
    label = "Connection lost";
  } else if (approving) {
    // Nothing moves until the user answers; a spinner reading "Waiting for
    // first token…" here sent people looking for a slow model.
    icon = <ShieldQuestion size={12} className="text-[var(--color-accent)]" />;
    label = "Waiting for your approval";
  } else if (asking) {
    icon = <Cog size={12} className="animate-spin" />;
    label = "Waiting for your answer";
  } else if (helper && (streaming.phase === "joined" || (streaming.phase === "tool_running" && HANDS_ON.has(streaming.runningTool ?? "")))) {
    icon = <ShieldQuestion size={12} className="text-[var(--color-accent)]" />;
    label = "A sub-agent is waiting for your approval";
  } else if (queued) {
    label = `Waiting for ${queued}`;
  } else if (streaming.phase === "joined") {
    // Opened mid-step: the turn runs, but which part of the step it is in comes with the next event.
    icon = <Loader2 size={12} className="animate-spin" />;
    label = "Working…";
  } else if (firstTokenAt === null && streaming.phase !== "tool_running") { // null too in a page opened mid-answer
    icon = <Loader2 size={12} className="animate-spin" />;
    label = nothingYet(waited) ?? "Waiting for the model to start…";
  } else if (prefillStartedAt !== null) {
    // A step that has been asked for and has sent nothing back yet: the model is
    // re-reading the conversation, including whatever the last tool returned.
    // Named rather than shown as "Generating…", because the difference between
    // "the model is slow" and "the context is large" is the whole diagnosis.
    icon = <Loader2 size={12} className="animate-spin" />;
    label = nothingYet(waited) ?? "Reading the conversation…";
  } else if (streaming.phase === "thinking") {
    icon = <Brain size={12} className="animate-pulse text-violet-400" />;
    label = "Thinking…";
  } else if (streaming.phase === "answering") {
    icon = <Loader2 size={12} className="animate-spin" />;
    label = "Writing answer…";
  } else if (streaming.phase === "tool_calling") {
    const tools = streaming.pendingTools;
    const t = tools[tools.length - 1];
    // Tool requests stream in (args build up char by char) — pulse the wrench in
    // the zone's color so it's obvious a tool call is actively being assembled.
    icon = (
      <Wrench
        size={12}
        className="animate-pulse"
        style={{ color: accent ?? "var(--color-accent)" }}
      />
    );
    const extra = tools.length > 1 ? ` (+${tools.length - 1} more)` : "";
    label = t?.name ? `${runningWords(t.name)}${extra}` : "Asking for a tool…";
  } else if (streaming.phase === "tool_running") {
    icon = <Cog size={12} className="animate-spin" />;
    label = streaming.runningTool === "ask_user"
      ? "Waiting for your answer"
      : streaming.runningTool
      ? runningWords(streaming.runningTool)
      : "Running tool…";
  }

  const liveTokens = estimateTokens(contentChars + reasoningChars + toolCallChars);
  // Generation time excludes tool execution and any wait for an approval:
  // completed runs (toolMs / approvalMs) plus whichever is in flight,
  // reconstructed from the same live clock since now = firstTokenAt + elapsed.
  // While a tool runs or a prompt sits unanswered this grows in lock-step with
  // elapsed, so genElapsed — and the average — holds steady while the overall
  // timer keeps ticking.
  const activeToolMs =
    toolStartedAt !== null && firstTokenAt !== null
      ? Math.max(0, firstTokenAt + elapsed - toolStartedAt)
      : 0;
  const activeApprovalMs =
    approvalStartedAt !== null && firstTokenAt !== null
      ? Math.max(0, firstTokenAt + elapsed - approvalStartedAt)
      : 0;
  // Prefill too (0.14.4): after every tool result the model re-encodes a context
  // that has just grown, and it is not generating while it does. On a long
  // agentic turn this is most of the wall clock.
  const activePrefillMs =
    prefillStartedAt !== null && firstTokenAt !== null
      ? Math.max(0, firstTokenAt + elapsed - prefillStartedAt)
      : 0;
  const genElapsed = Math.max(
    0,
    elapsed - toolMs - activeToolMs - approvalMs - activeApprovalMs - prefillMs - activePrefillMs,
  );

  // Two different questions, and the live one is what a person watching a
  // stream is actually asking (0.14.3): **how fast is this provider going right
  // now**. A whole-turn average cannot answer it — it is dragged down by every
  // pause already in the turn and moves more slowly the longer the turn runs,
  // so a model that has fallen off a cliff, or a provider swap that changed
  // nothing, both look like a number drifting.
  //
  // So: the rate over the last few seconds while output is arriving, and the
  // turn average once it stops (during a tool run, an approval, or a gap), where
  // a rolling window would read a truthful but useless 0.
  const rollingTps = rollingRate(recentChars);
  const averageTps =
    genElapsed > 300 && liveTokens > 0 ? liveTokens / (genElapsed / 1000) : null;
  const liveTps = rollingTps ?? averageTps;

  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 py-0.5 text-xs text-[var(--color-text-muted)]">
      {icon}
      <span>{label}</span>
      {firstTokenAt !== null && !away && (
        <>
          <span className="font-mono tabular-nums">{formatElapsed(elapsed)}</span>
          <span className="text-[var(--color-text-muted)]/70">·</span>
          <span className="font-mono tabular-nums">~{formatTokens(liveTokens)} tok</span>
          {liveTps !== null && (
            <>
              <span className="text-[var(--color-text-muted)]/70">·</span>
              <span className="font-mono tabular-nums">{liveTps.toFixed(1)} tok/s</span>
            </>
          )}
        </>
      )}
    </div>
  );
}

/** A turn's totals: followed in a chat, read as it draws on a board's card. */
function useTurn(read: (s: ReturnType<typeof useApp.getState>) => TurnAggregate | undefined): TurnAggregate | undefined {
  const card = useContext(CardDrawn) > 0;
  const live = useApp((s) => (card ? undefined : read(s)));
  return card ? read(useApp.getState()) : live;
}

/** The primary turn's status line, reading the chat-level turn aggregate. */
export function PrimaryStatusLine({
  streaming,
  chatId,
  zoneId,
}: {
  streaming: StreamingState;
  chatId: string;
  zoneId: string | null;
}) {
  const turn = useTurn((s) => s.turnByChat[chatId]);
  const approving = useApp((s) => s.pendingApprovalByChat[chatId]?.find((a) => !a.zoneId)?.name);
  const queued = useApp((s) => s.queuedByChat[chatId]);
  const asking = useApp((s) => !!s.questionsByChat[chatId]?.some((q) => !q.zoneId));
  const helper = useApp((s) => helperAsks(s.chats, s.pendingApprovalByChat, chatId));
  return <ZoneStatusLine streaming={streaming} turn={turn} zoneId={zoneId} approving={approving} queued={queued} asking={asking} helper={helper} />;
}

/** A perspective zone's status line, reading that zone's own turn aggregate. */
export function PerspectiveStatusLine({
  streaming,
  chatId,
  zoneId,
}: {
  streaming: StreamingState;
  chatId: string;
  zoneId: string;
}) {
  // `zoneId` is the stream lane, which is `zone~consult` for an ask_zone answer.
  const turn = useTurn((s) => s.perspectiveTurnByChat[chatId]?.[zoneId]);
  const approving = useApp((s) => s.pendingApprovalByChat[chatId]?.find((a) => a.zoneId === zoneId)?.name);
  const asking = useApp((s) => !!s.questionsByChat[chatId]?.some((q) => q.zoneId === zoneId));
  return <ZoneStatusLine streaming={streaming} turn={turn} zoneId={laneZone(zoneId)} approving={approving} asking={asking} />;
}

/**
 * Tokens per second over the last few seconds, or null when nothing has arrived
 * in that window.
 *
 * Null rather than zero on purpose. Output stops for ordinary reasons — a tool
 * is running, an approval is on screen, the provider is between chunks — and
 * "0 tok/s" during any of them is a true statement about the window and a false
 * impression about the provider. The caller falls back to the turn average,
 * which is the honest number when nothing is streaming.
 *
 * The caller's clock draws it again four times a second (useLiveElapsed), so
 * the reading decays as output stops instead of freezing at its last value.
 */
function rollingRate(samples: [number, number][] | undefined): number | null {
  if (!samples?.length) return null;
  const now = Date.now();
  const cutoff = now - LIVE_RATE_WINDOW_MS;
  const inWindow = samples.filter(([at]) => at >= cutoff);
  if (inWindow.length < 2) return null;

  // Measure from the first sample in the window rather than from the window's
  // own start: a stream two seconds old has not been running for five, and
  // dividing by five would report a third of the truth.
  const from = inWindow[0][0];
  const seconds = (now - from) / 1000;
  if (seconds < 0.5) return null;
  const chars = inWindow.reduce((n, [, c]) => n + c, 0);
  return estimateTokens(chars) / seconds;
}

/**
 * Returns elapsed ms from `origin` (or 0 while origin is null). Re-renders on
 * a coarse 250 ms interval so the timer is readable without saturating React.
 */
function useLiveElapsed(origin: number | null): number {
  const [now, setNow] = useState(() => Date.now());
  const inFront = useInFront(origin !== null), card = useContext(CardDrawn); // a board's card brings its own time with each draw
  usePoll(() => { const set = () => setNow(Date.now()); if (!onNextTick(set)) set(); }, 250, origin !== null && inFront && !card);
  if (origin === null) return 0;
  return Math.max(0, (card || now) - origin);
}

/** Said once a minute has passed without a word: the wait is the model's, and Stop is there. */
function nothingYet(ms: number): string | null {
  return ms < 60_000 ? null : `Nothing from the model for ${Math.floor(ms / 60_000)} min…`;
}

function estimateTokens(chars: number): number {
  return Math.max(0, Math.round(chars / 4));
}

function formatElapsed(ms: number): string {
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(1)}s`;
  const m = Math.floor(s / 60);
  const rem = Math.floor(s - m * 60);
  return `${m}m ${rem.toString().padStart(2, "0")}s`;
}
