import { inOrder } from "@/lib/inOrder";
import { seeShown } from "@/lib/chatSeen";
import { setPictureRules } from "@/lib/webPictures";
import { knowProviders } from "@/lib/unreachable";
import { withoutStale } from "@/lib/errorCards";
import { create } from "zustand";
import { DEFAULT_APP_SETTINGS, parsePlanSteps, type AppSettings, type Board, type Chat, type Checkpoint, type TurnChangeSet, type Review, type PlanEntry, type RestoreReport, type RewindReport, type RewindStatus, type ChatTagEntry, type ChatTagLink, type ChatZone, type McpServerView, type Memory, type Message, type PendingMessage, type PendingQuestion, type PendingMode, type Plan, type PlanStep, type Project, type GeneratedIcon, type Provider, type Skill, type SkillPack, type Tag, type Zone } from "@/lib/types";
import * as api from "@/lib/tauri";
import { createOutbox, createSender } from "@/lib/outbox";
import { pickedFontHref } from "@/lib/fontHref";
import type { InputPart } from "@/lib/types";
import { putIfNew, reuseRows } from "@/lib/byId";
import { planEditsSaved, savePlanEdit } from "@/lib/planSaves";
import { coalesce } from "@/lib/coalesce";
import * as speed from "@/lib/speed";
import { backToComposer } from "@/lib/keyboard";
import { isLockedNow, keepable, lockRoot, rememberLocked, useChatLocks } from "@/lib/chatLock";
import { draftOf, giveToBox, holdDraft, keepDraft, pruneDrafts, watchDraft } from "@/lib/drafts";
import { dropStaged, edits, orphanedEdits, stage } from "@/lib/stagedFiles";
import { keepUnsent, readUnsent, watchUnsent } from "@/lib/unsentStore";
import { classifyUnreachable, unlessArrived, unreachableText } from "@/lib/unreachable";
import { goneIsDone } from "@/lib/goneIsDone";
import { connection, forgetAnswers, onConnectionChange, tellMissed } from "@/lib/remote/transport";
import { setUi, getUi, loadUiRow } from "@/lib/uiState";
import { whenAway, whenSeen } from "@/lib/appActivity";
import { chatsToForget, KEEP_READ, keepUnchangedMaps, keepWithin, pruneChatMaps, REREAD_ON_OPEN } from "@/lib/chatMaps";
import { forgetKept } from "@/lib/kept";
import { watchedChats } from "@/lib/streamDrain";
// Dictation goes through its own seam: the microphone is on this device, and
// on a phone that means the WebView rather than the machine running the app.
import * as dictation from "@/lib/dictation";
import type { SettingsBundle } from "@/lib/settingsBundle";
import { clearAttention, competeNotice, finishedNotice, notifyWaiting } from "@/lib/notify";
import { accentButton, accentInkOn, shade } from "@/lib/color";
import { IS_MAC } from "@/lib/shortcuts";
import { batchable, batchUpdates } from "@/lib/batchStore";
import { PANE_GAP_DEFAULT, PANE_RADIUS_DEFAULT, windowAlpha, type BackdropId, type WindowBlur } from "@/lib/themes";
import { paintTheme, THEME_COLOR_KEYS } from "@/lib/themeDom";
import { lookOf, paletteOf, wearTheme } from "@/lib/gridTheme";
import { normalizeApprovals } from "@/lib/approvals";
import { sameKindAsDefault } from "@/lib/settingKinds";
import SETTING_KINDS from "../../src-tauri/src/commands/setting_kinds.json";
import type { PendingAttachment } from "@/lib/attachFiles";
import { errorText, isGuestsLimit } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import {
  HOME_TAB, activeChat, restoredChat, boardOf, chatOf, chatTab, planOf, closeTab, closeWhere, floatTab, focusedGroup, initialLayout, keptOutputOf, navigate, openBeside, openTab,
  SIDEBAR_TAB, DEFAULT_SECTIONS, allGroups, dockPanel, ensureHome, isPanelTab, revealSection, sectionOf, sectionTab,
  isShowing, parseLayout, stillFull, type TabLayout, SETTINGS_TAB, settingsOpensIn,
  TAB_LAYOUT_KEY,
  goalOf,
} from "@/lib/tabLayout";
import { afterPaint } from "@/lib/afterPaint";
import { closedBy, pushClosed, reopenLast, reopened, type Closed } from "@/lib/closedTabs";
import { onceOver, undoOffered } from "@/lib/deletedChats";
import { askTitle } from "@/components/Message/visuals/families";
import { phoneNow } from "@/lib/mobileLayout";
import { rereadAutomationRuns } from "@/lib/automationRuns";
import { rereadNotes } from "@/lib/notebooks";
import { readAskedBefore } from "@/lib/askedBefore";
import { createReads } from "@/lib/readAgain";
import { startupAnimation } from "@/lib/splash";
import { SIDE_DEFAULT } from "@/lib/sideWidths";
import { UI_PX, followsScreen, sizesFor, thisScreen } from "@/lib/uiScale";
import { endedInGap, joinsFromTurnState, joinsStep, seededTurn, sleptThrough, type Timing } from "@/lib/joinTurn";
import { caughtUp, withPiece, type Ahead, type Writing } from "@/lib/catchUp";

// The sidebar and the workspace became panes in the layout in 0.21.0. A
import { cut, isolated } from "@/lib/scripts";
import { textChars } from "@/lib/tokens";
// layout saved before that has neither, so they are docked once, open or not
// as the old switches had them; after that the layout alone says.
const PANELS_KEY = "ui.layoutPanels";
function withPanels(l: TabLayout): TabLayout {
  try {
    if (localStorage.getItem(PANELS_KEY) === "1") return l;
    localStorage.setItem(PANELS_KEY, "1");
  } catch { /* storage off: dock them every launch */ }
  if (allGroups(l).some((g) => g.tabs.some(isPanelTab))) return l;
  if (readSidebarOpen()) l = dockPanel(l, [SIDEBAR_TAB], "left", 0.2);
  if (readWorkspaceOpen()) l = dockPanel(l, DEFAULT_SECTIONS.map(sectionTab), "right", 0.26);
  return l;
}
/** Whether the sidebar and the workspace are open: whether the layout holds them. */
function panelFlags(l: TabLayout) {
  const tabs = allGroups(l).flatMap((g) => g.tabs);
  return { sidebarOpen: tabs.includes(SIDEBAR_TAB), workspaceOpen: tabs.some((t) => sectionOf(t) !== null) };
}
function readTabLayout(): TabLayout {
  // An extra window's layout is the backend's (ChatPanel loads it): it starts empty.
  if (api.WINDOW !== "main") return { ...navigate(initialLayout(), HOME_TAB, "tab"), sides: SIDE_DEFAULT };
  const stored = readStoredLayout();
  // Nothing usable stored (a new profile, cleared site data, a layout that no
  // longer parses): start with both panels docked. The migration above runs
  // once, so without this a lost layout came back with no sidebar at all.
  // The widths the side columns keep: a new layout has the usual ones, one from before 0.23.13 those it shows (Tiles).
  const home = ensureHome(stored ? withPanels(stored) : withBothPanels(initialLayout()));
  const l = home.sides ? home : stored ? (stored.sides ? { ...home, sides: stored.sides } : home) : { ...home, sides: SIDE_DEFAULT };
  if (l !== stored) writeTabLayout(l);
  return l;
}
function withBothPanels(l: TabLayout): TabLayout {
  try { localStorage.setItem(PANELS_KEY, "1"); } catch { /* storage off */ }
  l = dockPanel(l, [SIDEBAR_TAB], "left", 0.2);
  return dockPanel(l, DEFAULT_SECTIONS.map(sectionTab), "right", 0.26);
}
function readStoredLayout(): TabLayout | null {
  try {
    return parseLayout(JSON.parse(localStorage.getItem(TAB_LAYOUT_KEY) ?? "null"));
  } catch {
    return null;
  }
}
// The chat the side panes were about, for the next start (`restoredChat`).
const LAST_CHAT_KEY = "ui.lastChat";
function readLastChat(): string | null {
  try { return localStorage.getItem(LAST_CHAT_KEY); } catch { return null; }
}
function writeTabLayout(l: TabLayout) {
  if (api.WINDOW !== "main") return;
  try { localStorage.setItem(TAB_LAYOUT_KEY, JSON.stringify(l)); } catch { /* storage off: in memory only */ }
}

// A study tab's name ("Ch. 3 quiz") lives in the database, and a tab that is
// not on screen never loads it — so the names are kept beside the layout,
// for the strip to show after a restart.
const STUDY_TITLES_KEY = "ui.studyTabTitles";
function readStudyTitles(): Record<string, string> {
  try {
    const v = JSON.parse(localStorage.getItem(STUDY_TITLES_KEY) ?? "{}");
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

/**
 * Chats whose opening turn has already kicked off an auto-title, so the check
 * that runs on every streamed token fires exactly once. Not persisted — a chat
 * is only ever auto-titled on its first turn, which can't recur in a later
 * session.
 */
const autoTitledChats = new Set<string>();

/** Loop-guard stops (event ids) already shown in this window, so a dismissed
 *  one does not return each time its chat is opened — only after a reload. */
const seededRunaway = new Set<string>();
/** Interrupted turns the user dismissed in this window. */
const dismissedInterrupted = new Set<string>();
/** Chats whose dismissed card was a close's: their cut-off calls still aren't running. */
export const cutChats = new Set<string>();
/** Failed turns this window has already put on screen (or had dismissed), so a dismissed card is not brought back by the next refresh. */
const seededFailed = new Set<string>();
const seededNotes = new Set<string>();
/** The notes each chat's turn state last carried, so dismissing their cards can be remembered past a reload. */
const latestNotes = new Map<string, { key: string; text: string }[]>();
const putAwayNotes = (): string[] => { const v = getUi("putAwayNotes"); return Array.isArray(v) ? v : []; };

// Sidebar open/closed persists across sessions under the same `ui.sidebarOpen`
// localStorage key the sidebar used before this moved into the store, so an
// existing install keeps its layout.
const SIDEBAR_KEY = "ui.sidebarOpen";
function readSidebarOpen(): boolean {
  try {
    const raw = localStorage.getItem(SIDEBAR_KEY);
    return raw === null ? true : raw === "true";
  } catch {
    return true;
  }
}

// The workspace panel on the right (0.17.9) persists the same way.
const WORKSPACE_KEY = "ui.workspaceOpen";
function readWorkspaceOpen(): boolean {
  try {
    const raw = localStorage.getItem(WORKSPACE_KEY);
    return raw === null ? true : raw === "true";
  } catch {
    return true;
  }
}

const INITIAL_LAYOUT = readTabLayout();

/** Not a chat or board deleted since, nor a chat under a closed lock. */
function mayReopen(s: AppStore, tab: string): boolean {
  const chat = chatOf(tab) ?? planOf(tab) ?? keptOutputOf(tab), board = boardOf(tab);
  if (chat) return s.chats.some((c) => c.id === chat) && !isLockedNow(s.chats, chat, useChatLocks.getState().unlocked);
  return !board || s.boards.some((b) => b.id === board);
}

/** The sections of the workspace panel, for "open the panel on this one". */
export type WorkspaceSection = "chat" | "plan" | "study" | "terminals" | "files" | "context" | "research" | "review" | "browser";

export type StreamPhase =
  | "thinking"
  | "answering"
  | "tool_calling"
  | "tool_running"
  /** A window that opened mid-step: the turn runs, but what the step is doing is not known yet. */
  | "joined"
  /** The connection has been gone a while: nothing here knows whether it is still being written. */
  | "away";

export interface StreamingState {
  messageId: string;
  content: string;
  /** Live reasoning content streamed by the current assistant turn. */
  reasoning: string;
  phase: StreamPhase;
  /** Tool calls being constructed via deltas in the current assistant turn. */
  pendingTools: { index: number; name: string; args: string }[];
  /** The tool that is actively executing (between executing event and result). */
  runningTool: string | null;
  /** Every tool executing now: reads run side by side. */
  runningTools?: string[];
  /** This step's calls that are done, but whose results wait for the ones before them. */
  readyCalls?: string[];
  /** Wall-clock time when the assistant turn started (request kicked off). */
  startedAt: number;
  /** Wall-clock time when we received the first content/reasoning token, or
   * `null` while still waiting on the provider. Used as the timer's origin so
   * the visible duration reflects generation time and not network latency. */
  firstTokenAt: number | null;
  /** A research run would send an answer from this step back: its text streams as a draft step. */
  draft?: boolean;
  /** Text that came after a gap, waiting for what went before it (`lib/catchUp`). */
  ahead?: Ahead[];
}

/** Stats kept per-message-id for the toolbar under each assistant bubble. */
export interface MessageStats {
  /** Total wall-clock from first token to assistant_saved. */
  durationMs: number;
  /** Latency from request kickoff to the first streamed token. */
  timeToFirstTokenMs: number | null;
  /** This and the next two as `textChars` counts, for `estimateTokens`. */
  contentChars: number;
  reasoningChars: number;
  /** Chars the model generated as tool-call arguments this turn. These are
   *  real output tokens — they cost generation time — so they count toward the
   *  turn's output total and tok/s. */
  toolCallChars: number;
  /** Cumulative time tools spent *executing* this turn. Excluded from tok/s so
   *  throughput reflects generation, not tool wall-clock. */
  toolMs: number;
  /** Cumulative time this turn sat waiting for a human to approve a tool call
   *  (0.14.3). Excluded from tok/s for the same reason as `toolMs`, and more
   *  starkly: a turn where someone took two minutes to press Approve reported
   *  1 tok/s from a provider that was running at fifty. */
  approvalMs: number;
  /** Cumulative time spent encoding input before output resumed, on every step
   *  after the first (0.14.4). Also excluded from tok/s — the model is reading,
   *  not writing, and on a long agentic turn this is most of the clock. */
  prefillMs: number;
}

/**
 * Running totals for the entire user turn (from the user's send up through
 * the last assistant_saved before `done`). Survives across iterations of the
 * agentic loop so the live token counter / timer in the status banner don't
 * reset between tool calls. Reset on `user_message_saved`, cleared on
 * `done` / `error` / `cancelled`.
 */
export interface TurnAggregate {
  /** Its totals came from the computer (`seededTurn`): this window joined it part-way. */
  seeded?: boolean;
  /** Time the turn began (user's `send` event). */
  startedAt: number;
  /** Time of the first content, thinking or tool-call token in the whole turn. */
  firstTokenAt: number | null;
  contentChars: number;
  reasoningChars: number;
  /** Cumulative chars in tool call arguments across all tool calls this turn. */
  toolCallChars: number;
  /** Cumulative wall-clock of *completed* tool executions this turn. */
  toolMs: number;
  /** Start time of the tool currently executing (null when none is running).
   *  Lets the live banner discount the in-progress tool's time from tok/s. */
  toolStartedAt: number | null;
  /** How many tools execute now. Side by side they are one stretch of tool time. */
  toolsRunning?: number;
  /** Cumulative time spent waiting for a human to answer an approval (0.14.3). */
  approvalMs: number;
  /** When the approval currently on screen was raised, or null. */
  approvalStartedAt: number | null;
  /**
   * Cumulative **prefill** — time the model spent encoding its input before
   * streaming anything back, on every step after the first (0.14.4).
   *
   * The first step's prefill is the time-to-first-token, which is already
   * outside the turn's clock because that clock starts at the first token. But
   * a multi-step turn prefills *again* after every tool result, re-encoding a
   * context that has just grown — and on a long agentic turn that is most of
   * the wall clock. Counting it as generation time is how a fast provider
   * reports a slow number.
   */
  prefillMs: number;
  /** When the current step began encoding, or null once its output started. */
  prefillStartedAt: number | null;
  /**
   * Recent output, for the *live* rate (0.14.3): `[timestamp, chars]` pairs,
   * pruned to the last few seconds.
   *
   * The turn average and the current rate are different questions. "How fast is
   * this provider going right now" is what someone watches a stream to learn —
   * and it is the number that tells them a local model has fallen off a cliff,
   * or that switching provider did anything. A whole-turn average cannot show
   * either: it is dragged down by every pause that already happened and moves
   * more slowly the longer the turn runs.
   */
  recentChars: [number, number][];
}

/** Window for the live rate. Long enough to survive the gaps between streamed
 *  chunks, short enough to follow a provider that changes speed. */
export const LIVE_RATE_WINDOW_MS = 5_000;

/** Whether the active chat is in a study project, where the Study workspace tab belongs. */
/** The chats opened last, newest first (`chatsToForget`). */
let readLately: string[] = [];
// Out of sight for a while: only the chats a tab shows keep their messages.
whenAway(() => { readLately = []; forgetClosed(); });
/** Lets go of what is read again on opening, for every chat that is neither open nor read lately. */
function forgetClosed() {
  const s = useApp.getState();
  readLately = keepWithin(s, readLately);
  const gone = chatsToForget(s, allGroups(s.tabLayout).flatMap((g) => g.tabs), [...readLately, ...watchedChats(), s.activeChatId ?? ""]);
  if (gone.size) { forgetKept(gone); useApp.setState(pruneChatMaps(s, gone, REREAD_ON_OPEN)); }
}
let forgetSoon: ReturnType<typeof setTimeout> | undefined;
/** An answer ended. One in a chat nobody opened (an automation, a goal's worker) was gathered here as it came; it goes once a board's card has read it. */
const answerEnded = () => { forgetSoon ??= setTimeout(() => { forgetSoon = undefined; forgetClosed(); }, FORGET_AFTER_MS); };
const FORGET_AFTER_MS = 30_000;

/** Reads of a chat's messages on their way. */
const reading = new Map<string, Promise<void>>();
/** For a view that finds its chat not read yet: opening it asked already, and each part of the page asked once more (a long chat came three times over). */
export const openMessages = (chatId: string) => reading.get(chatId) ?? useApp.getState().loadMessages(chatId);

/** Chats never read here, whose list holds only what came as events (sent from a phone, an automation): opened, they are read. */
const gathered = new Set<string>();
export const isRead = (chatId: string) => !!useApp.getState().messagesByChat[chatId] && !gathered.has(chatId);
/** A saved message joins its chat's list; one already read there (the read and the event cross) isn't shown twice. */
function addMessage(all: Record<string, Message[]>, chatId: string, m: Message) {
  if (!all[chatId]) gathered.add(chatId);
  const had = all[chatId] ?? [];
  if (!had.some((x) => x.id === m.id)) all[chatId] = [...had, m];
}

/** Takes one lane's question off the chat: the chat's own (no zone), or one of the zones' beside it. */
function dropQuestion(all: Record<string, PendingQuestion[]>, chatId: string, zoneId?: string) {
  const rest = (all[chatId] ?? []).filter((q) => (q.zoneId ?? undefined) !== zoneId);
  if (rest.length) all[chatId] = rest; else delete all[chatId];
}

/** How many answers keep their speed readout: each word that comes copies the list. */
const STATS_KEPT = 500;
function keepStats(all: Record<string, MessageStats>, id: string, stats: MessageStats) {
  all[id] = stats;
  for (const old of Object.keys(all).slice(0, -STATS_KEPT)) delete all[old];
}

export function inStudyProject(s: Pick<AppStore, "chats" | "projects" | "activeChatId">): boolean {
  return !!s.activeChatId && !!studyInFront({ chats: s.chats, projects: s.projects, activeChatId: s.activeChatId, newChatProjectId: null });
}

/** The study project in front: the open chat's, or with none open the one a new chat is about to start in. */
export function studyInFront(s: Pick<AppStore, "chats" | "projects" | "activeChatId" | "newChatProjectId">): string | null {
  const pid = s.activeChatId ? s.chats.find((c) => c.id === s.activeChatId)?.projectId : s.newChatProjectId;
  return pid && s.projects.find((p) => p.id === pid)?.studyMode ? pid : null;
}

export function freshTurn(startedAt = Date.now()): TurnAggregate {
  return {
    startedAt,
    firstTokenAt: null,
    contentChars: 0,
    reasoningChars: 0,
    toolCallChars: 0,
    toolMs: 0,
    toolStartedAt: null,
    approvalMs: 0,
    approvalStartedAt: null,
    prefillMs: 0,
    prefillStartedAt: null,
    recentChars: [],
  };
}

/**
 * Folds one stream event into a turn's running totals. The primary turn and
 * every perspective zone run the same agentic loop and are accounted the same
 * way — they share this reducer so a zone's live banner and its saved stats
 * can't drift from the primary's, which is exactly what happened when the two
 * kept separate copies of this arithmetic.
 */
function applyTurnEvent(
  turn: TurnAggregate | undefined,
  event: import("@/lib/types").StreamEvent,
  now: number,
): TurnAggregate | undefined {
  if (!turn) return turn;
  switch (event.type) {
    case "assistant_start":
      // A new step of the agentic loop: the model is now re-encoding the whole
      // context, which is not generation. Only tracked once the turn has
      // produced something — the *first* step's encode is the time-to-first-
      // token, and the turn's clock has not started yet, so counting it here
      // would subtract it twice.
      return {
        ...turn,
        ...closeTools(turn, now),
        prefillStartedAt: turn.firstTokenAt === null ? null : now,
      };
    case "token":
      return {
        ...turn,
        firstTokenAt: turn.firstTokenAt ?? now,
        contentChars: turn.contentChars + textChars(event.delta),
        recentChars: pushSample(turn.recentChars, now, textChars(event.delta)),
        ...closePrefill(turn, now),
      };
    case "thinking_token":
      return {
        ...turn,
        firstTokenAt: turn.firstTokenAt ?? now,
        reasoningChars: turn.reasoningChars + textChars(event.delta),
        recentChars: pushSample(turn.recentChars, now, textChars(event.delta)),
        ...closePrefill(turn, now),
      };
    case "tool_call_start":
      // Output has started, even in a step that only calls tools (a window that
      // joined mid-turn may see no text at all): not "waiting for first token".
      return { ...turn, firstTokenAt: turn.firstTokenAt ?? now };
    case "tool_call_args_delta":
      // Tool arguments are generated tokens too — they cost the model time, so
      // they count toward the turn's output and throughput, and their first
      // delta ends the encode just as a content token would.
      return {
        ...turn,
        firstTokenAt: turn.firstTokenAt ?? now,
        toolCallChars: turn.toolCallChars + textChars(event.delta),
        recentChars: pushSample(turn.recentChars, now, textChars(event.delta)),
        ...closePrefill(turn, now),
      };
    case "tool_call_executing":
      // Mark when execution began so its wall-clock can be excluded from tok/s
      // (the model isn't generating while a tool runs). Reaching here also means
      // any approval was answered — approved calls execute, denied ones never
      // emit this.
      return { ...turn, toolStartedAt: turn.toolStartedAt ?? now, toolsRunning: (turn.toolsRunning ?? 0) + 1, ...closeApproval(turn, now) };
    case "tool_approval_required":
      // The clock that made a 50 tok/s provider report 1.0 (0.14.3). Held
      // separately from tool time: "the tools were slow" and "nobody was at the
      // keyboard" are different facts about a turn, and only one of them is
      // about the machine.
      return { ...turn, approvalStartedAt: turn.approvalStartedAt ?? now };
    case "tool_call_result": {
      // A denial produces a result with no execution, so the approval clock is
      // closed here too rather than only on the approved path.
      const approval = closeApproval(turn, now);
      const left = (turn.toolsRunning ?? 0) - 1;
      return { ...turn, ...approval, ...(left > 0 ? { toolsRunning: left } : closeTools(turn, now)) };
    }
    default:
      return turn;
  }
}

/** Append an output sample and drop everything outside the live window. */
function pushSample(
  samples: [number, number][],
  now: number,
  chars: number,
): [number, number][] {
  const cutoff = now - LIVE_RATE_WINDOW_MS;
  const kept = samples.filter(([at]) => at >= cutoff);
  kept.push([now, chars]);
  return kept;
}

/** Stop the tool clock, if one is running. */
function closeTools(turn: TurnAggregate, now: number): Partial<TurnAggregate> {
  return { toolsRunning: 0, toolMs: turn.toolMs + (turn.toolStartedAt === null ? 0 : now - turn.toolStartedAt), toolStartedAt: null };
}

/** The live step once `name` has answered: what still runs beside it is what it is on. */
function toolAnswered(live: StreamingState, name: string): StreamingState {
  const runningTools = [...(live.runningTools ?? [])];
  const at = runningTools.indexOf(name);
  if (at >= 0) runningTools.splice(at, 1);
  return { ...live, runningTools, runningTool: runningTools.at(-1) ?? null };
}

/** Stop the approval clock, if one is running. */
function closeApproval(turn: TurnAggregate, now: number): Partial<TurnAggregate> {
  if (turn.approvalStartedAt === null) return {};
  return {
    approvalMs: turn.approvalMs + (now - turn.approvalStartedAt),
    approvalStartedAt: null,
  };
}

/** Stop the prefill clock: output has started arriving for this step. */
function closePrefill(turn: TurnAggregate, now: number): Partial<TurnAggregate> {
  if (turn.prefillStartedAt === null) return {};
  return {
    prefillMs: turn.prefillMs + (now - turn.prefillStartedAt),
    prefillStartedAt: null,
  };
}

/**
 * The per-message stats readout for a finished assistant message, computed from
 * the turn aggregate rather than the last loop iteration — otherwise a
 * multi-step turn reports only its final step's tokens and time.
 */
function statsFromTurn(
  turn: TurnAggregate | undefined,
  fallback: StreamingState,
  now: number,
): MessageStats {
  const turnStart = turn?.startedAt ?? fallback.startedAt;
  const firstTokenAt = turn?.firstTokenAt ?? fallback.firstTokenAt;
  // Duration measures generation time, not network wait. With no streamed
  // tokens at all, fall back to total time so this never shows 0.
  const start = firstTokenAt ?? turnStart;
  return {
    durationMs: now - start,
    timeToFirstTokenMs: firstTokenAt !== null ? firstTokenAt - turnStart : null,
    contentChars: turn ? turn.contentChars : textChars(fallback.content),
    reasoningChars: turn ? turn.reasoningChars : textChars(fallback.reasoning),
    toolCallChars: turn
      ? turn.toolCallChars
      : fallback.pendingTools.reduce((n, t) => n + textChars(t.args), 0),
    // Any tool still marked running shouldn't normally happen at save time,
    // but count it rather than under-reporting tool time.
    toolMs: (turn?.toolMs ?? 0) + (turn?.toolStartedAt != null ? now - turn.toolStartedAt : 0),
    approvalMs:
      (turn?.approvalMs ?? 0) +
      (turn?.approvalStartedAt != null ? now - turn.approvalStartedAt : 0),
    prefillMs:
      (turn?.prefillMs ?? 0) +
      (turn?.prefillStartedAt != null ? now - turn.prefillStartedAt : 0),
  };
}

export interface PendingApproval {
  index: number;
  name: string;
  arguments: string;
  /**
   * The change a file-writing tool proposes, as a diff (0.10.2) — so approval
   * is an informed act rather than a judgement on a wall of proposed content.
   * Null for every other tool, and for a proposal with nothing to show.
   */
  diff: import("@/lib/types").FileDiff | null;
  /** Perspective zone awaiting approval; undefined = the primary turn. */
  zoneId?: string;
  /** Which request this is: sent back with the answer. */
  requestedAt: number;
}

/**
 * A turn that ended in failure rather than an answer (1.0).
 *
 * The backend has always emitted `error` for a failed provider call — bad key,
 * rate limit, unreachable host, model that doesn't exist — but the frontend used
 * to treat it purely as a signal to tear the stream down. Since no assistant
 * message is ever saved on that path, the whole turn then rendered as nothing at
 * all: the user's message sat there and the app looked like it had simply
 * stopped caring. Holding the message here lets the thread say what went wrong.
 */
export interface ChatError {
  message: string;
  at: number;
  /** Set when the failure was a perspective zone's rather than the primary's. */
  zoneId?: string;
  /** Put back from the stored failure after a reload (not a live error): it goes when the backend no longer has it. */
  fromLog?: boolean;
  /**
   * `"runaway"` for a run loop detection stopped (0.14.1). Not a provider
   * failure: the turn is still alive and about to answer, and none of the
   * provider advice — check your key, try again — applies. The card reads
   * differently for it.
   */
  kind?: "runaway" | "notice";
}

/** A settings bundle staged for import, raised from Settings, onboarding or a file drop. */
export interface PendingImport {
  bundle: SettingsBundle;
  /** File name or short description of where it came from, for the dialog. */
  source: string;
}

interface AppStore {
  // collections
  providers: Provider[];
  /** True once the first providers fetch has completed (gates onboarding). */
  providersLoaded: boolean;
  /** The chat list has been read at least once. */
  chatsLoaded: boolean;
  zones: Zone[];
  /** Zones that belong to one chat (models asked side by side): looked up by id (`lib/zoneById`), never listed. */
  chatOnlyZones: Zone[];
  chats: Chat[];
  projects: Project[];
  /** Icons a model drew (see `GeneratedIcon`), loaded with the projects. */
  generatedIcons: GeneratedIcon[];
  tags: Tag[];
  /** Global skill catalog — managed in Settings → Skills. */
  skills: Skill[];
  /** Saved parameterised runs (0.15.4). */
  savedRuns: import("@/lib/types").SavedRun[];
  refreshSavedRuns: () => Promise<void>;
  /** Folder-backed skills found on disk, offered alongside `skills`. */
  skillPacks: SkillPack[];
  /** Registered MCP servers (+ their tools and live status) — Settings → MCP. */
  mcpServers: McpServerView[];
  /** All memory entries across scopes — backs the settings viewer. */
  memories: Memory[];
  tagsByChat: Record<string, ChatTagEntry[]>;
  /** Every chat's tags in one flat list — drives sidebar chips + tag filtering. */
  chatTagLinks: ChatTagLink[];
  /** Perspective zones per chat: chatId → ChatZone[] */
  chatZonesByChat: Record<string, ChatZone[]>;

  // current selection
  activeChatId: string | null;
  messagesByChat: Record<string, Message[]>;
  streamingByChat: Record<string, StreamingState>;
  /** Active perspective streams: chatId → { zoneId → StreamingState } */
  perspectiveStreamsByChat: Record<string, Record<string, StreamingState>>;
  /** Running stats for the current user turn (survives multi-step loops). */
  turnByChat: Record<string, TurnAggregate>;
  /** The same running stats for each perspective zone: chatId → { zoneId → totals }.
   *  Kept per zone so every participant's banner reports its own generation,
   *  not the primary's and not a single loop iteration's. */
  perspectiveTurnByChat: Record<string, Record<string, TurnAggregate>>;
  /** Chat IDs whose title is currently being regenerated. */
  regeneratingTitles: Set<string>;
  /** Pending tool approvals per chat: chatId → one entry per participant (primary
   * + perspective zones) currently awaiting approval. */
  pendingApprovalByChat: Record<string, PendingApproval[]>;
  /** Questions a turn is paused on (`ask_user`), per chat: answered with the card, a phone or the API. */
  questionsByChat: Record<string, PendingQuestion[]>;
  /**
   * A request waiting out a backoff before it is retried, per chat. One entry
   * whichever participant is waiting: the banner and its stop button are the
   * same ones either way. Absent when nothing is retrying.
   */
  retryByChat: Record<string, { attempt: number; max: number; secondsLeft: number }>;
  /** The provider an unattended run waits on for a free slot (see `queued` stream event). */
  queuedByChat: Record<string, string>;
  /** Smart routing state per chat. null = idle, "routing" = LLM call in progress, done = zone was resolved. */
  routingByChat: Record<string, { status: "routing" } | { status: "done"; zoneId: string; zoneName: string } | null>;
  /**
   * Failures from the last turn, per chat — one entry for the primary plus one
   * per perspective zone that failed. Cleared when the next turn starts, so the
   * thread shows the current state rather than an archive of past outages.
   */
  errorsByChat: Record<string, ChatError[]>;
  dismissChatErrors: (chatId: string) => void;

  /**
   * Chats stopped by the session spend limit (0.14.3), keyed by chat.
   *
   * Separate from `errorsByChat` because it is not a failure and not
   * dismissable: the run is stopped and stays stopped until the limit is raised
   * or removed. Cleared when that happens, or when the chat is retried.
   */
  spendLimitByChat: Record<string, { spent: number; cap: number; midTurn: boolean; at: number }>;
  /** Raise (or remove, with 0) the session limit and resume the stopped chat. */
  raiseSpendLimit: (chatId: string, newCap: number) => Promise<void>;

  /**
   * Runs the app did not finish (0.22.0): it closed mid-run, or the provider
   * went away. Read for every chat on launch and again when one is opened or
   * fails; each offers Resume.
   */
  interruptedByChat: Record<string, import("@/lib/types").InterruptedRun>;
  loadInterruptedRuns: () => Promise<void>;
  /** Every wait for a plan's limit, those of chats not opened yet (a helper's) too: its lead and its row say them. */
  loadLimitResumes: () => Promise<boolean>;
  /** Re-read one chat's interrupted run and seed its loop-guard notices. */
  refreshTurnState: (chatId: string) => Promise<void>;
  /** A remote's event stream is back: end the turns that ended while it was down, and re-read the chats. */
  resyncAfterReconnect: () => Promise<void>;
  /** The connection went (and stayed gone), or came back: see `watchAway`. */
  setAway: (away: boolean) => void;
  /** Pick the chat's interrupted run up from its last completed step. */
  resumeRun: (chatId: string) => Promise<void>;
  /** Run one side answer again from its failure card. */
  retryAnswer: (chatId: string, zoneId: string) => Promise<void>;
  /** A message a phone could not hand to its computer: held and shown as "Will send when connected" (0.21). */
  unsentByChat: Record<string, UnsentSend[]>;
  /** Whether they are on their way now, and why the last try failed, for the card. */
  unsentNow: Record<string, { sending: boolean; why: string }>;
  holdUnsent: (chatId: string, item: UnsentSend) => void;
  /** Send a chat's held messages now. Safe to call twice: the second finds them on their way. */
  flushUnsent: (chatId: string) => Promise<boolean>;
  dropUnsent: (chatId: string) => void;
  dismissInterrupted: (chatId: string) => void;
  /** Chats waiting for a usage limit to reset (0.23.0), from their turn state. */
  limitResumeByChat: Record<string, import("@/lib/types").LimitResume>;
  /** Chats that ask before anything with an effect, whatever their zone allows (Run once), from their turn state. */
  asksFirstByChat: Record<string, "always" | "now">;
  cancelLimitResume: (chatId: string) => Promise<void>;
  runLimitResumeNow: (chatId: string) => Promise<void>;
  /** The latest plan usage each CLI reported (0.23.0), re-read after every turn. */
  planUsage: import("@/lib/types").PlanUsage;
  refreshPlanUsage: () => Promise<void>;

  /**
   * Messages the user sent while a turn was still running, per chat, waiting to
   * reach the model (0.9.12). The backend owns the real queue — this mirrors it
   * so the composer can show what's waiting and let the user take it back.
   * Entries clear on the `steer_delivered` / `pending_cleared` events.
   */
  pendingByChat: Record<string, PendingMessage[]>;
  /** Queue a message for a chat that is mid-turn. Returns false when the turn
   *  had already finished, meaning the caller should just send it normally. */
  queuePendingMessage: (chatId: string, text: string, mode: PendingMode, hidden?: string[], pick?: import("@/lib/types").MessagePick) => Promise<boolean>;
  cancelPendingMessage: (chatId: string, id: string) => Promise<void>;

  /** A settings bundle waiting on the user's confirmation. Null = no import in flight. */
  pendingImport: PendingImport | null;
  /** Stage a parsed bundle for confirmation (Settings, onboarding, or a dropped file). */
  stageImport: (pending: PendingImport) => void;
  clearImport: () => void;
  /** Per-message generation stats, keyed by message id. */
  statsByMessage: Record<string, MessageStats>;
  /** Turns that changed files, per chat — what "revert this turn" acts on (0.10.1).
   *  Refreshed when a chat opens and when a turn finishes, because whether a
   *  path has diverged is a fact about the disk now, not when it was written. */
  checkpointsByChat: Record<string, Checkpoint[]>;
  /** Each turn's changed files by diff (0.22.1), read with the checkpoints. */
  turnChangesByChat: Record<string, TurnChangeSet[]>;
  /** The reviewer's reviews per chat (0.24), read with the checkpoints and
   *  kept current from the `review` stream event. */
  reviewsByChat: Record<string, Review[]>;
  dismissReview: (review: Review) => Promise<void>;
  loadCheckpoints: (chatId: string) => Promise<void>;
  /** Put a checkpoint's paths back. Returns what actually happened to each. */
  revertCheckpoint: (
    chatId: string,
    checkpointId: string,
    paths?: string[],
    force?: boolean,
  ) => Promise<RestoreReport>;
  /** Whether each chat has a rewind that can be walked forward again (1.1).
   *  Refreshed alongside `checkpointsByChat`, which is the same question about
   *  the same store asked in the other direction. */
  rewindByChat: Record<string, RewindStatus>;
  /** Put the tree back to how it stood at a message, reversibly. */
  rewindToMessage: (
    chatId: string,
    messageId: string,
    force?: boolean,
  ) => Promise<RewindReport>;
  /** Undo the most recent rewind in this chat. Null when there was none. */
  rewindForward: (chatId: string, force?: boolean) => Promise<RestoreReport | null>;
  /** Current visual theme. Persisted via the backend settings table. */
  theme: ThemePrefs;
  /** Whether `theme` reflects what is stored rather than the defaults. Writes
   *  are whole-object, so one before the read lands is an erase. */
  themeLoaded: boolean;
  setTheme: (change: Partial<ThemePrefs> | ((now: ThemePrefs) => Partial<ThemePrefs>)) => Promise<void>;
  loadThemeFromBackend: () => Promise<boolean>;

  appSettings: AppSettings;
  /** True once app settings have been read from the backend (gates seeding). */
  appSettingsLoaded: boolean;
  /** The interface size on screen now (the root font size), whoever chose it. */
  uiPx: number;
  loadAppSettings: () => Promise<boolean>;
  /** A function is given the settings as the saves before it left them: for a change inside a group (`brain`,
   *  `approvals`), which is stored whole, so two quick changes don't undo each other. */
  setAppSettings: (change: Partial<AppSettings> | ((now: AppSettings) => Partial<AppSettings>)) => Promise<void>;

  // Voice / dictation (0.8.0) — transient recording state, not persisted.
  voiceSessionId: string | null;
  voiceRecording: boolean;
  voiceError: string | null;
  voiceInputDevices: import("@/lib/types").VoiceInputDevice[];
  startDictation: () => Promise<void>;
  stopDictation: () => Promise<string>;
  cancelDictation: () => Promise<void>;
  refreshVoiceInputDevices: () => Promise<void>;

  // Hands-free conversation mode (0.8.2): the chat whose STT↔TTS loop is active,
  // or null. Transient — not persisted.
  conversationChatId: string | null;
  setConversationChatId: (id: string | null) => void;

  // ui
  /** The Settings dialog is up. Settings as a tab is the layout's `@settings`. */
  settingsOpen: boolean;
  /** A request to open Settings went to its tab: its search field takes focus once. */
  settingsTabFocus: boolean;
  zonesPanelOpen: boolean;
  /**
   * Ask the Zones page to open straight into the editor rather than onto the
   * library grid: `zoneId` is the zone to edit, or null to start a new one.
   *
   * There is no separate zone-editor modal any more (0.12.4). Editing a zone
   * from the chat's zone picker used to open one shell and editing the same
   * zone from Configure Zones another, so the same form arrived at two
   * different sizes with its sidebar in two different places. One panel, one
   * form: `openZoneEditor` now routes every entry point through here.
   */
  zoneLibraryInitialEdit: { zoneId: string | null } | null;
  /**
   * The Settings page on screen (a tab id in SettingsModal). Zones is one of
   * them (0.18.1): Configure Zones was a second panel with a second rail, and
   * moving between the two changed the whole left side of the window.
   */
  settingsTab: string;
  /** The step Settings → Connections opens on (`openConnections`); it clears it. */
  connectTarget: string | null;
  /** Bumped by every request to open the Zones page, so it mounts fresh. */
  zoneLibraryNonce: number;
  /**
   * The chat whose session replay is on screen, or null.
   *
   * Kept in the store rather than in the chat panel because replay is offered
   * from two places now (#13) — the chat's own menu and the sidebar's
   * right-click menu — and the sidebar can ask for a chat that isn't the open
   * one.
   */
  replayChatId: string | null;
  /** The chat whose Share dialog is open (docs/LIVE_SHARING.md). */
  shareChatId: string | null;
  defaultZoneId: string | null;
  shortcutsHelpOpen: boolean;
  helpOpen: boolean;
  helpTopic: string | null;
  /** Whether the sidebar is expanded. Persisted across sessions (ui.sidebarOpen). */
  sidebarOpen: boolean;
  /** Bumped to ask whichever composer is mounted (InputBar / HomeScreen) to focus. */
  focusComposerNonce: number;
  /** The next message from the composer on screen is a deep research run (the Telescope button, ⌘K). */
  researchArmed: boolean;
  setResearchArmed: (on: boolean) => void;

  // actions
  refreshProviders: () => Promise<void>;
  refreshZones: () => Promise<void>;
  refreshChats: () => Promise<void>;
  /**
   * Show a chat (or, with null, the new-chat screen) in the main column's
   * tiles — see `navigate` in lib/tabLayout.ts for what `where` does. Left
   * out, it is the user's "Clicking a chat" setting (`chatClickOpens`).
   */
  setActiveChat: (id: string | null, where?: "here" | "tab" | "right") => Promise<void>;
  /**
   * A message the thread should scroll to and flash once it is rendered
   * (0.15.0). Set by cross-chat search; cleared by `MessageThread` as soon as
   * it has landed, so re-entering the chat later does not jump again.
   */
  /** A search hit to scroll to once its chat's thread has it (0.15.0). Keyed by
   *  chat: every mounted thread watches this, and only that chat's may take it. */
  pendingJump: { chatId: string; messageId: string } | null;
  /** Open `chatId` and scroll to `messageId` once its thread has loaded. */
  jumpToMessage: (chatId: string, messageId: string) => Promise<void>;
  clearPendingJump: () => void;
  /**
   * Fork a chat at a message into a new chat and switch to it.
   *
   * `restoreFiles` rewinds the working tree to the same point (0.10.1), so the
   * branch starts from the tree the copied history describes rather than from
   * whatever three later turns left behind. Returns the restore reports so
   * conflicts — a file edited outside the app — can be shown rather than
   * swallowed.
   */
  branchFromMessage: (
    chatId: string,
    messageId: string,
    solo?: boolean,
    zoneId?: string | null,
    restoreFiles?: boolean,
    scope?: import("@/lib/types").ForkScope,
    standalone?: boolean,
  ) => Promise<import("@/lib/types").RestoreReport[]>;
  /** Hand-edit an assistant message's text in place (persists + flags edited). */
  editMessage: (chatId: string, messageId: string, text: string) => Promise<void>;
  loadMessages: (chatId: string) => Promise<void>;
  loadPending: (chatId: string) => Promise<void>;
  applyStreamEvent: (chatId: string, event: import("@/lib/types").StreamEvent, perspectiveZoneId?: string) => void;
  /**
   * Stop a chat's turn and release the window from it at once (0.18) — the
   * backend is told, but the composer does not wait to hear back.
   */
  stopChat: (chatId: string) => Promise<void>;
  setChatTitle: (chatId: string, title: string) => void;
  setChatZone: (chatId: string, zoneId: string | null) => Promise<void>;
  setChatSmart: (chatId: string, smart: boolean) => Promise<void>;
  /** Plan mode (0.12.0) — the user's hand on the same switch the model has. */
  setChatPlanMode: (chatId: string, on: boolean) => Promise<void>;
  /** This chat's own planEntry (0.22.1); null inherits. */
  setChatPlanEntry: (chatId: string, entry: PlanEntry | null) => Promise<void>;
  /**
   * The plan waiting on the user, per chat. Loaded when a chat opens and
   * refreshed when a turn files one, so a plan proposed yesterday is still
   * there to approve today rather than living only in the live stream.
   */
  pendingPlanByChat: Record<string, Plan | null>;
  loadPendingPlan: (chatId: string) => Promise<void>;
  /**
   * Every plan in a chat and in the subchats below it (0.12.1) — the live task
   * state the checklist renders from, and, in a Multizone run, the leader's
   * plan and its sub-agents' in one list.
   */
  planTreeByChat: Record<string, Plan[]>;
  loadPlanTree: (chatId: string) => Promise<void>;
  setPlanSteps: (chatId: string, planId: string, steps: PlanStep[]) => Promise<void>;
  /** Skip a step of a plan, or bring it back: shown as skipped and not run (BU 1). */
  skipPlanStep: (chatId: string, planId: string, stepId: string, skip: boolean) => Promise<void>;
  requestPlanStop: (chatId: string, planId: string) => Promise<void>;
  approvePlan: (chatId: string, planId: string, steps: PlanStep[] | null, edited: boolean) => Promise<void>;
  rejectPlan: (chatId: string, planId: string) => Promise<void>;
  /** "Discard plan" (BU 4): declined, and the chat leaves plan mode. */
  discardPlan: (chatId: string, planId: string) => Promise<void>;
  /** Re-title a chat. `wholeConversation` (a user-forced regenerate) titles the
   *  chat as it now stands rather than from its opening message alone. */
  regenerateTitle: (chatId: string, wholeConversation?: boolean) => Promise<void>;
  /**
   * `hunks` approves only part of a previewed file change (0.10.2): the call
   * still runs, against exactly the content the user agreed to.
   */
  respondApproval: (
    chatId: string,
    zoneId: string | undefined,
    approved: boolean,
    hunks?: number[],
    /** The `requestedAt` of the request being answered. */
    asked?: number,
  ) => Promise<void>;

  /** Open Settings: the dialog, or the tab (see `settingsOpensIn`). */
  openSettings: () => void;
  closeSettings: () => void;
  /** Settings as a tab in the main column, whatever the setting says. */
  showSettingsTab: () => void;
  /** Show the session replay for `chatId`. */
  openReplay: (chatId: string) => void;
  openShare: (chatId: string | null) => void;
  closeReplay: () => void;
  /** Open Settings → Zones on the editor for `id` (null = a new zone). */
  openZoneEditor: (id: string | null) => void;
  openZonesPanel: () => void;
  closeZonesPanel: () => void;
  /** Open Settings on the Zones page. */
  openZoneLibrary: () => void;
  setSettingsTab: (tab: string) => void;
  setDefaultZone: (id: string | null) => Promise<void>;
  loadDefaultZone: () => Promise<boolean>;
  openShortcutsHelp: () => void;
  /** The in-app help, at a topic id when given. */
  openHelp: (topic?: string) => void;
  closeHelp: () => void;
  closeShortcutsHelp: () => void;
  setSidebarOpen: (open: boolean) => void;
  toggleSidebar: () => void;
  /** The right-hand workspace panel: plan, terminals, files, context (0.17.9). */
  workspaceOpen: boolean;
  setWorkspaceOpen: (open: boolean) => void;
  /** A section the panel should scroll to and expand; consumed once it has. */
  workspaceFocus: WorkspaceSection | null;
  focusWorkspace: (section: WorkspaceSection | null) => void;
  /**
   * The main column's tiles (0.18.3): chats, open files and the new-chat
   * screen as tabs in groups that split rows and columns — see
   * lib/tabLayout.ts. One layout for the window, persisted under
   * `ui.tabLayout`, so the chats left open are open again next launch.
   */
  tabLayout: TabLayout;
  /**
   * Open a file as a tab in the focused group. `background` leaves you where
   * you are — the middle-click habit: queue up three files from the tree
   * without the view jumping away each time.
   */
  openWorkspaceFile: (path: string, background?: boolean) => void;
  /**
   * Pop a study set (or a review session) out into its own tab beside the
   * chat — see `openBeside`. `title` names the tab until it has loaded.
   */
  openStudyTab: (tab: string, title?: string) => void;
  /** Tab names for study tabs, by tab id. */
  studyTabTitles: Record<string, string>;
  /** Every board, without strokes (Workings phase 1): names the tabs and the sidebar list. */
  boards: Board[];
  /** False when the list could not be read (an older server), so nothing is pruned on it. */
  loadBoards: () => Promise<boolean>;
  setStudyTabTitle: (tab: string, title: string) => void;
  /** Close one tab, or the focused group's active one. */
  closeWorkspaceFile: (path?: string) => void;
  /**
   * Apply a change to the tiles. The chat in the focused group becomes the
   * active chat — the one the workspace panel and shortcuts act on.
   */
  updateTabLayout: (fn: (l: TabLayout) => TabLayout) => void;
  /** The tabs closed last (lib/closedTabs.ts), newest at the end. */
  closedTabs: Closed[];
  canReopenTab: () => boolean;
  /** Ctrl+Shift+T: the tab closed last, back where it was; again, the one before it. False: none is left to bring back. */
  reopenTab: () => boolean;
  /** The tabs these chats had when they were deleted, after Undo. */
  reopenTabsOf: (chatIds: string[]) => void;
  /** Dock the sidebar and the workspace sections back at the window's edges (0.21.0). */
  resetPanels: () => void;
  /** Signal the active composer to take keyboard focus. */
  focusComposer: () => void;
  /**
   * Text to drop into the chat composer, with a nonce so the same text can be
   * staged twice (0.15.4). Staged rather than sent: a saved run is kept because
   * it worked once, and seeing the filled-in prompt is how you tell it still does.
   */
  composerDraft: { text: string; nonce: number; mode: "replace" | "append"; chatId?: string; /** A composer has taken it: one that mounts later (a phone shows only the chat in front) skips it. */ taken?: boolean; /** Attachments staged with it, e.g. a board's picture. */ attachments?: PendingAttachment[] };
  /**
   * `append` adds to whatever is already typed instead of replacing it —
   * referencing a chart or a table (0.16.1) is something you do *while*
   * writing the question about it, so replacing the question would be exactly
   * the wrong move.
   */
  setComposerDraft: (text: string, mode?: "replace" | "append", chatId?: string, attachments?: PendingAttachment[]) => void;
  /** Command palette (0.15.1) — one keystroke to anything with a name. */
  commandPaletteOpen: boolean;
  /**
   * Bumped to put the cursor in the sidebar's message-search box. A nonce
   * rather than a boolean for the same reason `focusComposerNonce` is one:
   * asking twice in a row has to work.
   */
  focusChatSearchNonce: number;
  focusChatSearch: () => void;
  openCommandPalette: () => void;
  closeCommandPalette: () => void;

  projectsPanelOpen: boolean;
  projectsPanelInitId: string | null;
  /** Bumped when a project is asked for by name: an open panel starts over on it. */
  projectsPanelAsked: number;
  openProjectsPanel: (projectId?: string) => void;
  closeProjectsPanel: () => void;

  /** Project pre-selected for the next new chat, consumed by HomeScreen. */
  newChatProjectId: string | null;
  /** Zone pre-selected for the next new chat (a saved run's, or ⌘K's "New chat in"), consumed the same way. */
  newChatZoneId: string | null;
  /** Bumped every time a new-chat action is triggered; HomeScreen watches this to reset its state. */
  newChatTimestamp: number;
  /**
   * Start the new-chat screen afresh. `zoneId` picks its zone and `draft`
   * fills its composer: a run opens the same screen New chat does (0.22),
   * rather than an empty chat that looks like nothing else in the app.
   */
  triggerNewChat: (projectId?: string | null, opts?: { zoneId?: string | null; draft?: string; attachments?: PendingAttachment[] }) => void;

  /** Persists the HomeScreen composer text across navigations. */
  homeScreenDraft: string;
  setHomeScreenDraft: (text: string) => void;
  /** The staged attachments of that same draft. Kept beside the text because a
   *  draft is the text *and* what was dropped on it — leaving one behind on a
   *  trip to another chat silently loses files the user had already picked.
   *  In memory only, like the text: never written to disk. */
  /** Files shared in from another app (Android), waiting for the new-chat composer to take them. */
  incomingFiles: File[];
  refreshProjects: () => Promise<void>;
  refreshTags: () => Promise<void>;
  refreshSkills: () => Promise<void>;
  refreshSkillPacks: () => Promise<void>;
  refreshMcpServers: () => Promise<void>;
  refreshMemories: () => Promise<void>;
  refreshChatTagLinks: () => Promise<void>;
  loadChatTags: (chatId: string) => Promise<void>;
  setChatProject: (chatId: string, projectId: string | null) => Promise<void>;
  toggleProjectContext: (chatId: string, enabled: boolean) => Promise<void>;
  toggleKnowledge: (chatId: string, enabled: boolean) => Promise<void>;
  addChatTag: (chatId: string, tagId: string) => Promise<void>;
  removeChatTag: (chatId: string, tagId: string) => Promise<void>;
  toggleChatTagContext: (chatId: string, tagId: string, enabled: boolean) => Promise<void>;

  loadChatZones: (chatId: string) => Promise<void>;
  addPerspectiveZone: (chatId: string, zoneId: string) => Promise<void>;
  removePerspectiveZone: (chatId: string, zoneId: string) => Promise<void>;
  setChatPerspectiveMode: (
    chatId: string,
    mode: "sequential" | "parallel" | null,
  ) => Promise<void>;
}

/** Remove the pending approval for one participant (matched by zoneId; the
 * primary's is the one with no zoneId) from a chat's approval list. */
function dropApproval(
  list: PendingApproval[] | undefined,
  zoneId: string | undefined,
): PendingApproval[] {
  return (list ?? []).filter((a) => a.zoneId !== zoneId);
}

type PendingTool = { index: number; name: string; args: string };

/**
 * Open (or re-label) the pending tool block for a stream index. A start can
 * arrive before the function name is known — providers differ — so a later
 * start fills the name in; an empty name never overwrites a known one.
 */
function upsertToolStart(pending: PendingTool[], index: number, name: string): PendingTool[] {
  if (pending.some((t) => t.index === index)) {
    return pending.map((t) => (t.index === index && name ? { ...t, name } : t));
  }
  return [...pending, { index, name, args: "" }];
}

/**
 * Append streamed argument text to a pending tool block, creating the block if
 * no start was seen for this index. Dropping unmatched deltas used to make the
 * whole argument build-up invisible whenever a provider's opening delta didn't
 * carry a name — the tool call then appeared out of nowhere, fully formed.
 */
function appendToolArgs(pending: PendingTool[], index: number, delta: string): PendingTool[] {
  if (!pending.some((t) => t.index === index)) {
    return [...pending, { index, name: "", args: delta }];
  }
  return pending.map((t) => (t.index === index ? { ...t, args: t.args + delta } : t));
}

/** Whether a saved assistant message asked for tools (its `toolCalls` is a JSON array). */
function hasToolCalls(m: Message): boolean {
  if (!m.toolCalls) return false;
  try {
    const arr = JSON.parse(m.toolCalls);
    return Array.isArray(arr) && arr.length > 0;
  } catch {
    return false;
  }
}

function freshStreaming(messageId: string): StreamingState {
  return {
    messageId,
    content: "",
    reasoning: "",
    phase: "thinking",
    pendingTools: [],
    runningTool: null,
    startedAt: Date.now(),
    firstTokenAt: null,
  };
}

function withoutPending(s: Pick<AppStore, "pendingByChat">, chatId: string, id: string) {
  const rest = (s.pendingByChat[chatId] ?? []).filter((p) => p.id !== id);
  const next = { ...s.pendingByChat };
  if (rest.length === 0) delete next[chatId];
  else next[chatId] = rest;
  return { pendingByChat: next };
}

/** A turn this window joined part-way through (a reload mid-step): live, phase unknown until an event says. */
function joinedStreaming(chatId: string): StreamingState {
  return { ...freshStreaming(`joined:${chatId}`), phase: "joined" };
}

/** What the computer says is being written, put where it is shown live. Only there: a lane that isn't live joins at its next word. */
function withWriting(s: Pick<AppStore, "streamingByChat" | "perspectiveStreamsByChat">, chatId: string, writing: Writing[] = []) {
  let { streamingByChat, perspectiveStreamsByChat } = s;
  for (const w of writing) {
    const live = w.zoneId ? perspectiveStreamsByChat[chatId]?.[w.zoneId] : streamingByChat[chatId];
    const next = live && caughtUp(live, w);
    if (!next || next === live) continue;
    // Still being written, so past "joined"; and what an earlier step called is not this one's.
    if (next.phase === "joined" || next.phase === "away" || next.messageId !== live.messageId) Object.assign(next, { phase: next.content ? "answering" : "thinking", pendingTools: [], runningTool: null, runningTools: [], firstTokenAt: next.firstTokenAt ?? Date.now() });
    if (w.zoneId) perspectiveStreamsByChat = { ...perspectiveStreamsByChat, [chatId]: { ...perspectiveStreamsByChat[chatId], [w.zoneId]: next } };
    else streamingByChat = { ...streamingByChat, [chatId]: next };
  }
  return { streamingByChat, perspectiveStreamsByChat };
}

/** The computer's totals for each lane that is live here. */
function withTimings(
  s: Pick<AppStore, "turnByChat" | "perspectiveTurnByChat">,
  live: Pick<AppStore, "streamingByChat" | "perspectiveStreamsByChat">,
  chatId: string,
  timings: Timing[] = [],
) {
  let { turnByChat, perspectiveTurnByChat } = s;
  const now = Date.now();
  for (const t of timings) {
    if (!(t.zoneId ? live.perspectiveStreamsByChat[chatId]?.[t.zoneId] : live.streamingByChat[chatId])) continue;
    const had = t.zoneId ? perspectiveTurnByChat[chatId]?.[t.zoneId] : turnByChat[chatId];
    const next = seededTurn(had ?? freshTurn(now), t, now);
    if (t.zoneId) perspectiveTurnByChat = { ...perspectiveTurnByChat, [chatId]: { ...perspectiveTurnByChat[chatId], [t.zoneId]: next } };
    else turnByChat = { ...turnByChat, [chatId]: next };
  }
  return { turnByChat, perspectiveTurnByChat };
}

/** Chats asked about just now, so that every word after a gap doesn't ask again. */
const catchingUp = new Set<string>();
function catchUp(chatId: string, live: StreamingState | undefined) {
  // One not on screen is asked about when it is opened (`refreshTurnState`).
  if (!live?.ahead || catchingUp.has(chatId) || !watchedChats().includes(chatId)) return;
  catchingUp.add(chatId);
  void api.chatTurnState(chatId)
    .then((st) => useApp.setState((s) => {
      const live = withWriting(s, chatId, st.writing);
      return { ...live, ...withTimings(s, live, chatId, st.timings) };
    }), () => {}) // the next word asks again
    .finally(() => setTimeout(() => catchingUp.delete(chatId), 1000));
}

/** A plan the strip or the panel just changed, put back in both of the chat's plan maps (0.22.1). */
function withPlan(s: Pick<AppStore, "pendingPlanByChat" | "planTreeByChat">, chatId: string, updated: Plan) {
  return {
    pendingPlanByChat:
      s.pendingPlanByChat[chatId]?.id === updated.id ? { ...s.pendingPlanByChat, [chatId]: updated } : s.pendingPlanByChat,
    planTreeByChat: {
      ...s.planTreeByChat,
      [chatId]: (s.planTreeByChat[chatId] ?? []).map((p) => (p.id === updated.id ? updated : p)),
    },
  };
}

/** A change to a plan's steps: on screen at once, then saved after the changes before it. */
function editPlan(chatId: string, planId: string, change: (steps: PlanStep[]) => PlanStep[], save: () => Promise<Plan>) {
  const { pendingPlanByChat, planTreeByChat, loadPendingPlan, loadPlanTree } = useApp.getState();
  const pending = pendingPlanByChat[chatId];
  const plan = pending?.id === planId ? pending : planTreeByChat[chatId]?.find((p) => p.id === planId);
  if (plan) useApp.setState((s) => withPlan(s, chatId, { ...plan, steps: JSON.stringify(change(parsePlanSteps(plan))) }));
  return savePlanEdit(planId, save, {
    saved: (updated) => useApp.setState((s) => withPlan(s, chatId, updated)),
    failed: () => void Promise.all([loadPendingPlan(chatId), loadPlanTree(chatId)]),
  });
}

/** When each chat's last turn ended in this window, so a stale "running" turn-state can't revive it. */
const turnEndedAt: Record<string, number> = {};
/** Lanes stopped here a moment ago: what they had written, for the answer that is saved after it. */
const stopping: Record<string, { stats: MessageStats; at: number }> = {};
const laneKey = (chatId: string, zoneId?: string | null) => `${chatId}|${zoneId ?? ""}`;

export type BackgroundEffect =
  | "none" | "particles" | "orbs" | "aurora" | "grid" | "stars" | "shooting"
  | "waves" | "fireflies" | "boids"
  | "matrix" | "topography" | "puzzle" | "mountains" | "fish";

/**
 * How a translucent surface treats what is behind it:
 *  - `frosted` — blurred and desaturated, the classic frosted pane.
 *  - `clear`   — no blur, so the background effect stays legible through it.
 *  - `tinted`  — frosted, with the accent colour bled into the glass.
 */
export type GlassStyle = "frosted" | "clear" | "tinted";

export type TitleBarMode = "shown" | "autohide" | "hidden";

export interface ThemePrefs {
  mode: "dark" | "light";
  accent: string;
  backgroundEffect: BackgroundEffect;
  effectSpeed: number;
  effectDensity: number;
  effectOpacity: number;
  effectColor: string;
  /**
   * Degrees of hue spread around the effect colour (0 = every element exactly
   * the chosen colour). Elements are fanned across ±this range by index, so a
   * flock or a contour stack reads as a palette rather than one flat tone.
   */
  effectHue?: number;
  shadowsEnabled: boolean;
  /**
   * Glass / transparency (0.9.15). Off by default — a translucent UI is a taste,
   * and it only makes sense over something worth seeing, so it pairs with the
   * background effect. `glassStyle` picks how the light behaves; `glassStrength`
   * is how far through it you can see.
   */
  glassEnabled?: boolean;
  glassStyle?: GlassStyle;
  glassStrength?: number;
  /** Blur behind the panes as a multiple of the style's own (0–2, default 1);
   *  0 lets the background show crisp through them. See paneBlur in lib/themes.ts. */
  glassBlur?: number;
  /** Follow the system's light/dark setting (0.20). `mode` is still the mode in
   *  force — it is rewritten when the system changes — so nothing that reads it
   *  has to know about this. */
  followSystem?: boolean;
  /**
   * What is painted behind the panes (0.20): it shows in the gaps between them
   * and through glass. A built-in gradient, or `custom` with the three fields
   * after it. See lib/themes.ts.
   */
  backdrop?: BackdropId;
  backdropFrom?: string;
  backdropTo?: string;
  backdropAngle?: number;
  /** A slow drift of the backdrop. */
  backdropMotion?: boolean;
  /**
   * A see-through window (0.20): the backdrop and the panes let the desktop
   * show through, at `windowOpacity`, and `windowBlur` asks Windows to blur
   * (or tint, Mica) what is behind. Text stays solid.
   */
  windowTransparent?: boolean;
  windowOpacity?: number;
  windowBlur?: WindowBlur;
  /**
   * The title bar (0.20): shown, collapsed to a hover strip along the top edge
   * until the pointer (or keyboard focus) reaches it, or gone, with the window
   * buttons in a small cluster that the top edge reveals. See TitleBar.tsx.
   */
  titleBar?: TitleBarMode;
  /** The gap between panes and their corner radius, in px (0.24): Trellis's
   *  --trellis-gap and --trellis-radius, handed over as tokens in Tiles.tsx.
   *  Layout, not palette, so changing them keeps a built-in theme. */
  paneGap?: number;
  paneRadius?: number;
  /**
   * Per-mode overrides of the base palette (0.9.4). Kept separate for dark and
   * light so a blue background chosen for dark doesn't follow you into light,
   * where it would be unreadable. Any key left out falls back to the stylesheet.
   */
  colorsDark?: Partial<Record<ThemeColorKey, string>>;
  colorsLight?: Partial<Record<ThemeColorKey, string>>;
  /**
   * A stylesheet the user (or a model, over the API) appends to the app's own
   * (0.11.3). Six palette colours and a set of toggles cannot express "make the
   * sidebar narrower" or "square off every corner", and the alternative to a
   * text box is an ever-growing settings panel chasing requests one at a time.
   *
   * It is injected last, so it wins on equal specificity, and it is kept behind
   * `customCssEnabled` so a rule that hides something important can be switched
   * off without first finding it in the text.
   */
  customCss?: string;
  customCssEnabled?: boolean;
  /**
   * How your own messages are drawn (0.21.0): `bubble` (the default) is a
   * deep accent bubble with its skills in a drawer under it; `editorial` sets
   * the prompt as large prose with its skills as timeline steps. The composer's
   * command tokens and the `/` menu follow it.
   */
  messageStyle?: "bubble" | "editorial";
  /**
   * How a board's cards that are not chats look (0.23.11): `chat` (the default)
   * gives them the chat card's frame and header, `glance` one big thing each,
   * `ledger` thin lines and columns, `colour` a fill of the theme's colour.
   */
  gridCards?: import("@/lib/gridTheme").GridLook;
  /** What plays while the app opens (lib/splash.ts); unset is "still". */
  startupAnimation?: import("@/lib/splash").StartupAnimation;
}

/**
 * How much custom CSS is allowed. Not a security boundary — the sheet is the
 * user's own and already runs in their window — but a stylesheet this long is a
 * mistake (a paste of the wrong buffer, a model in a loop), and re-parsing it on
 * every theme write is the kind of thing that makes an app feel broken.
 */
export const MAX_CUSTOM_CSS = 100_000;

/** The palette entries a user may override, and the CSS variable each drives. */
export { THEME_COLOR_KEYS };

export type ThemeColorKey = keyof typeof THEME_COLOR_KEYS;

const DEFAULT_THEME: ThemePrefs = {
  mode: "dark",
  accent: "#4f9cf9",
  backgroundEffect: "none",
  effectSpeed: 1.0,
  effectDensity: 60,
  effectOpacity: 0.5,
  effectColor: "accent",
  effectHue: 20,
  shadowsEnabled: true,
  glassEnabled: false,
  glassStyle: "frosted",
  glassStrength: 0.5,
  glassBlur: 1,
  followSystem: false,
  backdrop: "solid",
  backdropMotion: false,
  windowTransparent: false,
  windowOpacity: 0.85,
  windowBlur: "blur",
  titleBar: "shown",
  paneGap: PANE_GAP_DEFAULT,
  paneRadius: PANE_RADIUS_DEFAULT,
  customCss: "",
  customCssEnabled: false,
};

const systemDark = typeof window !== "undefined" ? window.matchMedia?.("(prefers-color-scheme: dark)") : undefined;

/**
 * The theme with `mode` brought in line with the system, when it follows it.
 * A theme set over the API is taken as it was stored, so an unknown mode reads
 * as dark and an accent that is no colour as the default's (sweep 30: "purple"
 * left the window neither light nor dark, and "zzz" blanked every accent).
 */
function withSystemMode(stored: ThemePrefs): ThemePrefs {
  const sane: ThemePrefs["mode"] = stored.mode === "light" ? "light" : "dark";
  const accent = typeof stored.accent === "string" && CSS.supports("color", stored.accent) ? stored.accent : DEFAULT_THEME.accent;
  const t: ThemePrefs = sane === stored.mode && accent === stored.accent ? stored : { ...stored, mode: sane, accent };
  if (!t.followSystem || !systemDark) return t;
  const mode = systemDark.matches ? "dark" : "light";
  return t.mode === mode ? t : { ...t, mode };
}

const LEGACY_FONT_SIZE: Record<string, number> = { normal: 14, large: 16, xl: 18 };

/** The webfont `<link>`, found by id rather than held in a variable — `index.html`
 *  may have created it before this module ever ran (see `saveBootSnapshot`). */
const FONT_LINK_ID = "mz-font-link";

function fontLinkEl(): HTMLLinkElement | null {
  return document.getElementById(FONT_LINK_ID) as HTMLLinkElement | null;
}

/**
 * Where the pre-paint restore in `index.html` reads from, and the version tag
 * that lets a future change to the format invalidate every stored copy at once.
 */
const BOOT_SNAPSHOT_KEY = "mz.boot.v1";

/**
 * Cache the appearance decisions currently stamped on `<html>` so the next launch
 * can put them back before it paints.
 *
 * Deliberately dumb: it copies the element's own `style` and `class` rather than
 * the preferences behind them, so it cannot fall out of step with the two
 * functions that write them, and adding a new theme toggle needs nothing here.
 * The start-up animation is not on the element, so it is kept beside them.
 * The user's custom stylesheet is *not* carried — it has to be the last sheet in
 * the document to win, and at boot the app's own stylesheet has not been injected
 * yet, so restoring it early would quietly change which rules apply.
 */
function saveBootSnapshot(theme = useApp.getState().theme) {
  try {
    localStorage.setItem(
      BOOT_SNAPSHOT_KEY,
      JSON.stringify({
        cls: document.documentElement.className,
        style: document.documentElement.getAttribute("style") ?? "",
        fontHref: fontLinkEl()?.href ?? "",
        anim: startupAnimation(theme.startupAnimation),
      }),
    );
  } catch {
    // Storage full or unavailable. The only cost is the launch flash we used to
    // have unconditionally, so there is nothing to report.
  }
}

/**
 * Layer partial settings over the defaults, nested objects included.
 *
 * A plain spread only fills in *missing top-level keys*, which is wrong for the
 * one field that has structure: a saved `approvals` from before `editAllow`
 * existed replaced the default whole and left those lists `undefined`, so the
 * Chat tab crashed on the first list editor that joined one. Every merge of
 * saved settings goes through here so a field added to `ApprovalPolicy` can
 * never do that again.
 */
/**
 * Layer partial settings over the defaults, later parts winning.
 *
 * `undefined` never wins (0.17.4). `Object.assign` copies an explicit
 * `undefined` over a real value — `{...saved, apiEnabled: undefined}` is *not*
 * `{...saved}` — so any caller writing `{ x: cond ? true : undefined }` to mean
 * "set it, or leave it alone" was silently erasing `x`.
 *
 * That is exactly what happened: turning remote access off wrote
 * `apiEnabled: undefined` and `apiToken: undefined`, which persisted as false
 * and empty, and the API server then refused to start on the next launch with
 * nothing on screen to explain why. Found by reading `/api/health` on a running
 * app and seeing `enabled: false` reported by a bound socket.
 *
 * Dropping undefined here rather than at each call site makes the intuitive
 * reading the true one everywhere, and there is no setting whose meaning is
 * "explicitly undefined".
 */
function mergeAppSettings(...parts: Partial<AppSettings>[]): AppSettings {
  const defined = parts.map((part) =>
    sameKindAsDefault(DEFAULT_APP_SETTINGS, Object.fromEntries(Object.entries(part ?? {}).filter(([, v]) => v !== undefined)), SETTING_KINDS),
  );
  const merged = Object.assign({ ...DEFAULT_APP_SETTINGS }, ...defined) as AppSettings;
  merged.approvals = normalizeApprovals(merged.approvals);
  merged.uiSizeAuto = followsScreen(Object.assign({}, ...defined));
  return merged;
}

function applyAppSettingsToDom(settings: AppSettings) {
  // Interface size rides the root font size, which is what every rem-based size in the app resolves against.
  const { ui, message } = sizesFor(settings, thisScreen());
  document.documentElement.style.setProperty("--font-size-message", `${message}px`);
  document.documentElement.style.fontSize = `${ui}px`;
  document.documentElement.style.setProperty("--mz-ui", String(Math.max(1, ui / UI_PX))); // what is written in px is made bigger by it
  document.documentElement.toggleAttribute("data-big-screen", settings.uiSizeAuto && ui > UI_PX);
  if (useApp.getState().uiPx !== ui) useApp.setState({ uiPx: ui });

  const family = settings.fontFamily?.trim();
  if (family) {
    document.documentElement.style.setProperty("--font-family", `"${family}", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif`);
  } else {
    document.documentElement.style.removeProperty("--font-family");
  }

  // Inter ships with the app (assets/fonts/inter.css), so only a face the user
  // picked is fetched, from Google Fonts. index.html replays it at next launch.
  const href = pickedFontHref(family);
  let link = fontLinkEl();
  if (!href) link?.remove();
  else if (link?.href !== href) {
    link?.remove();
    link = document.createElement("link");
    link.id = FONT_LINK_ID;
    link.rel = "stylesheet";
    link.href = href;
    document.head.appendChild(link);
  }

  saveBootSnapshot();
}

function applyThemeToDom(theme: ThemePrefs) {
  paintTheme(theme);
  wearTheme(paletteOf(theme), lookOf(theme.gridCards)); // now, while little is on the page: the first board used to, with every open chat behind it
  applyWindowBlur(theme);
  applyCustomCss(theme);
  saveBootSnapshot(theme);
}

/** The window effect last asked for, so a theme write that did not change it
 *  does not cost a round trip to the window. */
let appliedWindowBlur: WindowBlur | null = null;

/**
 * Ask the OS to blur (Acrylic; macOS vibrancy) or tint (Mica; macOS's window
 * material) what is behind a see-through window. Only the parts the page leaves transparent show it, which is why
 * this is off unless the window is see-through. Outside the desktop shell
 * (a phone, a browser) there is no window to ask, and the failure is ignored.
 */
function applyWindowBlur(theme: ThemePrefs) {
  const want: WindowBlur = windowAlpha(theme) < 1 ? (theme.windowBlur ?? "blur") : "none";
  if (want === appliedWindowBlur) return;
  const first = appliedWindowBlur === null;
  appliedWindowBlur = want;
  if (first && want === "none") return;
  void import("@tauri-apps/api/window")
    .then(({ getCurrentWindow, Effect, EffectState }) => {
      const w = getCurrentWindow();
      // Acrylic and Mica are Windows-only; macOS takes its own vibrancy materials.
      // On macOS the blur does show (a window-only screenshot can't see it), but
      // Tauri 2.11's clearEffects does nothing there, so the backend clears it.
      const effect = IS_MAC
        ? want === "mica" ? Effect.WindowBackground : Effect.UnderWindowBackground
        : want === "mica" ? Effect.Mica : Effect.Acrylic;
      // Active: macOS otherwise greys the material out whenever the window loses focus.
      if (want === "none") return IS_MAC ? api.clearWindowEffects() : w.clearEffects();
      return w.setEffects({ effects: [effect], state: EffectState.Active });
    })
    .catch((e) => console.warn("window effect not applied", e));
}

const CUSTOM_CSS_ELEMENT_ID = "multizone-custom-css";

/**
 * Keep the user's stylesheet in one `<style>` element at the end of `<head>`.
 *
 * Last in the document is the point: the app's own rules and Tailwind's
 * utilities are already there, so an equally specific rule written here is the
 * one that applies, and the user does not have to discover `!important` to
 * change a colour. The element is created on first use and its text swapped
 * afterwards — replacing the node would make the browser re-resolve every style
 * in the app on each keystroke in the editor.
 */
function applyCustomCss(theme: ThemePrefs) {
  const css = theme.customCssEnabled ? (theme.customCss ?? "").slice(0, MAX_CUSTOM_CSS) : "";
  let el = document.getElementById(CUSTOM_CSS_ELEMENT_ID) as HTMLStyleElement | null;
  if (!css) {
    el?.remove();
    return;
  }
  if (!el) {
    el = document.createElement("style");
    el.id = CUSTOM_CSS_ELEMENT_ID;
    document.head.appendChild(el);
  } else if (el !== document.head.lastElementChild) {
    // A font link injected after it would otherwise sit downstream of the user's
    // rules; move it back to the end.
    document.head.appendChild(el);
  }
  if (el.textContent !== css) el.textContent = css;
}

/** Put a review in its chat's list, replacing the one with its id (0.24). */
function putReview(set: (fn: (s: AppStore) => Partial<AppStore>) => void, r: Review) {
  set((s) => {
    const cur = s.reviewsByChat[r.chatId] ?? [];
    const next = cur.some((x) => x.id === r.id) ? cur.map((x) => (x.id === r.id ? r : x)) : [r, ...cur];
    return { reviewsByChat: { ...s.reviewsByChat, [r.chatId]: next } };
  });
}

/** Reads one of the lists below, again until it comes: also a first read that lost to a backend still starting (the phone's own, on its first run). */
export const readList = createReads(() => connection() === "offline");

const resuming = new Set<string>();
/** Reads of the chat list, counted as they are asked, and the newest that came. */
let chatsAsked = 0, chatsRead = 0;

export interface UnsentSend { parts: InputPart[]; opts?: { zoneId?: string | null; model?: string | null; clientId?: string }; text: string; attachments?: PendingAttachment[]; at: number; filesGone?: boolean }

const unsentAtStart = readUnsent<UnsentSend>();
const outbox = createOutbox<UnsentSend>(
  (chatId, u) => api.sendMessage(chatId, u.parts, u.opts),
  (unsentByChat, id, held, gone) => {
    useApp.setState({ unsentByChat });
    keepUnsent(id, held, gone, keepable(useApp.getState().chats, id));
  },
  unsentAtStart,
);

/** Held longer ago than this, a message is sent only when asked: it may be out of date. */
export const HELD_TOO_LONG_MS = 24 * 3600_000;
/** The computer has it from the last try and hasn't decided, or the chat is busy with an answer: nothing is wrong with it. */
const NOT_YET = /still being taken in|still (working on|answering)/;
/** Sends held messages, oldest first, also in chats that aren't open. */
const heldSender = createSender(
  () => {
    const { chats, chatsLoaded, unsentByChat } = useApp.getState();
    if (!chatsLoaded) return []; // the list says which are this computer's
    const goes = (id: string, at: number) => Date.now() - at < HELD_TOO_LONG_MS && chats.some((c) => c.id === id) && !isLockedNow(chats, id, useChatLocks.getState().unlocked);
    return Object.entries(unsentByChat).filter(([id, held]) => goes(id, held[0].at)).sort(([, a], [, b]) => a[0].at - b[0].at).map(([id]) => id);
  },
  async (chatId) => {
    if (useApp.getState().unsentNow[chatId]?.sending) return false;
    const mark = (unsentSending: boolean, why = "") => useApp.setState((s) => ({ unsentNow: { ...s.unsentNow, [chatId]: { sending: unsentSending, why } } }));
    mark(true);
    try {
      const sent = await outbox.flush(chatId);
      mark(false);
      return sent;
    } catch (e) {
      const down = classifyUnreachable(e);
      mark(false, NOT_YET.test(String(e)) ? "Your computer isn't ready for it yet. This tries again in a moment." : down ? Object.values(unreachableText(down)).join(". ") : errorText(e));
      throw e;
    }
  },
  (e) => (NOT_YET.test(String(e)) ? "later" : !classifyUnreachable(e) ? "no" : connection() === "live" ? "later" : "down"),
);

/** How many times its laptop size what lies on a board is shown at: as big as the rest of the app, never smaller than itself. */
export const cardScale = () => Math.max(1, useApp.getState().uiPx / UI_PX);

const planUseSoon = whenSeen(() => useApp.getState().refreshPlanUsage());

/** For events, of which several come at once when an answer ends: one read between them. What the user does reads at once. */
export const refreshChatsSoon = coalesce(() => readList("chats", () => useApp.getState().refreshChats()));

export const useApp = create<AppStore>()(batchable((set, get) => ({
  providers: [],
  providersLoaded: false,
  chatsLoaded: false,
  zones: [],
  chatOnlyZones: [],
  chats: [],
  projects: [],
  generatedIcons: [],
  tags: [],
  skills: [],
  savedRuns: [],
  skillPacks: [],
  mcpServers: [],
  memories: [],
  tagsByChat: {},
  chatTagLinks: [],
  chatZonesByChat: {},

  // A file or Settings left in front still has a chat behind it.
  activeChatId: restoredChat(INITIAL_LAYOUT, readLastChat()),
  messagesByChat: {},
  streamingByChat: {},
  perspectiveStreamsByChat: {},
  turnByChat: {},
  perspectiveTurnByChat: {},
  regeneratingTitles: new Set(),
  pendingApprovalByChat: {},
  questionsByChat: {},
  retryByChat: {},
  queuedByChat: {},
  routingByChat: {},
  errorsByChat: {},
  spendLimitByChat: {},
  interruptedByChat: {},
  unsentByChat: unsentAtStart,
  unsentNow: {},
  holdUnsent: (chatId, item) => { outbox.hold(chatId, item); heldSender.soon(chatId); },
  flushUnsent: (chatId) => heldSender.one(chatId),
  dropUnsent: (chatId) => outbox.drop(chatId),
  limitResumeByChat: {},
  asksFirstByChat: {},
  planUsage: {},
  pendingImport: null,
  statsByMessage: {},
  checkpointsByChat: {},
  turnChangesByChat: {},
  reviewsByChat: {},
  async dismissReview(review) {
    putReview(set, { ...review, dismissed: true });
    putReview(set, await api.dismissReview(review.id));
  },
  rewindByChat: {},
  theme: DEFAULT_THEME,
  themeLoaded: false,
  appSettings: DEFAULT_APP_SETTINGS,
  appSettingsLoaded: false,
  uiPx: (typeof document !== "undefined" && parseFloat(document.documentElement.style.fontSize)) || 16, // what the boot script put back

  pendingByChat: {},

  voiceSessionId: null,
  voiceRecording: false,
  voiceError: null,
  voiceInputDevices: [],
  conversationChatId: null,

  settingsOpen: false,
  settingsTabFocus: false,
  zonesPanelOpen: false,
  zoneLibraryInitialEdit: null,
  settingsTab: "providers",
  connectTarget: null,
  zoneLibraryNonce: 0,
  replayChatId: null,
  shareChatId: null,
  defaultZoneId: null,
  shortcutsHelpOpen: false,
  helpOpen: false,
  helpTopic: null,
  // A phone starts with its drawers in (see setSidebarOpen).
  ...(phoneNow() ? { sidebarOpen: false, workspaceOpen: false } : panelFlags(INITIAL_LAYOUT)),
  workspaceFocus: null,
  tabLayout: INITIAL_LAYOUT,
  focusComposerNonce: 0,
  researchArmed: false,
  setResearchArmed: (on) => set({ researchArmed: on }),
  projectsPanelOpen: false,
  projectsPanelInitId: null,
  projectsPanelAsked: 0,
  newChatProjectId: null,
  newChatZoneId: null,
  newChatTimestamp: 0,
  homeScreenDraft: draftOf("home"),
  incomingFiles: [],

  dismissChatErrors(chatId) {
    set((s) => {
      if (!s.errorsByChat[chatId]) return {};
      const notes = (latestNotes.get(chatId) ?? []).filter((n) => s.errorsByChat[chatId].some((e) => e.message === n.text));
      if (notes.length)
        setUi("putAwayNotes", [...putAwayNotes().filter((k) => !k.startsWith(`${chatId} `)), ...notes.map((n) => n.key)].slice(-100));
      const errorsByChat = { ...s.errorsByChat };
      delete errorsByChat[chatId];
      return { errorsByChat };
    });
  },

  stageImport(pending) {
    set({ pendingImport: pending });
  },
  clearImport() {
    set({ pendingImport: null });
  },

  async refreshProviders() {
    const providers = await api.listProviders();
    knowProviders(providers);
    set({ providers, providersLoaded: true });
  },
  async refreshZones() {
    const every = await api.listZones(true);
    const zones = every.filter((z) => !z.chatId);
    // A deleted zone leaves the chats it answered beside, or the picker goes on counting it.
    const there = new Set(every.map((z) => z.id));
    set((s) => ({
      zones,
      chatOnlyZones: every.filter((z) => z.chatId),
      chatZonesByChat: Object.fromEntries(Object.entries(s.chatZonesByChat).map(([id, zs]) => [id, zs.every((z) => there.has(z.zoneId)) ? zs : zs.filter((z) => there.has(z.zoneId))])),
    }));
    // And the chats it answered: they go on with no zone, where the old id would keep their message box off.
    if (get().chats.some((c) => c.zoneId && !there.has(c.zoneId))) await get().refreshChats();

    // One-time cleanup: the retired `web_search` tool kept its provider and key
    // in each zone's `tool_config`. Nothing reads that block any more (the tool
    // is gone; `smart_search` is keyless), so strip it rather than leave an API
    // key sitting in a config the user can no longer see or edit.
    const zonesWithWs = zones.filter((z) => {
      try { return JSON.parse(z.toolConfig)?.web_search != null; } catch { return false; }
    });
    if (zonesWithWs.length === 0) return;

    for (const z of zonesWithWs) {
      try {
        const tc = JSON.parse(z.toolConfig) as Record<string, unknown>;
        delete tc.web_search;
        await api.upsertZone({ ...z, toolConfig: JSON.stringify(tc) }, z.updatedAt); // changed since: the next start does it
      } catch { /* skip */ }
    }

    // Reload after cleanup so the store reflects cleaned zones.
    set({ zones: await api.listZones() });
  },
  async refreshChats() {
    const mine = ++chatsAsked, read = await api.listChats();
    if (mine < chatsRead) return; // one asked later is here already: by this one a chat made since would be deleted, and what was typed in it
    chatsRead = mine;
    const chats = reuseRows(get().chats, read);
    const ids = new Set(chats.map((c) => c.id));
    const first = !get().chatsLoaded;
    // A deleted chat's cached state goes with it, messages included.
    const deleted = new Set(get().chats.map((c) => c.id).filter((id) => !ids.has(id)));
    const locked = new Set([...deleted].filter((id) => lockRoot(get().chats, id)));
    if (chats !== get().chats || !get().chatsLoaded) set({ chats, chatsLoaded: true, ...pruneChatMaps(get(), deleted) });
    rememberLocked(chats);
    forgetAnswers((id) => !keepable(chats, id));
    // With Undo on offer, what was typed there stays until the time is over; never a locked chat's.
    const gone = new Set([...deleted].filter((id) => !undoOffered(id) || locked.has(id)));
    gone.forEach((id) => outbox.drop(id)); // a held message for a deleted chat has nowhere to go
    outbox.again(); // one for a chat locked since goes from the device, and one held before the list was here is kept
    if (first) void heldSender.run();
    dropStaged((box) => gone.has(box) || gone.has(box.split(":")[1]));
    pruneDrafts((id) => gone.has(id) || !!lockRoot(chats, id), (id) => gone.has(id) || isLockedNow(chats, id, useChatLocks.getState().unlocked)); // not every chat this list lacks: another computer's are not here either
    if (first) onceOver((ids) => {
      const over = new Set([...ids].filter((id) => !get().chats.some((c) => c.id === id)));
      over.forEach((id) => outbox.drop(id));
      dropStaged((box) => over.has(box) || over.has(box.split(":")[1]));
      pruneDrafts((id) => over.has(id));
    });
    // Nor are the side panes about it any longer: with a board in front they stood empty, without a word.
    if (deleted.has(get().activeChatId ?? "")) set({ activeChatId: null });
    // And so does its tab, wherever it was.
    // A chat's plan tab and its saved command output too.
    get().updateTabLayout((l) => closeWhere(l, (t) => { const c = chatOf(t) ?? planOf(t) ?? keptOutputOf(t); return c !== null && !ids.has(c); }));
  },
  pendingJump: null,
  async jumpToMessage(chatId, messageId) {
    // Order matters: the flag is set before the switch so a thread that is
    // already mounted for this chat sees it on the same render that the
    // messages arrive, rather than a frame later.
    set({ pendingJump: { chatId, messageId } });
    await get().setActiveChat(chatId, get().appSettings.searchJumpOpens === "click" ? undefined : "tab");
  },
  clearPendingJump() {
    set({ pendingJump: null });
  },
  async setActiveChat(id, where = get().appSettings.chatClickOpens === "replace" ? "here" : "tab") {
    if (id && get().chatsLoaded && !get().chats.some((c) => c.id === id)) { // new, or an old link: a goal's or a run's chat deleted since
      const from = get().activeChatId, read = await get().refreshChats().then(() => true, () => false);
      if (get().activeChatId !== from) return; // on to another while it was looked for
      if (read && !get().chats.some((c) => c.id === id)) return reportError("Couldn't open it")("This chat was deleted.");
    }
    const timed = !id ? "Open the new-chat screen" : get().messagesByChat[id] ? "Open a chat again" : "Open a chat";
    speed.begin(timed);
    batchUpdates(() => {
      get().updateTabLayout((l) => navigate(l, id ? chatTab(id) : HOME_TAB, where));
      set({ activeChatId: id });
    });
    if (!id || get().messagesByChat[id]) speed.finish(timed);
    if (id) {
      // A chat already read is shown first: asking for it again, and taking the answers in, was part of every switch.
      if (get().messagesByChat[id]) {
        await new Promise<void>((r) => void afterPaint(r));
        // On to another already, and this one is in no pane: coming back reads it. One still on screen beside it is read now.
        if (get().activeChatId !== id && !isShowing(get().tabLayout, chatTab(id))) return;
      }
      // Always refresh from the DB on entry so the view reflects persisted
      // state (e.g. primary + perspective answers) even if the in-memory cache
      // drifted while streaming in the background. Skip the reload only while a
      // stream is actively writing into this chat, so we don't clobber the
      // in-flight turn that hasn't been saved yet.
      const streamingHere =
        !!get().streamingByChat[id] ||
        Object.keys(get().perspectiveStreamsByChat[id] ?? {}).length > 0;
      if (!streamingHere || !isRead(id)) await get().loadMessages(id);
      speed.finish(timed);
      readLately = [id, ...readLately.filter((c) => c !== id)].slice(0, KEEP_READ);
      forgetClosed();
      // Behind its unlock screen these would be refused; the panel reads them once it is open.
      if (isLockedNow(get().chats, id, useChatLocks.getState().unlocked)) return;
      if (!get().tagsByChat[id]) await get().loadChatTags(id);
      await get().loadChatZones(id);
    }
  },
  async branchFromMessage(
    chatId,
    messageId,
    solo = false,
    zoneId = null,
    restoreFiles = false,
    scope = "visible",
    standalone = false,
  ) {
    // Rewind first, on the source chat: the checkpoints belong to it, and a
    // branch that failed to be created should not leave a half-restored tree.
    const reports = restoreFiles ? await api.restoreToMessage(chatId, messageId) : [];
    const branch = await api.branchChat(chatId, messageId, solo, zoneId, scope, standalone);
    await get().refreshChats();
    await get().setActiveChat(branch.id);
    // The source chat's revert offers have changed shape — a rewound turn now
    // reads as restored — so its list is no longer what the UI is holding.
    if (restoreFiles) get().loadCheckpoints(chatId).catch(console.error);
    return reports;
  },
  async editMessage(chatId, messageId, text) {
    await api.updateMessage(chatId, messageId, text);
    // A failed answer's card was for the old words.
    set((s) => (s.errorsByChat[chatId]?.some((e) => e.fromLog) ? { errorsByChat: { ...s.errorsByChat, [chatId]: s.errorsByChat[chatId].filter((e) => !e.fromLog) } } : {}));
    await get().loadMessages(chatId);
    get().refreshChats().catch(console.error);
  },
  loadMessages(chatId) {
    const read = (async () => {
      // A locked chat's pane is its unlock screen, and Rust would refuse the read
      // anyway; skipping it keeps opening one from throwing (0.20).
      if (isLockedNow(get().chats, chatId, useChatLocks.getState().unlocked)) return;
      const before = new Set(get().messagesByChat[chatId]?.map((m) => m.id));
      const read = await api.getMessages(chatId);
      if (isLockedNow(get().chats, chatId, useChatLocks.getState().unlocked)) return; // locked while it was read
      gathered.delete(chatId);
      // Saved while this was read: not in it yet.
      const ids = new Set(read.map((m) => m.id)), late = (get().messagesByChat[chatId] ?? []).filter((m) => !before.has(m.id) && !ids.has(m.id));
      const messages = reuseRows(get().messagesByChat[chatId], late.length ? [...read, ...late] : read);
      if (messages !== get().messagesByChat[chatId]) set((s) => ({ messagesByChat: { ...s.messagesByChat, [chatId]: messages } }));
      rescueEdits(chatId, (id) => messages.some((m) => m.id === id)); // one let go of and read again had nothing to compare with
      void get().loadPending(chatId);
      // Opening a chat is also when its revertible turns are read.
      get().loadCheckpoints(chatId).catch(console.error);
      void get().refreshTurnState(chatId);
    })();
    const over = () => { if (reading.get(chatId) === read) reading.delete(chatId); };
    reading.set(chatId, read);
    read.then(over, over);
    return read;
  },

  /** The backend's queue is the truth: held chips survive a restart and show in every window. */
  async loadPending(chatId) {
    const list = await api.listPendingMessages(chatId).catch(() => null);
    if (!list || (!list.length && !get().pendingByChat[chatId])) return;
    set((s) => {
      const next = { ...s.pendingByChat };
      if (list.length === 0) delete next[chatId];
      else next[chatId] = list.map((p) => ({ id: p.id, text: p.text, mode: p.mode, held: p.held || undefined, zoneId: p.zoneId, model: p.model }));
      return { pendingByChat: next };
    });
  },

  async loadCheckpoints(chatId) {
    const [checkpoints, rewind, turnChanges, reviews] = await Promise.all([
      api.listCheckpoints(chatId),
      api.rewindStatus(chatId),
      api.listTurnChanges(chatId).catch(() => [] as TurnChangeSet[]),
      api.listReviews(chatId).catch(() => [] as Review[]),
    ]);
    set((s) => ({
      checkpointsByChat: putIfNew(s.checkpointsByChat, chatId, checkpoints),
      turnChangesByChat: putIfNew(s.turnChangesByChat, chatId, turnChanges),
      reviewsByChat: putIfNew(s.reviewsByChat, chatId, reviews),
      rewindByChat: putIfNew(s.rewindByChat, chatId, rewind),
    }));
  },

  async rewindToMessage(chatId, messageId, force) {
    const report = await api.rewindToMessage(chatId, messageId, force);
    // Re-read rather than patch: the rewind changed what is on disk, which is
    // what decides whether the remaining turns still read as revertible.
    await get().loadCheckpoints(chatId);
    return report;
  },

  async rewindForward(chatId, force) {
    const report = await api.rewindForward(chatId, force);
    await get().loadCheckpoints(chatId);
    return report;
  },

  async revertCheckpoint(chatId, checkpointId, paths, force) {
    const report = await api.restoreCheckpoint(checkpointId, paths, force);
    // Re-read rather than patch: a restore changes what is on disk, which is
    // what decides whether the remaining paths still read as revertible.
    await get().loadCheckpoints(chatId);
    return report;
  },
  async stopChat(chatId) {
    backToComposer(chatId);
    // Settle the turn locally first, the same way a `cancelled` event would.
    // A server still prefilling, or one that never answers, used to hold the
    // stop button — and the composer — until it did; whatever the backend
    // saves on its way out still lands in the thread when it gets there, and
    // anything sent meanwhile is queued behind it rather than lost.
    const s = get(), at = Date.now();
    const lanes = Object.entries(s.perspectiveStreamsByChat[chatId] ?? {});
    for (const [zoneId] of lanes) s.applyStreamEvent(chatId, { type: "cancelled" }, zoneId);
    s.applyStreamEvent(chatId, { type: "cancelled" });
    for (const [zoneId, live] of lanes) stopping[laneKey(chatId, zoneId)] = { at, stats: statsFromTurn(s.perspectiveTurnByChat[chatId]?.[zoneId], live, at) };
    const live = s.streamingByChat[chatId];
    if (live) stopping[laneKey(chatId)] = { at, stats: statsFromTurn(s.turnByChat[chatId], live, at) };
    set((st) => {
      const retryByChat = { ...st.retryByChat };
      delete retryByChat[chatId];
      const queuedByChat = { ...st.queuedByChat };
      delete queuedByChat[chatId];
      return { retryByChat, queuedByChat, routingByChat: { ...st.routingByChat, [chatId]: null } };
    });
    try {
      await api.cancelStream(chatId);
    } catch (e) {
      // Not stopped, so what it goes on writing is shown again.
      for (const k of Object.keys(stopping)) if (k.startsWith(`${chatId}|`)) delete stopping[k];
      throw e;
    }
  },

  applyStreamEvent(chatId, event, perspectiveZoneId) {
    if (event.type === "done" || event.type === "cancelled" || event.type === "error") answerEnded();
    // A failed turn may be resumable (a provider outage): ask once it has
    // been recorded, which is before this event is sent.
    if (event.type === "error" && !perspectiveZoneId) void get().refreshTurnState(chatId);
    // A sub-agent's marks (failed, stopped) come with the chat list.
    if ((event.type === "done" || event.type === "error" || event.type === "cancelled") && get().chats.some((c) => c.id === chatId && c.initiatedByZoneId)) refreshChatsSoon();
    // A new turn replaces the last one's Resume/Continue card (0.23.3).
    if (event.type === "assistant_start" && !perspectiveZoneId && get().interruptedByChat[chatId]) {
      set((s) => {
        const interruptedByChat = { ...s.interruptedByChat };
        delete interruptedByChat[chatId];
        return { interruptedByChat };
      });
    }
    // Every Claude Code turn reports the plan's use (0.23.0).
    if ((event.type === "done" || event.type === "error") && !perspectiveZoneId) planUseSoon();
    // Tell the user when a run is blocked on *them* (0.14.3, 0.18.1): it needs
    // an answer, or it has ended. Done before the reducers and outside them,
    // because a notification is a side effect and the reducers must stay pure.
    {
      const s = get();
      const chat = s.chats.find((c) => c.id === chatId);
      const where = isolated(chat?.title || "a chat");
      // Without previews a notice says what happened, not where or what the
      // answer was (0.18.3).
      const { notifyPreview: preview, notifyFlashTaskbar: flash } = s.appSettings;
      const say = (title: string, body: string) => void notifyWaiting(title, preview && !lockRoot(s.chats, chatId) ? body : "", flash, chatId); // a locked chat shows a name at most
      if (s.appSettings.notifyWhenWaiting) {
        if (event.type === "tool_approval_required") {
          say("Waiting for your approval", `${askTitle(event.name, event.arguments, get().mcpServers)}, in ${where}`);
        } else if (event.type === "question_asked" || (event.type === "tool_call_result" && event.name === "ask_user" && event.result.includes("waiting_for_user"))) {
          say("A question for you", where);
        } else if (event.type === "tool_call_result" && event.name === "exit_plan_mode") {
          say("A plan to review", where);
        }
      }
      if (event.type === "compete") {
        const c = competeNotice(event.run);
        if (c && (c.kind === "waiting" ? s.appSettings.notifyWhenWaiting : s.appSettings.notifyWhenFinished)) say(c.title, c.body);
      }
      // Only the run the user started: a sub-agent finishing is a step of
      // someone else's turn, and a perspective ends alongside its primary.
      // A Stop never gets here as `done` — `stopChat` settles it as `cancelled`.
      if (s.appSettings.notifyWhenFinished && !perspectiveZoneId && !chat?.initiatedByZoneId) {
        const ended = finishedNotice(chatId, event, s.messagesByChat[chatId] ?? []);
        if (ended) say(preview ? `${ended.title} · ${where}` : ended.title, ended.body);
      }
    }
    // A file the model presents opens as a tab (0.17.9) — but only for the
    // chat on screen: a sub-agent presenting a report in another tab should
    // not swap the file the user is reading. A file shown as a `window` is
    // the exception (0.21.0): the model is saying it needs the user now, so it
    // floats over whatever is on screen, from any chat.
    if (event.type === "tool_call_result" && event.name === "present_file") {
      try {
        const parsed = JSON.parse(event.result) as { ok?: boolean; path?: string; show?: string };
        if (parsed.ok && typeof parsed.path === "string") {
          const path = parsed.path;
          if (parsed.show === "window") get().updateTabLayout((l) => floatTab(l, path));
          else if (chatId !== get().activeChatId) { /* not on screen */ }
          else if (parsed.show === "beside") get().updateTabLayout((l) => navigate(l, path, "right"));
          else get().openWorkspaceFile(path);
        }
      } catch {
        /* an error result is not a file */
      }
    }
    // The model switched itself into plan mode: the composer chip and the Plan
    // panel's switch follow now, not at the next chat-list refresh.
    if (event.type === "tool_call_result" && event.name === "enter_plan_mode" && event.result.includes('"planMode":true')) {
      set((s) => ({ chats: s.chats.map((c) => (c.id === chatId ? { ...c, planMode: true } : c)) }));
    }

    // The list was read as the question was sent: the answer's end moves the chat on, as the computer has it. Without it the
    // chat kept the older time and place here, and after a reload its card on a board called a read answer new.
    if (event.type === "assistant_saved" && !hasToolCalls(event.message)) {
      const at = event.message.createdAt;
      if (get().chats.some((c) => c.id === chatId && c.updatedAt < at)) set((s) => ({ chats: s.chats.map((c) => (c.id === chatId ? { ...c, updatedAt: at } : c)) }));
    }

    // The retry countdown is a chat-level condition, not a participant's, so it
    // is handled ahead of the primary/perspective split — and cleared by the
    // next event of any kind. A retry that succeeded goes on to emit tokens and
    // one that gave up emits an error; neither needs to say so twice.
    if (event.type === "queued") {
      set((s) => {
        const queuedByChat = { ...s.queuedByChat };
        if (event.provider) queuedByChat[chatId] = event.provider;
        else delete queuedByChat[chatId];
        return { queuedByChat };
      });
      return;
    }
    if (event.type === "retrying") {
      set((s) => ({
        retryByChat: {
          ...s.retryByChat,
          [chatId]: { attempt: event.attempt, max: event.max, secondsLeft: event.secondsLeft },
        },
      }));
      return;
    }
    if (get().retryByChat[chatId]) {
      set((s) => {
        const retryByChat = { ...s.retryByChat };
        delete retryByChat[chatId];
        return { retryByChat };
      });
    }

    // Either lane's: the messages are kept in one list.
    if (event.type === "answer_removed") {
      set((s) => {
        const had = s.messagesByChat[chatId];
        return had ? { messagesByChat: { ...s.messagesByChat, [chatId]: had.filter((m) => !event.ids.includes(m.id)) } } : {};
      });
      return;
    }

    // The last words of an answer stopped here are in the one that is saved: on their own they began it anew, clock and all.
    const lane = laneKey(chatId, perspectiveZoneId), stopped = stopping[lane];
    if (stopped) {
      if (joinsStep(event.type) && Date.now() - stopped.at < 5000) return;
      if (event.type === "assistant_saved") set((s) => { const statsByMessage = { ...s.statsByMessage }; keepStats(statsByMessage, event.message.id, stopped.stats); return { statsByMessage }; });
      else if (event.type !== "tool_message_saved") delete stopping[lane];
    }

    // Route perspective events to the separate perspective streams map. A
    // perspective runs the same agentic loop as the primary, so it emits the
    // full set of token/tool/approval events — handled here mirroring the
    // primary branch but scoped to this zone's stream.
    if (perspectiveZoneId) {
      set((s) => {
        const now = Date.now();
        const chatPersp = { ...(s.perspectiveStreamsByChat[chatId] ?? {}) };
        const perspectiveStreamsByChat = { ...s.perspectiveStreamsByChat };
        const chatTurns = { ...(s.perspectiveTurnByChat[chatId] ?? {}) };
        const perspectiveTurnByChat = { ...s.perspectiveTurnByChat };
        const messagesByChat = { ...s.messagesByChat };
        const statsByMessage = { ...s.statsByMessage };
        const pendingApprovalByChat = { ...s.pendingApprovalByChat };
        const questionsByChat = { ...s.questionsByChat };
        const errorsByChat = { ...s.errorsByChat };
        const spendLimitByChat = { ...s.spendLimitByChat };
        const msgs = messagesByChat[chatId] ?? [];
        const current = chatPersp[perspectiveZoneId] ?? (joinsStep(event.type) ? joinedStreaming(chatId) : undefined);
        // Only this zone goes on after a raised limit: no event of the chat's own takes the card away in other windows.
        if (event.type === "assistant_start" && !s.turnByChat[chatId] && !Object.keys(chatTurns).length) delete spendLimitByChat[chatId];

        // A perspective never sees `user_message_saved` (that's the primary's
        // event), so its turn opens at the first event of its stream and is
        // cleared when the stream ends.
        const terminal =
          event.type === "done" || event.type === "cancelled" || event.type === "error";
        if (!chatTurns[perspectiveZoneId] && !terminal) {
          chatTurns[perspectiveZoneId] = freshTurn(now);
        }
        // Totals span the whole turn, so they're folded in before the
        // per-iteration switch and survive `assistant_saved` clearing the
        // stream — a perspective's timer and token count must not restart on
        // every step of its agentic loop.
        {
          const next = applyTurnEvent(chatTurns[perspectiveZoneId], event, now);
          if (next) chatTurns[perspectiveZoneId] = next;
        }

        switch (event.type) {
          case "assistant_start":
            chatPersp[perspectiveZoneId] = freshStreaming(event.messageId);
            break;
          case "token":
            if (current) {
              chatPersp[perspectiveZoneId] = { ...withPiece(current, "content", event.delta, event.at), phase: "answering", firstTokenAt: current.firstTokenAt ?? now };
            }
            break;
          case "thinking_token":
            if (current) {
              chatPersp[perspectiveZoneId] = { ...withPiece(current, "reasoning", event.delta, event.at), phase: "thinking", firstTokenAt: current.firstTokenAt ?? now };
            }
            break;
          case "tool_call_start":
            if (current) {
              chatPersp[perspectiveZoneId] = {
                ...current,
                phase: "tool_calling",
                pendingTools: upsertToolStart(current.pendingTools, event.index, event.name),
              };
            }
            break;
          case "tool_call_args_delta":
            if (current) {
              chatPersp[perspectiveZoneId] = {
                ...current,
                phase: "tool_calling",
                pendingTools: appendToolArgs(current.pendingTools, event.index, event.delta),
              };
            }
            break;
          case "question_asked":
            questionsByChat[chatId] = [...(questionsByChat[chatId] ?? []).filter((q) => q.id !== event.id), { id: event.id, chatId, zoneId: perspectiveZoneId, questions: event.questions, requestedAt: Date.now() }];
            break;
          case "tool_approval_required":
            pendingApprovalByChat[chatId] = [
              ...dropApproval(pendingApprovalByChat[chatId], perspectiveZoneId),
              { index: event.index, name: event.name, arguments: event.arguments, diff: event.diff, zoneId: perspectiveZoneId, requestedAt: event.requestedAt },
            ];
            break;
          case "tool_call_executing":
            if (current) {
              chatPersp[perspectiveZoneId] = { ...current, phase: "tool_running", runningTool: event.name, runningTools: [...(current.runningTools ?? []), event.name] };
            }
            pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], perspectiveZoneId);
            break;
          case "tool_call_result":
            if (current) {
              chatPersp[perspectiveZoneId] = toolAnswered(current, event.name);
            }
            pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], perspectiveZoneId);
            if (event.name === "ask_user") dropQuestion(questionsByChat, chatId, perspectiveZoneId);
            break;
          case "tool_call_ready":
            if (current) chatPersp[perspectiveZoneId] = { ...current, readyCalls: [...(current.readyCalls ?? []), event.id] };
            break;
          case "tool_message_saved":
            addMessage(messagesByChat, chatId, event.message);
            break;
          case "assistant_saved":
            addMessage(messagesByChat, chatId, event.message);
            // Record generation stats for this perspective response so its block
            // shows the same timing/token readout as the primary answer — read
            // off this zone's turn aggregate, not the last loop iteration.
            if (current) {
              keepStats(statsByMessage, event.message.id, statsFromTurn(
                chatTurns[perspectiveZoneId],
                current,
                now,
              ));
            }
            // Same rule as the primary: a step that called tools keeps the
            // perspective live until its tools have answered.
            if (current && hasToolCalls(event.message)) {
              chatPersp[perspectiveZoneId] = {
                ...freshStreaming(current.messageId),
                phase: "tool_running",
                startedAt: current.startedAt,
                firstTokenAt: current.firstTokenAt,
              };
            } else {
              delete chatPersp[perspectiveZoneId];
            }
            break;
          case "error":
            // Record before tearing down: this zone produced no message, so the
            // error text is the only thing left to show for its half of the turn.
            errorsByChat[chatId] = [
              ...(errorsByChat[chatId] ?? []).filter((e) => e.zoneId !== perspectiveZoneId),
              { message: event.message, at: now, zoneId: perspectiveZoneId },
            ];
            delete chatPersp[perspectiveZoneId];
            delete chatTurns[perspectiveZoneId];
            pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], perspectiveZoneId);
            dropQuestion(questionsByChat, chatId, perspectiveZoneId);
            break;
          case "runaway":
            // Named, because in a Multizone run one lane looping while the
            // others work is exactly the case where "which zone?" is the
            // question. The lane stays alive to write its wrap-up.
            errorsByChat[chatId] = [
              ...(errorsByChat[chatId] ?? []),
              { message: event.label, at: now, zoneId: perspectiveZoneId, kind: "runaway" },
            ];
            break;
          case "spend_limit":
            // The limit is the session's, so whichever lane reaches it first
            // stops the whole thing — the notice belongs to the chat, not to
            // this zone's column, and every other lane is about to stop too.
            spendLimitByChat[chatId] = {
              spent: event.spent,
              cap: event.cap,
              midTurn: event.midTurn,
              at: now,
            };
            break;
          case "done":
          case "cancelled":
            delete chatPersp[perspectiveZoneId];
            delete chatTurns[perspectiveZoneId];
            pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], perspectiveZoneId);
            dropQuestion(questionsByChat, chatId, perspectiveZoneId);
            break;
        }

        perspectiveStreamsByChat[chatId] = chatPersp;
        perspectiveTurnByChat[chatId] = chatTurns;
        return keepUnchangedMaps(s, {
          perspectiveStreamsByChat,
          perspectiveTurnByChat,
          messagesByChat,
          statsByMessage,
          pendingApprovalByChat,
          questionsByChat,
          errorsByChat,
          spendLimitByChat,
        });
      });
      catchUp(chatId, get().perspectiveStreamsByChat[chatId]?.[perspectiveZoneId]);
      if (event.type === "assistant_start" && get().perspectiveTurnByChat[chatId]?.[perspectiveZoneId]?.seeded) void get().refreshTurnState(chatId);
      return;
    }

    set((s) => {
      const now = Date.now();
      const msgs = s.messagesByChat[chatId] ?? [];
      const streaming = { ...s.streamingByChat };
      const messagesByChat = { ...s.messagesByChat };
      const statsByMessage = { ...s.statsByMessage };
      const turnByChat = { ...s.turnByChat };
      const perspectiveTurnByChat = { ...s.perspectiveTurnByChat };
      const pendingApprovalByChat = { ...s.pendingApprovalByChat };
      const questionsByChat = { ...s.questionsByChat };
      const routingByChat = { ...s.routingByChat };
      const errorsByChat = { ...s.errorsByChat };
      const pendingByChat = { ...s.pendingByChat };
      const spendLimitByChat = { ...s.spendLimitByChat };
      const current = streaming[chatId] ?? (joinsStep(event.type) ? joinedStreaming(chatId) : undefined);

      // A new turn (started here or in another window) ends what the last one stopped on.
      // The chat's own failure card too: another window or device may have carried it on.
      if (!turnByChat[chatId] && (event.type === "user_message_saved" || event.type === "assistant_start")) {
        delete spendLimitByChat[chatId];
        const over = (e: ChatError) => e.fromLog || (!e.zoneId && !e.kind);
        if (errorsByChat[chatId]?.some(over)) errorsByChat[chatId] = errorsByChat[chatId].filter((e) => !over(e));
      }

      /** Drop queued-message chips the backend says are no longer pending. */
      const dropPending = (ids: string[]) => {
        const rest = (pendingByChat[chatId] ?? []).filter((p) => !ids.includes(p.id));
        if (rest.length === 0) delete pendingByChat[chatId];
        else pendingByChat[chatId] = rest;
      };

      // Turn totals span every iteration of the agentic loop — same reducer the
      // perspective branch uses, so the two can't drift apart.
      // A word of a turn this window didn't see begin is counted from here (`withTimings` puts the earlier ones in).
      if (!turnByChat[chatId] && (event.type === "token" || event.type === "thinking_token")) turnByChat[chatId] = freshTurn(now);
      {
        const next = applyTurnEvent(turnByChat[chatId], event, now);
        if (next) turnByChat[chatId] = next;
      }

      switch (event.type) {
        case "routing_started":
          routingByChat[chatId] = { status: "routing" };
          break;

        case "routing_done":
          routingByChat[chatId] = { status: "done", zoneId: event.zoneId, zoneName: event.zoneName };
          break;

        case "user_message_saved":
          addMessage(messagesByChat, chatId, event.message);
          // Clear any previous routing indicator — new turn is starting.
          routingByChat[chatId] = null;
          // The user just kicked off a new turn — reset turn-level totals so
          // the live banner starts at zero, not from the previous turn. The
          // perspective zones' totals go with it: they're cleared when each
          // stream ends, but a stream that died without a final event would
          // otherwise carry its numbers into this turn.
          turnByChat[chatId] = freshTurn(now);
          delete perspectiveTurnByChat[chatId];
          // Last turn's failures belong to last turn.
          delete errorsByChat[chatId];
          break;

        case "assistant_start":
          streaming[chatId] = { ...freshStreaming(event.messageId), draft: event.draft === true };
          // Fall-back: if a regenerate flow kicked off without a preceding
          // user_message_saved event, seed the turn aggregate here so the
          // banner still has something to display.
          if (!turnByChat[chatId]) turnByChat[chatId] = freshTurn(now);
          break;

        case "token":
          if (current) {
            streaming[chatId] = { ...withPiece(current, "content", event.delta, event.at), phase: "answering", firstTokenAt: current.firstTokenAt ?? now };
          }
          break;

        case "thinking_token":
          if (current) {
            streaming[chatId] = { ...withPiece(current, "reasoning", event.delta, event.at), phase: "thinking", firstTokenAt: current.firstTokenAt ?? now };
          }
          break;

        case "tool_call_start":
          if (current) {
            streaming[chatId] = {
              ...current,
              phase: "tool_calling",
              pendingTools: upsertToolStart(current.pendingTools, event.index, event.name),
            };
          }
          break;

        case "tool_call_args_delta":
          if (current) {
            streaming[chatId] = {
              ...current,
              phase: "tool_calling",
              pendingTools: appendToolArgs(current.pendingTools, event.index, event.delta),
            };
          }
          break;

        case "question_asked":
          questionsByChat[chatId] = [...(questionsByChat[chatId] ?? []).filter((q) => q.id !== event.id), { id: event.id, chatId, questions: event.questions, requestedAt: now }];
          break;

        case "tool_approval_required":
          pendingApprovalByChat[chatId] = [
            ...dropApproval(pendingApprovalByChat[chatId], undefined),
            { index: event.index, name: event.name, arguments: event.arguments, diff: event.diff, requestedAt: event.requestedAt },
          ];
          break;

        case "tool_call_executing":
          if (current) {
            streaming[chatId] = {
              ...current,
              phase: "tool_running",
              runningTool: event.name,
              runningTools: [...(current.runningTools ?? []), event.name],
            };
          }
          // Clear the primary's approval banner — the tool is now executing.
          pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], undefined);
          break;

        case "tool_call_result":
          if (current) {
            streaming[chatId] = toolAnswered(current, event.name);
          }
          // Also clear any lingering approval state (e.g. denied tool).
          pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], undefined);
          if (event.name === "ask_user") dropQuestion(questionsByChat, chatId);
          break;

        case "tool_call_ready":
          if (current) streaming[chatId] = { ...current, readyCalls: [...(current.readyCalls ?? []), event.id] };
          break;

        case "tool_message_saved":
          addMessage(messagesByChat, chatId, event.message);
          break;

        // A message the user queued mid-turn reached the model. It joins the
        // thread like any other user message, but deliberately does *not* reset
        // the turn aggregate the way `user_message_saved` does — the turn it
        // landed in is still the one being timed.
        case "steer_delivered":
          addMessage(messagesByChat, chatId, event.message);
          dropPending([event.id]);
          break;

        case "pending_cleared":
          dropPending(event.ids);
          break;

        case "assistant_saved":
          addMessage(messagesByChat, chatId, event.message);
          // Stats come from the turn aggregate (which spans every iteration of
          // the agentic loop), not just this last assistant message —
          // otherwise a multi-step turn only counts the final step.
          if (current && turnByChat[chatId]) {
            keepStats(statsByMessage, event.message.id, statsFromTurn(turnByChat[chatId], current, now));
          }
          // An assistant message that asked for tools is a step, not the end
          // of the turn: the tools run next, and the transcript is not in a
          // state a new message can follow (the call has no result yet). Keep
          // the chat busy — with the live buffers emptied, since the saved
          // message now renders them — so the composer stays in queue mode
          // until `done`. Only a tool-free answer releases it here.
          if (current && hasToolCalls(event.message)) {
            streaming[chatId] = {
              ...freshStreaming(current.messageId),
              phase: "tool_running",
              startedAt: current.startedAt,
              firstTokenAt: current.firstTokenAt,
            };
          } else {
            delete streaming[chatId];
          }
          break;

        // The backend held a send back because a turn was still running (see
        // `run_send_entry`). Show it as the queued chip it has become.
        case "pending_held": {
          const ids = event.items.map((i) => i.id);
          pendingByChat[chatId] = [
            ...(pendingByChat[chatId] ?? []).filter((p) => !ids.includes(p.id)),
            ...event.items.map((i) => ({ ...i, mode: "next" as const, held: true })),
          ];
          break;
        }

        case "pending_queued":
          // The window that queued it has its own chip already.
          if (!pendingByChat[chatId]?.some((p) => p.id === event.id))
            pendingByChat[chatId] = [...(pendingByChat[chatId] ?? []), { id: event.id, text: event.text, mode: event.mode ?? "next", zoneId: event.zoneId, model: event.model }];
          break;

        case "error":
          // The turn failed before an assistant message was ever saved, so
          // without this the whole exchange would render as empty space.
          errorsByChat[chatId] = [
            ...(errorsByChat[chatId] ?? []).filter((e) => e.zoneId !== undefined),
            { message: event.message, at: now },
          ];
          turnEndedAt[chatId] = now;
          delete streaming[chatId];
          delete turnByChat[chatId];
          routingByChat[chatId] = null;
          pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], undefined);
          dropQuestion(questionsByChat, chatId);
          break;

        case "runaway":
          // Deliberately does *not* tear the stream down: the backend gives the
          // model one more tool-free step to explain itself, and that answer is
          // the useful part. This only puts the reason on screen while the
          // repeated calls are still visible above it.
          errorsByChat[chatId] = [
            ...(errorsByChat[chatId] ?? []),
            { message: event.label, at: now, kind: "runaway" },
          ];
          break;

        case "notice":
          // An aside, not a failure: the turn goes on. A "Stopped:" line is also kept by the backend (`stopNote`), and one is enough.
          if (!errorsByChat[chatId]?.some((e) => e.kind === "notice" && e.message === event.text))
            errorsByChat[chatId] = [...(errorsByChat[chatId] ?? []), { message: event.text, at: now, kind: "notice", fromLog: event.text.startsWith("Stopped: ") }];
          break;

        case "spend_limit":
          // Not an error and not a completion — a decision waiting on the user.
          // Held per chat rather than pushed into `errorsByChat` because it has
          // actions attached and must not be dismissable into oblivion: the run
          // really is stopped until someone answers it.
          spendLimitByChat[chatId] = {
            spent: event.spent,
            cap: event.cap,
            midTurn: event.midTurn,
            at: now,
          };
          break;

        case "done":
        case "cancelled":
          turnEndedAt[chatId] = now;
          delete streaming[chatId];
          delete turnByChat[chatId];
          // Only clear the primary's approval; perspective zones may still be
          // mid-stream with their own pending approvals.
          pendingApprovalByChat[chatId] = dropApproval(pendingApprovalByChat[chatId], undefined);
          dropQuestion(questionsByChat, chatId);
          break;
      }
      return keepUnchangedMaps(s, {
        messagesByChat,
        streamingByChat: streaming,
        statsByMessage,
        turnByChat,
        perspectiveTurnByChat,
        pendingApprovalByChat,
        questionsByChat,
        routingByChat,
        errorsByChat,
        pendingByChat,
        spendLimitByChat,
      });
    });

    // A finished turn may have changed files. Re-read what is revertible
    // rather than inferring it: whether a path has diverged is a fact about
    // the disk, and the tool results alone don't say.
    // A chat nobody has read since the window opened is read when it is opened: an automation's answer asks nothing.
    if ((event.type === "done" || event.type === "files_changed") && (get().turnChangesByChat[chatId] || get().activeChatId === chatId || watchedChats().includes(chatId))) {
      get().loadCheckpoints(chatId).catch(console.error);
    }
    if (event.type === "review") putReview(set, event.review);

    // ── Auto-titling the chat's opening turn ──────────────────────────────
    //
    // Only the chat's very first turn: one user message, nothing answered yet.
    // A branched chat starts with history, so this correctly skips it.
    const isOpeningTurn = () => {
      const msgs = get().messagesByChat[chatId] ?? [];
      return (
        msgs.filter((m) => m.role === "user").length === 1 &&
        msgs.filter((m) => m.role === "assistant" && !m.zoneId).length === 0
      );
    };

    // A new message can begin or end asking first (Run once).
    if (event.type === "user_message_saved" && get().messagesByChat[chatId]) void get().refreshTurnState(chatId);

    // Deriving the title from the user's own text costs no provider call, so it
    // can land the moment the message is saved. Also when the opening turn fails: a chat with no answer gets no
    // generated name, and stayed "New Chat" (one that works later is named as ever).
    if (event.type === (get().appSettings.autoTitle ? "error" : "user_message_saved")) {
      const msgs = get().messagesByChat[chatId] ?? [];
      const firstUserMsg = msgs.find((m) => m.role === "user");
      if (isOpeningTurn() && firstUserMsg) {
        try {
          const parts = JSON.parse(firstUserMsg.content) as { type: string; text?: string }[];
          const text = parts
            .filter((p) => p.type === "text" && p.text)
            .map((p) => p.text!)
            .join(" ")
            .trim();
          // A chat opened with only a screenshot has no text here, and this
          // used to rename it to the empty string — a sidebar row with an icon
          // and nothing beside it. Name the attachment instead.
          const images = parts.filter(
            (p) => p.type === "image_url" || p.type === "hidden_image",
          ).length;
          const title = text
            ? text.length > 80
              ? cut(text, 77) + "…"
              : text
            : images === 1
              ? "Image"
              : images > 1
                ? `${images} Images`
                : "";
          // Never rename to nothing: leaving "New Chat" is worse than a good
          // title and better than a blank row.
          // Only over "New Chat": a name set before the first message (an
          // agent's, through the API) stays. The list shows what was stored.
          if (title) {
            api.renameChat(chatId, title, true).then(refreshChatsSoon).catch(console.error);
          }
        } catch { /* ignore parse errors */ }
      }
    }

    catchUp(chatId, get().streamingByChat[chatId]);
    if (event.type === "assistant_start" && get().turnByChat[chatId]?.seeded) void get().refreshTurnState(chatId);

    // The generated title is a second call to the same endpoint, so *when* it
    // goes out decides which request the provider serves first. It used to fire
    // on `user_message_saved` — which the backend emits before it has dispatched
    // the completion — so against a provider that serves one request at a time
    // (Ollama, LM Studio, llama.cpp) the title took the slot and the answer
    // queued behind it: a title appeared, then a wait for the reply actually
    // asked for.
    //
    // Waiting for the answer's first streamed content proves that request is
    // already being served. The title still goes out concurrently and usually
    // lands while the answer is still streaming — it just can no longer overtake
    // it.
    const generating =
      event.type === "token" ||
      event.type === "thinking_token" ||
      event.type === "tool_call_start";
    if (
      generating &&
      get().appSettings.autoTitle &&
      !autoTitledChats.has(chatId) &&
      !get().regeneratingTitles.has(chatId) &&
      isOpeningTurn()
    ) {
      // Claim it before awaiting: every token of the opening turn passes through
      // here, and `regeneratingTitles` isn't set until the call starts.
      autoTitledChats.add(chatId);
      get().regenerateTitle(chatId).catch((e) => {
        autoTitledChats.delete(chatId);
        console.error(e);
      });
    }
  },
  setChatTitle(chatId, title) {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, title } : c)),
    }));
  },
  async setChatZone(chatId, zoneId) {
    await api.setChatZone(chatId, zoneId);
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, zoneId, smartRouting: false } : c,
      ),
    }));
    // A perspective made primary stops being a perspective.
    await get().loadChatZones(chatId);
  },
  pendingPlanByChat: {},
  planTreeByChat: {},
  async loadPlanTree(chatId) {
    try {
      const plans = await api.planTree(chatId);
      set((s) => ({ planTreeByChat: putIfNew(s.planTreeByChat, chatId, plans) }));
    } catch (e) {
      console.warn("failed to load the plan tree", e);
    }
  },
  async setPlanSteps(chatId, planId, steps) {
    await editPlan(chatId, planId, () => steps, () => api.updatePlanSteps(planId, steps));
  },
  async skipPlanStep(chatId, planId, stepId, skip) {
    const status = skip ? "skipped" : "pending";
    const change = (steps: PlanStep[]) => steps.map((p) => (p.id === stepId ? { ...p, status } as PlanStep : p));
    await editPlan(chatId, planId, change, () => api.skipPlanStep(planId, stepId, skip));
  },
  async requestPlanStop(chatId, planId) {
    await api.requestPlanStop(planId);
    set((s) => ({
      planTreeByChat: {
        ...s.planTreeByChat,
        [chatId]: (s.planTreeByChat[chatId] ?? []).map((p) =>
          p.id === planId ? { ...p, stopRequested: true } : p,
        ),
      },
    }));
  },
  // `/plan`, the Plan panel's switch and the composer chip.
  async setChatPlanMode(chatId, on) {
    await api.setChatPlanMode(chatId, on);
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, planMode: on } : c)),
    }));
  },
  async setChatPlanEntry(chatId, entry) {
    await api.setChatPlanEntry(chatId, entry);
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, planEntry: entry } : c)),
    }));
  },
  async loadPendingPlan(chatId) {
    try {
      const plan = await api.pendingPlan(chatId);
      set((s) => ({ pendingPlanByChat: putIfNew(s.pendingPlanByChat, chatId, plan) }));
    } catch (e) {
      console.warn("failed to load the pending plan", e);
    }
  },
  async approvePlan(chatId, planId, steps, edited) {
    await planEditsSaved(planId);
    await unlessArrived(api.approvePlan(planId, steps, edited), async () => (await api.pendingPlan(chatId))?.id === planId);
    // Approving is what clears plan mode (the backend does it in the same
    // transaction); mirror it here so the composer stops saying "planning"
    // before the chat list next refreshes.
    set((s) => ({
      pendingPlanByChat: { ...s.pendingPlanByChat, [chatId]: null },
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, planMode: false } : c)),
    }));
    // The strip and the Plan panel show the running plan from the tree; without this
    // they show nothing until the run's first tool result lands.
    void get().loadPlanTree(chatId);
  },
  async rejectPlan(chatId, planId) {
    await api.rejectPlan(planId);
    set((s) => ({
      pendingPlanByChat: { ...s.pendingPlanByChat, [chatId]: null },
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, planMode: true } : c)),
    }));
  },
  async discardPlan(chatId, planId) {
    const updated = await api.discardPlan(planId);
    set((s) => ({
      ...withPlan(s, chatId, updated),
      pendingPlanByChat: { ...s.pendingPlanByChat, [chatId]: null },
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, planMode: false } : c)),
    }));
  },
  async setChatSmart(chatId, smart) {
    await api.setChatSmart(chatId, smart);
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId
          ? { ...c, smartRouting: smart, zoneId: smart ? null : c.zoneId }
          : c,
      ),
    }));
  },
  async regenerateTitle(chatId, wholeConversation = false) {
    set((s) => {
      const next = new Set(s.regeneratingTitles);
      next.add(chatId);
      return { regeneratingTitles: next };
    });
    try {
      const title = await api.generateTitle(chatId, wholeConversation);
      get().setChatTitle(chatId, title);
    } finally {
      set((s) => {
        const next = new Set(s.regeneratingTitles);
        next.delete(chatId);
        return { regeneratingTitles: next };
      });
    }
  },
  async loadInterruptedRuns() {
    const was = get().interruptedByChat, asked = Date.now(), runs = await api.listInterruptedRuns();
    set((s) => {
      const now = s.interruptedByChat, next = Object.fromEntries(runs.filter((r) => !dismissedInterrupted.has(r.turnId)).map((r) => [r.chatId, r]));
      // What was heard of one since asking is newer than this answer, and a chat that has worked since was not left off.
      for (const id of Object.keys(next)) if (resuming.has(id) || s.streamingByChat[id] || turnEndedAt[id] >= asked) delete next[id];
      for (const id of new Set([...Object.keys(was), ...Object.keys(now)])) if (now[id] !== was[id]) { if (now[id]) next[id] = now[id]; else delete next[id]; }
      return { interruptedByChat: next };
    });
  },
  async loadLimitResumes() {
    const was = get().limitResumeByChat, all = await api.listLimitResumes().catch(() => null);
    if (!all) return false;
    set((s) => {
      const next = Object.fromEntries(all.map((r) => [r.chatId, r])), now = s.limitResumeByChat;
      // What was heard of one since asking is newer than this answer.
      for (const id of new Set([...Object.keys(was), ...Object.keys(now)])) if (now[id] !== was[id]) { if (now[id]) next[id] = now[id]; else delete next[id]; }
      return { limitResumeByChat: next };
    });
    return true;
  },
  setAway(away) {
    document.documentElement.toggleAttribute("data-away", away); // styles.css stops the spinners and cursors
    const mark = <T extends Record<string, StreamingState>>(streams: T) => Object.fromEntries(Object.entries(streams).map(([id, x]) =>
      [id, away ? { ...x, phase: "away" } : x.phase === "away" ? { ...x, phase: "joined" } : x])) as T;
    set((s) => ({
      streamingByChat: mark(s.streamingByChat),
      perspectiveStreamsByChat: Object.fromEntries(Object.entries(s.perspectiveStreamsByChat).map(([chat, lanes]) => [chat, mark(lanes)])),
    }));
  },
  async resyncAfterReconnect() {
    void readList("chats", get().refreshChats);
    void readList("questions", readAskedBefore);
    void readList("interrupted", get().loadInterruptedRuns);
    void readList("boards", get().loadBoards);
    rereadAutomationRuns();
    rereadNotes();
    void readList("limits", get().loadLimitResumes);
    // What has an editor that saves itself: one still open on the copy from before the gap would write it all back.
    const s = get();
    void readList("zones", s.refreshZones);
    void readList("projects", s.refreshProjects);
    void readList("tags", s.refreshTags);
    void readList("skills", s.refreshSkills);
    void readList("providers", s.refreshProviders);
    void readList("mcp", s.refreshMcpServers);
    void readList("theme", s.loadThemeFromBackend);
    void readList("app_settings", s.loadAppSettings);
    void readList("default_zone_id", s.loadDefaultZone);
    void readList("ui", () => loadUiRow(api));
    tellMissed();
    // The chat on screen is read again too: an answer that finished while the screen was off (or the stream was down)
    // is in the database even if no event said so. Not while a turn here is streaming into it.
    const open = get().activeChatId;
    // A read still on its way is let in first: the next one is then answered "the same", where a page opened straight into a
    // long chat fetched it twice. Not waited for long, as one asked over the link that was lost may never end.
    if (open && !get().streamingByChat[open]) void Promise.race([reading.get(open), new Promise((r) => setTimeout(r, 5000))]).catch(() => {})
      .then(() => readList("messages", async () => { if (get().activeChatId === open && !get().streamingByChat[open]) await get().loadMessages(open); }));
    // Events missed in the gap are gone (the stream has no replay), so a turn
    // whose "done" fell in it was drawn as running for good.
    const lanes = get().perspectiveStreamsByChat;
    for (const chatId of new Set([...Object.keys(get().streamingByChat), ...Object.keys(lanes).filter((id) => Object.keys(lanes[id]).length)])) {
      const st = await api.chatTurnState(chatId).catch(() => null);
      if (!st) continue;
      if (!(st.answering ?? st.running)) {
        turnEndedAt[chatId] = Date.now();
        set((s) => {
          const streamingByChat = { ...s.streamingByChat };
          const turnByChat = { ...s.turnByChat };
          delete streamingByChat[chatId];
          delete turnByChat[chatId];
          return { streamingByChat, turnByChat };
        });
      }
      await get().loadMessages(chatId).catch(() => {});
      set((s) => {
        const msgs = s.messagesByChat[chatId] ?? [], live = s.streamingByChat[chatId], beside = { ...s.perspectiveStreamsByChat[chatId] };
        const saved = (x: StreamingState) => msgs.some((m) => m.id === x.messageId);
        for (const [zone, lane] of Object.entries(beside)) {
          // Its last words are saved: it ended in the gap. One that goes on joins again at its next event.
          const last = msgs.filter((m) => m.zoneId === zone).pop();
          if (endedInGap(st, zone, last?.role === "assistant" && !hasToolCalls(last) && (saved(lane) || lane.phase === "joined"))) delete beside[zone];
          else if (saved(lane)) beside[zone] = joinedStreaming(chatId);
        }
        const turns = Object.fromEntries(Object.entries(s.perspectiveTurnByChat[chatId] ?? {}).filter(([zone]) => beside[zone]));
        return {
          // The step it was writing is in the thread now; what comes next is a later one.
          ...(live && saved(live) ? { streamingByChat: { ...s.streamingByChat, [chatId]: joinedStreaming(chatId) } } : {}),
          perspectiveStreamsByChat: { ...s.perspectiveStreamsByChat, [chatId]: beside },
          perspectiveTurnByChat: { ...s.perspectiveTurnByChat, [chatId]: turns },
        };
      });
      void get().refreshTurnState(chatId);
    }
  },
  async refreshTurnState(chatId) {
    const asked = Date.now();
    const st = await api.chatTurnState(chatId).catch(() => null);
    if (!st) return;
    set((s) => {
      // Opened (or reloaded) while a turn runs: show it as live now, not from its next step.
      // Not if this window saw the turn end since asking: the answer is older than that.
      const joined =
        joinsFromTurnState(st.answering ?? st.running, !!s.streamingByChat[chatId], turnEndedAt[chatId], asked)
          ? { ...s.streamingByChat, [chatId]: joinedStreaming(chatId) }
          : s.streamingByChat;
      const live = withWriting({ streamingByChat: joined, perspectiveStreamsByChat: s.perspectiveStreamsByChat }, chatId, st.writing);
      Object.assign(live, withTimings(s, live, chatId, st.timings));
      const interruptedByChat = { ...s.interruptedByChat };
      if (st.interrupted && !dismissedInterrupted.has(st.interrupted.turnId)) interruptedByChat[chatId] = st.interrupted;
      else delete interruptedByChat[chatId];
      const limitResumeByChat = { ...s.limitResumeByChat };
      if (st.limitResume) limitResumeByChat[chatId] = st.limitResume;
      else delete limitResumeByChat[chatId];
      const asksFirstByChat = { ...s.asksFirstByChat };
      if (st.asksFirst) asksFirstByChat[chatId] = st.asksFirst;
      else delete asksFirstByChat[chatId];
      // The loop-guard notice outlives a reload (0.22.0): seeded once per
      // window from the log, unless this window already shows it live.
      const fresh = st.runaway.filter((r) => !seededRunaway.has(r.id));
      fresh.forEach((r) => seededRunaway.add(r.id));
      // A failed answer outlives a reload and a restart: the stored error comes back as the red card with its Retry.
      const failed = st.failed && !st.running && !seededFailed.has(st.failed.turnId) ? st.failed : null;
      if (failed) seededFailed.add(failed.turnId);
      const hasFailureCard = (s.errorsByChat[chatId] ?? []).some((e) => e.zoneId === undefined && !e.kind);
      const failedErrors: ChatError[] = failed && !hasFailureCard ? [{ message: failed.error ?? "", at: failed.at, fromLog: true }] : [];
      const note = st.stopNote;
      // Once per window too: put away, it stays away.
      const notes = [...(st.leftOut ?? []).map((n) => ({ ...n, fromLog: false })), ...(note && !st.running ? [{ ...note, fromLog: true }] : [])].map((n) => ({ ...n, key: `${chatId} ${n.at}` }));
      if (notes.length) latestNotes.set(chatId, notes);
      for (const { key: noteKey, text, at, fromLog } of notes) {
        if (!seededNotes.has(noteKey) && !putAwayNotes().includes(noteKey) && !(s.errorsByChat[chatId] ?? []).some((e) => e.message === text)) failedErrors.push({ message: text, at, fromLog, kind: "notice" });
        seededNotes.add(noteKey);
      }
      // The token-limit card likewise: back after a reload, gone once the limit no longer stops the chat.
      // Not if the turn ended here since asking: the answer is older than the card.
      let spendLimitByChat = s.spendLimitByChat;
      if (!st.running && !(turnEndedAt[chatId] >= asked) && (st.spendStop || spendLimitByChat[chatId])) {
        spendLimitByChat = { ...spendLimitByChat };
        if (st.spendStop) spendLimitByChat[chatId] = st.spendStop;
        else delete spendLimitByChat[chatId];
      }
      // The stored failure is gone (the message was edited or removed, here or in another window): so is its card.
      const goneFailure = !st.failed && !note && !st.running && (s.errorsByChat[chatId] ?? []).some((e) => e.fromLog);
      const kept = goneFailure ? (s.errorsByChat[chatId] ?? []).filter((e) => !e.fromLog) : s.errorsByChat[chatId] ?? [];
      // Stopped since a card went up (carried on elsewhere, and this window missed it): only the stop shows.
      const errorsBase = st.running ? kept : withoutStale(kept, st.interrupted, st.failed ? null : note);
      const stale = errorsBase.length < (s.errorsByChat[chatId] ?? []).length;
      const shown = (s.errorsByChat[chatId] ?? []).some((e) => e.kind === "runaway");
      // Opened mid-wait for a provider slot: the `queued` event already went by.
      const queuedByChat = st.running && st.queuedFor && !s.queuedByChat[chatId] ? { ...s.queuedByChat, [chatId]: st.queuedFor } : s.queuedByChat;
      if (st.running || shown || fresh.length === 0) {
        const errors = failedErrors.length || stale ? { errorsByChat: { ...s.errorsByChat, [chatId]: [...errorsBase, ...failedErrors] } } : {};
        return keepUnchangedMaps(s, { interruptedByChat, limitResumeByChat, asksFirstByChat, queuedByChat, spendLimitByChat, ...live, ...errors });
      }
      return {
        ...live,
        interruptedByChat,
        limitResumeByChat,
        asksFirstByChat,
        spendLimitByChat,
        errorsByChat: {
          ...s.errorsByChat,
          [chatId]: [
            ...errorsBase,
            ...failedErrors,
            ...fresh.map((r) => ({ message: r.label, at: r.at, zoneId: r.zoneId ?? undefined, kind: "runaway" as const })),
          ],
        },
      };
    });
  },
  async resumeRun(chatId) {
    // Several cards (and the online and visibility events) can ask at once: one resume per chat, and none into a live turn.
    if (resuming.has(chatId) || get().streamingByChat[chatId]) return;
    resuming.add(chatId);
    set((s) => {
      const interruptedByChat = { ...s.interruptedByChat };
      delete interruptedByChat[chatId];
      // This goes on with the chat's own answer only: a side answer that failed keeps its card.
      const errorsByChat = { ...s.errorsByChat, [chatId]: (s.errorsByChat[chatId] ?? []).filter((e) => e.zoneId && !e.kind) };
      return { interruptedByChat, errorsByChat };
    });
    try {
      await api.resumeRun(chatId);
    } catch (e) {
      // Nothing left to resume (the message was deleted, or another window ran it): the card just goes, and the state is read again.
      if (String(e).includes("Nothing to resume")) { void get().refreshTurnState(chatId); return; }
      // Refused before it started (already running): said where the card was, as a failed turn would be.
      set((s) => ({
        errorsByChat: { ...s.errorsByChat, [chatId]: [...(s.errorsByChat[chatId] ?? []), { message: String(e), at: Date.now() }] },
      }));
    } finally {
      resuming.delete(chatId);
    }
  },
  async retryAnswer(chatId, zoneId) {
    const cards = (s: AppStore) => s.errorsByChat[chatId] ?? [];
    const own = cards(get()).filter((e) => e.zoneId === zoneId);
    set((s) => ({ errorsByChat: { ...s.errorsByChat, [chatId]: cards(s).filter((e) => e.zoneId !== zoneId) } }));
    try {
      await api.regenerateParticipant(chatId, zoneId, true);
    } catch (e) {
      // It ran and failed: its own card says so. Refused before it began (the chat is working): the old card stays.
      if (cards(get()).some((c) => c.zoneId === zoneId)) return;
      set((s) => ({ errorsByChat: { ...s.errorsByChat, [chatId]: [...cards(s), ...own] } }));
      // Still at the guests' limit: the card says that already.
      if (!isGuestsLimit(String(e))) reportError("Couldn't run that answer again")(e);
    }
  },
  async cancelLimitResume(chatId) {
    try {
      await api.cancelLimitResume(chatId);
    } finally {
      await get().refreshTurnState(chatId);
    }
  },
  async runLimitResumeNow(chatId) {
    get().dismissChatErrors(chatId);
    // A wait the clock fired meanwhile is a 404: the card still has to go.
    try {
      await api.runLimitResumeNow(chatId);
    } finally {
      await get().refreshTurnState(chatId);
    }
  },
  async refreshPlanUsage() {
    const planUsage = await api.planUsage().catch(() => null);
    if (planUsage) set({ planUsage });
  },
  dismissInterrupted(chatId) {
    set((s) => {
      const run = s.interruptedByChat[chatId];
      if (!run) return {};
      dismissedInterrupted.add(run.turnId);
      if (run.reason === "crash") cutChats.add(chatId);
      const interruptedByChat = { ...s.interruptedByChat };
      delete interruptedByChat[chatId];
      return { interruptedByChat };
    });
  },
  async raiseSpendLimit(chatId, newCap) {
    // This chat's session, not everyone's (0.14.4). Lifting a ceiling to let
    // *this* piece of work finish is a statement about this piece of work; the
    // global setting stays the default for chats that have not said otherwise.
    await api.setChatSpendLimit(chatId, Math.max(0, Math.round(newCap)));
    await get().refreshChats();
    set((s) => {
      const spendLimitByChat = { ...s.spendLimitByChat };
      delete spendLimitByChat[chatId];
      return { spendLimitByChat };
    });
    // Resume where it stopped. The user's message is already in the transcript
    // with nothing answering it — a stopped turn never wrote one — so this
    // continues the run rather than re-asking, which is what "raise it and carry
    // on" has to mean if the limit is to be usable rather than merely correct.
    // Through resume, which takes the stopped turn once: a second window's press can't answer it again.
    await get().resumeRun(chatId);
  },

  async respondApproval(chatId, zoneId, approved, hunks, asked) {
    backToComposer(chatId);
    set((s) => ({
      pendingApprovalByChat: {
        ...s.pendingApprovalByChat,
        [chatId]: dropApproval(s.pendingApprovalByChat[chatId], zoneId),
      },
    }));
    // Answered, so stop the window asking for attention — but only once nothing
    // else is waiting, or clearing one approval would un-flag a panel with six
    // more outstanding.
    if (!Object.values(get().pendingApprovalByChat).some((l) => l?.length)) {
      void clearAttention();
    }
    await goneIsDone(api.respondToolApproval(chatId, zoneId ?? null, approved, hunks, asked)); // answered elsewhere first
  },
  setTheme: inOrder<ThemePrefs>(async (change) => {
    // Same rule as `setAppSettings`: only the change is sent. Following the
    // system stores the mode it resolved to, so other readers see it too.
    if (!get().themeLoaded) {
      throw new Error("the saved theme has not been read yet, so nothing was changed");
    }
    const partial = typeof change === "function" ? change(get().theme) : change;
    const wanted = withSystemMode({ ...get().theme, ...partial });
    let stored: ThemePrefs;
    try {
      stored = await api.patchSetting<ThemePrefs>("theme", wanted.followSystem ? { ...partial, mode: wanted.mode } : partial);
    } catch (e) {
      if (Object.keys(partial).length) reportError("Your change wasn't saved")(e); // none: only following the system's light or dark
      return;
    }
    const next = withSystemMode({ ...DEFAULT_THEME, ...stored });
    set({ theme: next });
    applyThemeToDom(next);
  }),
  async loadThemeFromBackend() {
    try {
      const raw = await api.getSetting("theme");
      if (raw) {
        const parsed = JSON.parse(raw) as ThemePrefs;
        const merged = withSystemMode({ ...DEFAULT_THEME, ...parsed });
        set({ theme: merged, themeLoaded: true });
        applyThemeToDom(merged);
        return true;
      }
      // No row yet — the defaults on screen are the truth, and writing them is
      // safe from here on. A row deleted over the API reads as this too.
      set({ theme: DEFAULT_THEME, themeLoaded: true });
    } catch (e) {
      // Left *unloaded* on purpose: a read that failed says nothing about what
      // is stored, and `setTheme` refuses rather than overwriting it blind.
      console.warn("failed to load theme", e);
      applyThemeToDom(get().theme); // the default until one was read; a later read that failed leaves what is shown
      return false;
    }
    applyThemeToDom(get().theme);
    return true;
  },
  async loadAppSettings() {
    try {
      const raw = await api.getSetting("app_settings");
      if (raw) {
        const parsed = JSON.parse(raw) as Partial<AppSettings> & { fontSize?: any; perspectiveLayout?: string };
        const merged = mergeAppSettings(parsed);
        // `perspectiveLayout` became `zoneLayout` with chronological as the
        // default; only an explicit choice of columns is carried over.
        if (!parsed.zoneLayout && parsed.perspectiveLayout === "columns") merged.zoneLayout = "columns";
        // Migrate legacy string fontSize values
        if (typeof merged.fontSize === "string") {
          merged.fontSize = LEGACY_FONT_SIZE[merged.fontSize as string] ?? 14;
        }
        // The web-search provider settings (`webSearchProvider` / `Endpoint` /
        // `ApiKey`) were dropped at 1.0 along with the single-provider
        // `web_search` tool. Stored copies are harmless — the spread above only
        // keeps keys that exist in DEFAULT_APP_SETTINGS-shaped reads — so no
        // migration is needed beyond letting them fall out of use.
        set({ appSettings: merged });
        applyAppSettingsToDom(merged);
      } else {
        // Nothing saved yet. The defaults still have to be written to the DOM:
        // a stale boot snapshot from a previous install (or a reset) would
        // otherwise keep sizing the interface until the first settings write.
        set({ appSettings: DEFAULT_APP_SETTINGS }); // a row deleted over the API
        applyAppSettingsToDom(DEFAULT_APP_SETTINGS);
      }
      set({ appSettingsLoaded: true });
      return true;
    } catch (e) {
      // Left unloaded on purpose (0.17.5). `appSettingsLoaded` is read as "it
      // is safe to write" — by the seeding passes in App as well as by
      // `setAppSettings` — and a read that failed says nothing about what is
      // stored. Marking it loaded after a failure is how defaults get written
      // over a real settings row.
      console.warn("failed to load app settings", e);
      return false;
    }
  },
  setAppSettings: inOrder<AppSettings>(async (change) => {
    // Only the change is sent, merged into the row as stored now by the backend
    // (patch_setting). Never this page's whole copy: before the load it is the
    // defaults (0.17.5 wiped a desktop's settings that way), and in a tab that
    // missed a change made elsewhere it is stale.
    let stored: AppSettings;
    try {
      stored = await api.patchSetting<AppSettings>("app_settings", typeof change === "function" ? change(get().appSettings) : change);
    } catch (e) {
      reportError("Your change wasn't saved")(e); // left as it was: the screen shows what is stored
      return;
    }
    const next = mergeAppSettings(stored);
    set({ appSettings: next });
    applyAppSettingsToDom(next);
  }),

  async queuePendingMessage(chatId, text, mode, hidden, pick) {
    const id = crypto.randomUUID();
    // The id is minted here and passed down so the chip this adds and the
    // `steer_delivered` / `pending_cleared` event that removes it agree on which
    // message they mean.
    // Added before it is sent: taken by the turn before the answer to this call, its chip stayed for good.
    set((s) => ({
      pendingByChat: {
        ...s.pendingByChat,
        [chatId]: [...(s.pendingByChat[chatId] ?? []), { id, text, mode, ...pick }],
      },
    }));
    let running = false;
    try {
      ({ running } = await api.queueChatMessage(chatId, id, text, mode, hidden, pick));
    } finally {
      if (!running) set((s) => withoutPending(s, chatId, id));
    }
    return running;
  },
  async cancelPendingMessage(chatId, id) {
    await api.cancelPendingMessage(chatId, id).catch(console.error);
    set((s) => withoutPending(s, chatId, id));
  },

  async startDictation() {
    set({ voiceError: null });
    try {
      // In a browser nothing else refuses a second one, and the first was left recording with no way to stop it.
      if (get().voiceRecording) throw new Error("Another message box is recording. Stop that one first.");
      const deviceName = get().appSettings.sttInputDevice;
      const sessionId = await dictation.start(deviceName);
      set({ voiceSessionId: sessionId, voiceRecording: true });
    } catch (e) {
      set({ voiceError: errorText(e) });
      throw e;
    }
  },
  async stopDictation() {
    const sessionId = get().voiceSessionId;
    set({ voiceSessionId: null, voiceRecording: false });
    if (!sessionId) return "";
    try {
      return await dictation.stop(sessionId);
    } catch (e) {
      set({ voiceError: errorText(e) });
      throw e;
    }
  },
  async cancelDictation() {
    const sessionId = get().voiceSessionId;
    set({ voiceSessionId: null, voiceRecording: false });
    if (!sessionId) return;
    try {
      await dictation.cancel(sessionId);
    } catch (e) {
      console.warn("failed to cancel dictation", e);
    }
  },
  setConversationChatId(id) {
    set({ conversationChatId: id });
  },
  async refreshVoiceInputDevices() {
    try {
      const voiceInputDevices = await api.listVoiceInputDevices();
      set({ voiceInputDevices });
    } catch (e) {
      console.warn("failed to list voice input devices", e);
    }
  },
  openSettings: () => {
    const s = get();
    speed.begin("Open Settings");
    if (settingsOpensIn(s.tabLayout, s.appSettings.settingsOpenIn, phoneNow()) === "tab") s.showSettingsTab();
    else set({ settingsOpen: true });
  },
  closeSettings: () => set({ settingsOpen: false }),
  showSettingsTab: () => {
    set({ settingsOpen: false, settingsTabFocus: true });
    get().updateTabLayout((l) => navigate(l, SETTINGS_TAB, "tab"));
  },
  openReplay: (chatId) => set({ replayChatId: chatId }),
  openShare: (chatId) => set({ shareChatId: chatId }),
  closeReplay: () => set({ replayChatId: null }),
  // Editing a zone is Settings → Zones opened on its editor (0.18.1): one
  // panel and one rail, from wherever the request comes.
  openZoneEditor: (id) => {
    set((st) => ({
      settingsTab: "zones",
      zoneLibraryInitialEdit: { zoneId: id },
      zoneLibraryNonce: st.zoneLibraryNonce + 1,
    }));
    get().openSettings();
  },
  openZonesPanel: () => set({ zonesPanelOpen: true }),
  closeZonesPanel: () => set({ zonesPanelOpen: false }),
  openZoneLibrary: () => {
    set((st) => ({
      settingsTab: "zones",
      zoneLibraryInitialEdit: null,
      zoneLibraryNonce: st.zoneLibraryNonce + 1,
    }));
    get().openSettings();
  },
  // Schedules became part of Automations; its name still opens them (an agent, the API).
  setSettingsTab: (tab) => set({ settingsTab: tab === "schedules" ? "automations" : tab, zoneLibraryInitialEdit: null }),
  openShortcutsHelp: () => set({ shortcutsHelpOpen: true }),
  openHelp: (topic) => set({ helpOpen: true, helpTopic: topic ?? null }),
  closeHelp: () => set({ helpOpen: false }),
  closeShortcutsHelp: () => set({ shortcutsHelpOpen: false }),
  // The sidebar and the workspace are panes in the layout (0.21.0): opening
  // one docks it where it opens by default, closing it closes its tabs.
  // On a phone they are drawers over the one tab on screen (0.21), and a
  // drawer coming out is not a layout change: the layout keeps them docked
  // where they were, for when the window is wide again. The flags then say
  // which drawer is out, one at a time.
  setSidebarOpen: (open) => {
    if (phoneNow()) return set(open ? { sidebarOpen: true, workspaceOpen: false } : { sidebarOpen: false });
    get().updateTabLayout((l) => (open ? dockPanel(l, [SIDEBAR_TAB], "left", 0.2) : closeWhere(l, (t) => t === SIDEBAR_TAB)));
  },
  resetPanels: () => {
    get().updateTabLayout((l) => {
      // Closed default tabs come back too: reset is the way out of any layout.
      const open = allGroups(l).flatMap((g) => g.tabs).filter((t) => sectionOf(t) !== null);
      const sections = [...open, ...DEFAULT_SECTIONS.map(sectionTab).filter((t) => !open.includes(t))];
      const base = closeWhere(l, isPanelTab);
      return { ...dockPanel(dockPanel(base, [SIDEBAR_TAB], "left", 0.2), sections, "right", 0.26), sides: SIDE_DEFAULT };
    });
  },
  setWorkspaceOpen: (open) => {
    if (phoneNow()) return set(open ? { workspaceOpen: true, sidebarOpen: false } : { workspaceOpen: false });
    get().updateTabLayout((l) =>
      open
        ? panelFlags(l).workspaceOpen ? l : dockPanel(l, DEFAULT_SECTIONS.map(sectionTab), "right", 0.26)
        : closeWhere(l, (t) => sectionOf(t) !== null),
    );
  },
  focusWorkspace: (section) => {
    if (section) {
      if (phoneNow()) get().setWorkspaceOpen(true);
      else get().updateTabLayout((l) => revealSection(l, section));
      set({ workspaceFocus: section });
    } else {
      set({ workspaceFocus: null });
    }
  },
  openWorkspaceFile: (path, background = false) => {
    get().updateTabLayout((l) => openTab(l, path, background));
  },
  openStudyTab: (tab, title) => {
    if (title) get().setStudyTabTitle(tab, title);
    get().updateTabLayout((l) => openBeside(l, tab));
  },
  studyTabTitles: readStudyTitles(),
  boards: [],
  loadBoards: async () => {
    try {
      set({ boards: await api.listBoards() });
      return true;
    } catch {
      return false; // an older server without boards
    }
  },
  setStudyTabTitle: (tab, title) => {
    if (get().studyTabTitles[tab] === title) return;
    // Only the tabs still open are worth remembering.
    const open = new Set(JSON.stringify(get().tabLayout).match(/study:[^"]+/g) ?? []);
    const next: Record<string, string> = { [tab]: title };
    for (const [k, v] of Object.entries(get().studyTabTitles)) if (open.has(k) && k !== tab) next[k] = v;
    try { localStorage.setItem(STUDY_TITLES_KEY, JSON.stringify(next)); } catch { /* in memory only */ }
    // A goal's name is in memory only (lib/goalsWaiting.ts), and stays.
    set((s) => ({ studyTabTitles: { ...Object.fromEntries(Object.entries(s.studyTabTitles).filter(([k]) => goalOf(k))), ...next } }));
  },
  closeWorkspaceFile: (path) => {
    get().updateTabLayout((l) => {
      const target = path ?? focusedGroup(l).active;
      return target ? closeTab(l, target) : l;
    });
  },
  updateTabLayout: (fn) => {
    const cur = get().tabLayout;
    const fresh = fn(cur);
    // A click that changes nothing (focusing the focused pane) writes nothing.
    if (fresh === cur) return;
    // An extra window left with nothing in it closes, like a browser window
    // whose last tab is dragged away (and Trellis loops on a bare empty group).
    const real = (l: TabLayout) => allGroups(l).some((g) => g.tabs.some((t) => t !== HOME_TAB));
    const empty = api.WINDOW !== "main" && real(cur) && !real(fresh);
    if (empty) void api.closeWindow(api.WINDOW).catch(() => {});
    const homed = empty ? navigate(initialLayout(), HOME_TAB, "tab") : ensureHome(fresh);
    // Opening, closing and moving panes says nothing about the side columns' widths: they stay.
    const sides = fresh.sides ?? cur.sides;
    const full = stillFull(cur, { ...homed, full: fresh.full });
    const next = (sides && homed.sides !== sides) || homed.full !== full ? { ...homed, sides, full } : homed;
    writeTabLayout(next);
    const chatId = activeChat(next, get().activeChatId);
    const closed = empty ? [] : closedBy(cur, next);
    if (closed.length) set({ closedTabs: pushClosed(get().closedTabs, { tabs: closed, was: cur, after: next }) });
    set({ tabLayout: next, ...(phoneNow() ? {} : panelFlags(next)), ...(chatId !== get().activeChatId ? { activeChatId: chatId } : {}) });
  },
  closedTabs: [],
  canReopenTab: () => !!reopenLast(get().closedTabs, get().tabLayout, (t) => mayReopen(get(), t)),
  reopenTab: () => {
    const back = reopenLast(get().closedTabs, get().tabLayout, (t) => mayReopen(get(), t));
    if (!back) return false;
    get().updateTabLayout(() => back.layout);
    set({ closedTabs: back.rest });
    const chat = chatOf(focusedGroup(get().tabLayout).active);
    if (chat) void get().setActiveChat(chat, "tab"); // reads it, as a click on its row does
    return true;
  },
  reopenTabsOf: (chatIds) => {
    const mine = (t: string) => chatIds.includes(chatOf(t) ?? planOf(t) ?? keptOutputOf(t) ?? "") && mayReopen(get(), t);
    for (const c of get().closedTabs.filter((c) => c.tabs.some(mine)).reverse()) get().updateTabLayout((l) => reopened(l, c, mine));
    set({ closedTabs: get().closedTabs.filter((c) => !c.tabs.some(mine)) });
  },
  toggleSidebar: () => get().setSidebarOpen(!get().sidebarOpen),
  focusComposer: () => set((s) => ({ focusComposerNonce: s.focusComposerNonce + 1 })),
  composerDraft: { text: "", nonce: 0, mode: "replace" },
  setComposerDraft: (text, mode = "replace", chatId, attachments) =>
    set((s) => ({ composerDraft: { text, mode, chatId, attachments, nonce: s.composerDraft.nonce + 1 } })),
  async refreshSavedRuns() {
    set({ savedRuns: await api.listSavedRuns() });
  },
  commandPaletteOpen: false,
  focusChatSearchNonce: 0,
  focusChatSearch: () => {
    get().setSidebarOpen(true);
    set((st) => ({ focusChatSearchNonce: st.focusChatSearchNonce + 1 }));
  },
  openCommandPalette: () => { speed.begin("Open the command palette"); set({ commandPaletteOpen: true }); speed.finish("Open the command palette"); },
  closeCommandPalette: () => set({ commandPaletteOpen: false }),
  async setDefaultZone(id) {
    const was = get().defaultZoneId;
    set({ defaultZoneId: id });
    try {
      await api.setSetting("default_zone_id", id ?? "");
    } catch (e) {
      if (get().defaultZoneId === id) set({ defaultZoneId: was });
      reportError("Your change wasn't saved")(e);
    }
  },
  async loadDefaultZone() {
    try {
      const raw = await api.getSetting("default_zone_id");
      set({ defaultZoneId: raw || null }); // cleared elsewhere is cleared here
      return true;
    } catch (e) {
      console.warn("failed to load default zone", e);
      return false;
    }
  },

  openProjectsPanel: (projectId?: string) => set((s) => ({ projectsPanelOpen: true, projectsPanelInitId: projectId ?? null, projectsPanelAsked: s.projectsPanelAsked + (projectId ? 1 : 0) })),
  closeProjectsPanel: () => set({ projectsPanelOpen: false, projectsPanelInitId: null }),
  triggerNewChat: (projectId, opts) => {
    // A zone or a prompt is for a chat, whatever the home screen started last; and New chat never makes a board, a goal or a recording.
    if (opts?.zoneId || opts?.draft?.trim()) { set({ researchArmed: false }); setUi("home.start", "chat"); }
    else if (["board", "goal", "meeting"].includes(getUi("home.start") as string)) setUi("home.start", "chat");
    stage("home", opts?.attachments ?? []);
    set((s) => ({
      newChatProjectId: projectId ?? null,
      newChatZoneId: opts?.zoneId ?? null,
      ...(opts?.draft !== undefined ? { homeScreenDraft: opts.draft } : {}),
      newChatTimestamp: s.newChatTimestamp + 1,
    }));
  },
  setHomeScreenDraft: (text) => { keepDraft("home", text); set({ homeScreenDraft: text }); },

  async refreshProjects() {
    // The drawn icons ride along: projects are what they are drawn for, and a
    // project whose icon arrives before its drawing would show the fallback.
    const [projects, generatedIcons] = await Promise.all([
      api.listProjects(),
      api.listGeneratedIcons().catch(() => get().generatedIcons),
    ]);
    set({ projects: reuseRows(get().projects, projects), generatedIcons });
  },
  async refreshTags() {
    const tags = await api.listTags();
    set({ tags });
    void readList("tagLinks", get().refreshChatTagLinks);
  },
  async refreshSkills() {
    const skills = await api.listSkills();
    set({ skills });
  },
  async refreshSkillPacks() {
    try {
      set({ skillPacks: await api.listSkillPacks() });
    } catch (e) {
      // A missing or unreadable root is not an error worth blocking Settings on.
      console.warn("failed to scan skill folders", e);
      set({ skillPacks: [] });
    }
  },
  async refreshMcpServers() {
    const mcpServers = await api.listMcpServers();
    set({ mcpServers });
  },
  async refreshMemories() {
    const memories = await api.listMemories();
    set({ memories });
  },
  async refreshChatTagLinks() {
    const chatTagLinks = await api.getAllChatTags();
    set({ chatTagLinks });
  },
  async loadChatTags(chatId) {
    const entries = await api.getChatTags(chatId);
    set((s) => ({ tagsByChat: putIfNew(s.tagsByChat, chatId, entries) }));
  },
  async setChatProject(chatId, projectId) {
    await api.setChatProject(chatId, projectId);
    await get().refreshChats(); // its sub-agents' chats moved with it
  },
  async toggleProjectContext(chatId, enabled) {
    await api.setChatProjectContext(chatId, enabled);
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, projectContextEnabled: enabled } : c,
      ),
    }));
  },
  async toggleKnowledge(chatId, enabled) {
    await api.setChatKnowledge(chatId, enabled);
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, knowledgeEnabled: enabled } : c,
      ),
    }));
  },
  async addChatTag(chatId, tagId) {
    await api.addChatTag(chatId, tagId);
    await get().loadChatTags(chatId);
    get().refreshChatTagLinks().catch(console.error);
  },
  async removeChatTag(chatId, tagId) {
    await api.removeChatTag(chatId, tagId);
    set((s) => ({
      tagsByChat: {
        ...s.tagsByChat,
        [chatId]: (s.tagsByChat[chatId] ?? []).filter((t) => t.tagId !== tagId),
      },
      chatTagLinks: s.chatTagLinks.filter((l) => !(l.chatId === chatId && l.tagId === tagId)),
    }));
  },
  async toggleChatTagContext(chatId, tagId, enabled) {
    await api.setChatTagContext(chatId, tagId, enabled);
    set((s) => ({
      tagsByChat: {
        ...s.tagsByChat,
        [chatId]: (s.tagsByChat[chatId] ?? []).map((t) =>
          t.tagId === tagId ? { ...t, contextEnabled: enabled } : t,
        ),
      },
    }));
  },

  async loadChatZones(chatId) {
    const zones = await api.getChatZones(chatId);
    set((s) => ({ chatZonesByChat: putIfNew(s.chatZonesByChat, chatId, zones) }));
  },
  async addPerspectiveZone(chatId, zoneId) {
    await api.addPerspectiveZone(chatId, zoneId);
    await get().loadChatZones(chatId);
  },
  async removePerspectiveZone(chatId, zoneId) {
    await api.removePerspectiveZone(chatId, zoneId);
    set((s) => ({
      chatZonesByChat: {
        ...s.chatZonesByChat,
        [chatId]: (s.chatZonesByChat[chatId] ?? []).filter((z) => z.zoneId !== zoneId),
      },
    }));
  },
  async setChatPerspectiveMode(chatId, mode) {
    await api.setChatPerspectiveMode(chatId, mode);
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, perspectiveMode: mode } : c,
      ),
    }));
  },
})));

/**
 * The DOM follows the store, always.
 *
 * Both writers of these two slices already stamp their change on `<html>`
 * themselves, so this is a backstop rather than the mechanism — but it is the
 * reason the appearance can no longer be *out* of step with the settings: the
 * interface font size used to arrive late, and looked to the user like it took
 * opening Settings → Appearance to be honoured at all. Any path that reaches the
 * state (a load, a write from the HTTP API, an imported bundle) now repaints,
 * whether or not it remembered to. Outside React, so a colour dragged across its
 * slider does not re-render the app on every frame.
 */
useApp.subscribe((state, prev) => {
  if (state.appSettings !== prev.appSettings) applyAppSettingsToDom(state.appSettings);
  if (state.appSettingsLoaded && (state.appSettings !== prev.appSettings || !prev.appSettingsLoaded))
    setPictureRules(state.appSettings.webPictures, state.appSettings.webPictureSites);
  if (state.theme !== prev.theme) applyThemeToDom(state.theme);
  if (state.messagesByChat !== prev.messagesByChat) for (const box of [...edits.keys()]) {
    const chat = box.split(":")[1]!, now = state.messagesByChat[chat], was = prev.messagesByChat[chat];
    if (now && was && now !== was) rescueEdits(chat, (id) => now.some((m) => m.id === id) || !was.some((m) => m.id === id));
  }
});

/** A message being edited was replaced or taken out, here or on another screen, in view or not: the words go to the chat's box. */
export function rescueEdits(chatId: string, has: (messageId: string) => boolean) {
  for (const words of orphanedEdits(chatId, has)) {
    giveToBox(chatId, words, keepable(useApp.getState().chats, chatId) ? keepDraft : holdDraft);
    reportError("The message you were editing is gone")("Your words are in the message box.");
  }
}

/** An answer the computer slept through for `ms` didn't take all night. */
export function leaveSleepOut(ms: number) {
  const lanes = <T extends object>(all: Record<string, Record<string, T>>) => Object.fromEntries(Object.entries(all).map(([id, l]) => [id, sleptThrough(l, ms)]));
  useApp.setState((s) => ({ streamingByChat: sleptThrough(s.streamingByChat, ms), turnByChat: sleptThrough(s.turnByChat, ms), perspectiveStreamsByChat: lanes(s.perspectiveStreamsByChat), perspectiveTurnByChat: lanes(s.perspectiveTurnByChat) }));
}

// The system switching between light and dark, for a theme that follows it.
systemDark?.addEventListener("change", () => {
  const s = useApp.getState();
  if (s.themeLoaded && s.theme.followSystem) void s.setTheme({});
});

// Crossing the phone breakpoint swaps drawers for panes and back (0.21): the
// flags follow, so a window widened with a drawer out does not lose its panes.
if (typeof window !== "undefined") {
  // The new-chat screen's words, typed on or sent in another window while this one shows something else.
  watchDraft("home", (was, now) => { if (useApp.getState().homeScreenDraft === was) useApp.setState({ homeScreenDraft: now }); });
  watchUnsent<UnsentSend>((id, held, gone) => outbox.take(id, held, gone));
  // What is held goes when the computer answers again, the network is back, the app is in front or its chat is unlocked.
  onConnectionChange((s) => { if (s === "live") void heldSender.fresh(); });
  window.addEventListener("online", () => void heldSender.fresh());
  document.addEventListener("visibilitychange", () => { if (document.visibilityState !== "hidden") void heldSender.run(); });
  useChatLocks.subscribe((s, was) => {
    if (s.unlocked.length > was.unlocked.length) void heldSender.fresh();
    else pruneDrafts(() => false, (id) => isLockedNow(useApp.getState().chats, id, s.unlocked));
  });
  let wasPhone = phoneNow();
  // Carried to another screen (its size changes; zooming a browser page only changes the ratio): the size that suits it.
  const size = () => `${window.screen?.width}x${window.screen?.height}`;
  let on = size();
  const moved = () => {
    const now = size(), s = useApp.getState();
    if (now !== on && s.appSettingsLoaded) { on = now; applyAppSettingsToDom(s.appSettings); }
  };
  window.addEventListener("focus", moved);
  window.addEventListener("resize", () => {
    moved();
    if (phoneNow() === wasPhone) return;
    wasPhone = !wasPhone;
    useApp.setState(wasPhone ? { sidebarOpen: false, workspaceOpen: false } : panelFlags(useApp.getState().tabLayout));
  });
}

if (api.WINDOW === "main") useApp.subscribe((s, was) => {
  if (s.activeChatId && s.activeChatId !== was.activeChatId) try { localStorage.setItem(LAST_CHAT_KEY, s.activeChatId); } catch { /* storage off */ }
});
useApp.subscribe((s, was) => { if (s.chats !== was.chats || s.tabLayout !== was.tabLayout) seeShown(s.chats, (id) => isShowing(s.tabLayout, chatTab(id))); });
