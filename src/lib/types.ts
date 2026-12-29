export interface Provider {
  id: string;
  name: string;
  baseUrl: string;
  apiKey: string | null;
  /** Model used for quick/simple chats not bound to a zone. Null until set. */
  defaultModel: string | null;
  createdAt: number;
  /** Requests at once for unattended runs: null = by address (1 when local), 0 = no limit. */
  maxParallel?: number | null;
  updatedAt: number;
}

export interface Zone {
  id: string;
  name: string;
  providerId: string | null;
  model: string;
  systemPrompt: string | null;
  /** null = unset: the request omits it and the provider's own default applies. */
  temperature: number | null;
  maxTokens: number | null;
  topP: number | null;
  /** JSON-encoded array of tool IDs */
  toolsEnabled: string;
  /** JSON-encoded config object */
  toolConfig: string;
  thinkingEnabled: boolean;
  /** How hard to think when thinking is on. What that becomes on the wire is
   * decided per model by the backend (0.17.9) — see `ThinkingProfile`. */
  thinkingEffort: ThinkingEffort;
  /** When false (the default), `<think>…</think>` blocks inside historical
   * assistant messages are stripped before being fed back to the model on
   * subsequent turns. Turn on if the model relies on its own chain-of-thought
   * being preserved across follow-ups. */
  includeThinkingInContext: boolean;
  /** Lucide icon name, e.g. "Brain". Null = default Bot icon. */
  icon: string | null;
  /** Hex accent color, e.g. "#3b82f6". Null = use global accent. */
  accentColor: string | null;
  /** Response Leader: a zone configured to coordinate sub-agents. Shown with a
   * dedicated indicator in the library/editor; gets the orchestration preamble. */
  isLeader: boolean;
  /**
   * This zone's approval overrides as a JSON `ApprovalPolicy` (0.14.2), or null
   * to inherit the global one. Stored as a string because the category set
   * grows with the tool set, and a column per category would be a migration per
   * tool group.
   */
  approvals: string | null;
  /** The library entry it was installed from (0.23.2); null for older or hand-made zones. */
  libraryEntryId?: string | null;
  /** The one chat it belongs to (a model asked side by side), in no list of zones until kept; null for your own. */
  chatId?: string | null;
  /**
   * Zone to answer with when this one's provider will not serve the request —
   * rate limited past its cooldown, host down, key rejected (0.14.1). Null for
   * none, which means such a failure ends the turn as it always did.
   */
  fallbackZoneId: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface Chat {
  id: string;
  title: string;
  zoneId: string | null;
  projectId: string | null;
  projectContextEnabled: boolean;
  /** Per-chat opt-in for project knowledge (RAG); offers the search_local_files tool. */
  knowledgeEnabled: boolean;
  /** Per-chat override for perspective execution; null = inherit global setting. */
  perspectiveMode: "sequential" | "parallel" | null;
  /** "columns" lays this chat's answers out side by side whatever `zoneLayout` says; null follows the setting. */
  zoneLayout?: "columns" | null;
  /** When true, the router picks the best zone per turn (Smart chat). */
  smartRouting: boolean;
  /** Set on chats created via "Branch from here" — the chat this forked from. */
  parentChatId: string | null;
  /** The parent message this branch was forked at. */
  branchedFromMessageId: string | null;
  /**
   * Set on subchats — the zone that spawned and drives this chat. A child chat
   * with this set is a subchat (vs. a branch, which sets branchedFromMessageId).
   * Subchats are observable but read-only from the user's perspective.
   */
  initiatedByZoneId: string | null;
  /**
   * Context compaction (0.9.3): the model's summary of this chat's older turns,
   * written by `compact_context`. Messages at or before `contextSummaryThrough`
   * are replaced by it in the history sent to the model — they are never deleted,
   * and the UI still shows the whole conversation.
   */
  contextSummary: string | null;
  contextSummaryThrough: number | null;
  /**
   * Plan mode (0.12.0). While on, every mutating tool is withheld from this
   * chat's requests — the model reads, asks, and proposes a plan the user edits
   * and approves. Either the user or the model can turn it on; only an approved
   * plan (or the user) turns it off.
   */
  planMode: boolean;
  /** A plan waits for approval, as the chat list read it; `pendingPlanByChat` is newer where it has the chat. */
  planWaiting?: boolean;
  /** A sub-agent's latest turn ended badly (the chat list only). */
  agentEnded?: "failed" | "stopped" | null;
  /** This chat's own `planEntry` (0.22.1), or null/absent to inherit the
   *  project's and then Settings → Runs → Plan mode. */
  planEntry?: PlanEntry | null;
  /**
   * This session's own spend ceiling in billed tokens (0.14.4), or null to use
   * the global default from Settings.
   *
   * `0` is a real value meaning *no limit* — which is why null, not zero, means
   * "not set". Raising the limit from the card in one chat writes it here, so
   * it applies to this session and no other; it is stored on the session root,
   * since spend is counted across a chat and every sub-agent under it.
   */
  spendLimit: number | null;
  /**
   * Rolling context limit in tokens (0.18), or null to use the global
   * `rollingContextTokens` default. `0` is off for this chat.
   */
  rollingContextTokens: number | null;
  /**
   * Chat lock (0.20): its own password (`chat`), the app password (`app`), or
   * none. Only the kind ever reaches the window. A branch or sub-agent chat is
   * also covered by its parent's lock — see `lockRoot` in `chatLock.ts`.
   */
  lockKind?: "chat" | "app" | null;
  createdAt: number;
  updatedAt: number;
  /** When it was pinned to the top of the sidebar's Recent list; null: it isn't. */
  pinnedAt?: number | null;
  /** When it was archived; null: it is in the lists (lib/archive.ts). */
  archivedAt?: number | null;
}

/** A prompt on a clock (0.18) — see `schedule.rs` and migration 048. */
/** A trigger (docs/TRIGGERS.md): a zone run that starts itself. */
export type TriggerKind = "folder" | "webhook" | "schedule" | "imap" | "gmail" | "calendar" | "github";
/** Only run a step if... (steps count the trigger's own run as 1; `step` defaults to the previous one). */
export type StepCondition = { type: "contains" | "notContains"; text: string; step?: number } | { type: "model"; question: string; step?: number };
/** What every step may say: its name, its lasting id (arrows, places and runs hold on to it), and what it follows: earlier
 * steps by number (0: what sets it off), of a split with the answer. No `after`: the step before it. */
interface StepAny { id?: string; name?: string; after?: { step: number; answer?: "yes" | "no" }[]; if?: StepCondition | null }
/** `split`: its `if` sends the run one of two ways. `ask` on a run: what it asks you before it starts. */
export type TriggerStep = StepAny & (
  | { type: "approval"; message?: string }
  | { type: "split" }
  | { type: "run"; zoneId?: string | null; prompt: string; retries?: number; ask?: string | null });
export interface Trigger {
  id: string;
  name: string;
  kind: TriggerKind;
  zoneId: string | null;
  projectId: string | null;
  /** What its own run does (step 1). Empty with steps: it has none, and they come straight after what sets it off. */
  prompt: string;
  /** What that run is called. */
  runName?: string | null;
  /** What it still needs before it can be turned on or run. Read-only. */
  missing?: string | null;
  config: Record<string, any>;
  /** Keys in `config` this kind does not read, each with the closest one it does. Read-only. */
  configWarnings?: string[];
  steps: TriggerStep[];
  enabled: boolean;
  maxPerHour: number;
  retries: number;
  backoffSeconds: number;
  dailyCapUsd: number | null;
  /** A run that a close, crash or restart cuts off goes on from its last finished step. */
  carryOn: boolean;
  /** How many of the things that happened while MultiZone was closed it runs for, newest first. 0: off. */
  catchUp: number;
  spentTodayUsd: number;
  /** Some of today's use has no price: it cost more than that, and the limit can't count the rest. */
  unpriced?: boolean;
  /** The automation whose daily cap what it spends counts towards, because that one's agent made it. Read-only. */
  countsTowards?: SharedCap;
  /** Webhooks: the path to POST to, token included. */
  hookPath?: string;
  hasPassword: boolean;
  nextRunAt: number | null;
  lastFiredAt: number | null;
  lastError: string | null;
  /** Its own run (step 1) goes into this chat; none: a new chat each time. */
  chatId?: string;
  /** Each run is given the end of this chat. */
  watchChatId?: string;
  /** Not an error: a time it skipped or waits at, a zone or chat that was deleted. Read-only, as are the next three. */
  notice?: string;
  createdByChatId?: string;
  /** It is one of `/api/schedules`: its prompt is sent as written. */
  asSchedule?: boolean;
  /** The goal whose check-ins it is. */
  goalId?: string;
  createdAt: number;
  updatedAt: number;
}
/** An automation's daily cap, and what was spent towards it today by all it holds. */
export interface SharedCap {
  id: string;
  name: string;
  dailyCapUsd: number;
  spentTodayUsd: number;
  unpriced?: boolean;
}
export interface TriggerInput {
  id?: string;
  name: string;
  kind: TriggerKind;
  zoneId?: string | null;
  projectId?: string | null;
  prompt: string;
  config: Record<string, any>;
  steps?: TriggerStep[];
  runName?: string | null;
  /** Save it, switched off, though something is still missing. */
  unfinished?: boolean;
  enabled?: boolean;
  maxPerHour?: number;
  retries?: number;
  backoffSeconds?: number;
  dailyCapUsd?: number | null;
  carryOn?: boolean;
  catchUp?: number;
  /** Left out: kept; empty: none. */
  chatId?: string;
  watchChatId?: string;
  password?: string;
  newToken?: boolean;
  /** The one it was read with: refused ("stale: …") when it was changed since. */
  updatedAt?: number;
}
export interface TriggerRun {
  id: string;
  /** Background jobs this ended run started that are still going, by the chat whose terminals hold them. */
  background?: { chatId: string; count: number }[];
  triggerId: string;
  triggerName: string;
  firedAt: number;
  source: string;
  event: Record<string, any>;
  /** One of its chats is locked and not open here: how it went, without what it read, wrote or asks. */
  locked?: boolean;
  /** Then: "Unlock its chat to see this", or which of its chats. */
  unlock?: string;
  status: "running" | "waiting" | "done" | "failed" | "rejected" | "skipped" | "stopped";
  step: number;
  chatId: string | null;
  output: string | null;
  error: string | null;
  costMicros: number;
  /** Some of what it used has no price, so `costMicros` is the least it cost. */
  unpriced?: boolean;
  steps: {
    type: string;
    /** The step's lasting id (none: "s" and its number). */
    id?: string;
    /** When you answered what it asked. */
    answeredAt?: number;
    /** "cut_off": MultiZone closed in the middle of something that can't simply be repeated, and it asks. "later": not come
     * to yet. "off": the run went the other way. "none": it has no run of its own. */
    status: string;
    /** At work, but it waits: for your answer to its model's question, or for the unlock of a chat (`queuedFor` says which). */
    waits?: boolean;
    /** A cut-off step whose half-done call can be run again. */
    canRepeat?: boolean;
    /** How often it went on after a close. */
    carried?: number;
    chatId?: string;
    message?: string;
    at: number;
    note?: string;
    output?: string;
    error?: string;
    costMicros?: number;
    unpriced?: boolean;
    retryAt?: number;
    attempts?: { chatId: string | null; error: string | null; costMicros: number }[];
    condition?: { type: string; text?: string; question?: string; step?: number; result: boolean } | null;
  }[];
  waitingFor?: string;
  /** Every step that waits on you: two paths can wait at once. */
  waiting?: { step: number; message: string; cutOff: boolean; canRepeat: boolean }[];
  /** "Waiting for <provider>" while the run's chat is queued behind other runs on that provider, or that it waits for its locked chat. */
  queuedFor?: string;
  finishedAt: number | null;
}
export interface GoogleStatus {
  configured: boolean;
  connected: boolean;
  signingIn: boolean;
  email?: string | null;
  services?: string[];
  /** gmail.compose was granted (the `googleDrafts` setting was on at the last Connect). */
  canDraft?: boolean;
  needsReconnect?: boolean;
  error?: string;
  /** Signed in, but macOS did not let the app read the sign-in: why. */
  unread?: string | null;
}

export interface ScheduledRun {
  id: string;
  name: string;
  prompt: string;
  /** `new_chat` or `chat` (append to `chatId`). */
  target: string;
  chatId: string | null;
  zoneId: string | null;
  projectId: string | null;
  /** A chat whose latest transcript each run is handed, for progress reports. */
  watchChatId: string | null;
  /** `once`, `interval`, `daily` or `weekly`. */
  repeat: string;
  intervalMinutes: number | null;
  /** Local `HH:MM`. */
  timeOfDay: string | null;
  /** JSON array, 0 = Sunday. */
  weekdays: string | null;
  nextRunAt: number | null;
  /** A one-time run's time, kept while it is switched off (`nextRunAt` is then null). */
  runAt?: number | null;
  enabled: boolean;
  lastRunAt: number | null;
  lastChatId: string | null;
  lastError: string | null;
  /** Not an error: a firing skipped because the last was still going (until the next firing), or a deleted zone (until edited). */
  notice: string | null;
  createdByChatId: string | null;
  /** The automation whose daily cap what it spends counts towards, because that one's agent made it. */
  countsTowards?: SharedCap;
  createdAt: number;
  updatedAt: number;
}

/** What creating or editing a scheduled run sends. */
export interface ScheduleInput {
  id?: string;
  name: string;
  prompt: string;
  target?: string;
  chatId?: string | null;
  zoneId?: string | null;
  projectId?: string | null;
  watchChatId?: string | null;
  repeat?: string;
  intervalMinutes?: number | null;
  timeOfDay?: string | null;
  weekdays?: number[];
  /** First (or only) firing for `once` and `interval`, epoch ms. */
  runAt?: number | null;
  enabled?: boolean;
}

/** Local dictation (0.18) — see `local_stt.rs`. */
export interface LocalSttModel {
  id: string;
  label: string;
  sizeBytes: number;
  multilingual: boolean;
  note: string;
  installed: boolean;
}
export interface LocalSttStatus {
  /** A prebuilt engine exists for this platform, or one is on PATH. */
  supported: boolean;
  engineInstalled: boolean;
  models: LocalSttModel[];
  runningModel: string | null;
  installing: boolean;
  /** The NVIDIA GPU found, when the GPU build can be offered (Windows). */
  gpu: string | null;
  gpuEngineInstalled: boolean;
  gpuEngineSize: number;
  /** Whether the running server actually got the GPU. */
  runningOnGpu: boolean | null;
}
export interface LocalSttProgress {
  /** `engine`, `gpu`, `model`, or `done`. */
  stage: string;
  received: number;
  total: number;
}

/** A note the model marked important in a rolling-context chat (0.18). */
export interface ContextPin {
  id: string;
  note: string;
  /** A tool result pinned with the note, if any. */
  messageId: string | null;
  createdAt: number;
}

/** One step of a plan (0.12.0). */
export interface PlanStep {
  /** Stable across edits and reorders, so live status can find its step. */
  id: string;
  /** What is being done, in a few words. */
  step: string;
  /** Why — the sentence that makes the step reviewable rather than a label. */
  intent?: string | null;
  /**
   * The specification, as Markdown (0.14.6). The approach and the rejected
   * alternatives, the concrete parameters, what goes wrong here. `step` is the
   * heading; this is the plan.
   */
  detail?: string | null;
  /** How anyone tells this step is genuinely finished rather than nominally. */
  acceptance?: string | null;
  /** The files this step expects to touch, as the model named them. */
  files: string[];
  risk: "low" | "medium" | "high";
  status: "pending" | "in_progress" | "done" | "skipped" | "failed";
  note?: string | null;
  /** Why a failed step failed — kept so the failure is readable afterwards. */
  error?: string | null;
}

/**
 * A plan the model proposed and the user approves, edits or turns down
 * (0.12.0). `steps` is the raw JSON blob as stored; use `parsePlanSteps`.
 */
export interface Plan {
  id: string;
  chatId: string;
  /** The participant that authored it — a sub-agent, or null for the primary. */
  zoneId: string | null;
  parentPlanId: string | null;
  title: string;
  goal: string | null;
  /**
   * Everything true of the plan before step 1 (0.14.6), as Markdown: the scope
   * decision made and the ones rejected, the assumptions, what the research
   * turned up, what is still open.
   */
  context?: string | null;
  /** Absolute path to the plan's Markdown document, when one was written. */
  docPath?: string | null;
  /** JSON-encoded array of PlanStep. */
  steps: string;
  /**
   * `drafting` is a plan being written a step at a time that the user has not
   * been shown; it becomes `draft` when `exit_plan_mode` files it.
   */
  status:
    | "drafting"
    | "draft"
    | "approved"
    | "executing"
    | "done"
    /** A turn ended with steps left: `paused` by itself or a failure (a reply carries on), `stopped` by Stop (waits for Continue). */
    | "paused"
    | "stopped"
    | "rejected"
    /** "Discard plan": the user's "never mind"; ends the revision chain. */
    | "discarded"
    | "superseded";
  /** True when the user changed the steps before approving. */
  editedByUser: boolean;
  /** The user asked the run to finish the current step and stop (0.12.1). */
  stopRequested: boolean;
  createdAt: number;
  updatedAt: number;
  approvedAt: number | null;
  /** "message" when the user's reply ("looks good, go ahead") approved it
   *  (0.22.1); null for the button or the API route. */
  approvedVia?: string | null;
}

/**
 * One row of the session event log (0.12.2) — the ordered record of what an
 * agent actually did, including the parts the transcript never held (an
 * approval declined, a zone switched mid-turn, a turn that died on an error).
 */
export interface SessionEvent {
  id: string;
  chatId: string;
  /** Groups every event of one turn, matching the checkpoints' turn id. */
  turnId: string | null;
  /** The participant — a sub-agent or perspective zone, null for the primary. */
  zoneId: string | null;
  kind: string;
  /** The line to show; written for a person at the time it happened. */
  label: string;
  /** JSON blob with whatever the kind carries. */
  detail: string | null;
  createdAt: number;
}

export function parsePlanSteps(plan: Pick<Plan, "steps">): PlanStep[] {
  try {
    const parsed = JSON.parse(plan.steps);
    return Array.isArray(parsed) ? (parsed as PlanStep[]) : [];
  } catch {
    return [];
  }
}

export interface Project {
  id: string;
  name: string;
  icon: string | null;
  accentColor: string | null;
  defaultZoneId: string | null;
  contextSnippet: string | null;
  /** Local filesystem directory the project is rooted at; scopes filesystem tools. */
  directory: string | null;
  /** When true, new chats in this project start with project context enabled. */
  defaultContextEnabled: boolean;
  /**
   * Commands run in the project directory once a turn's edits have landed
   * (0.14.5), their output handed back to the model before it answers.
   *
   * Null or empty means none, and none are inferred: guessing `npm test` in a
   * repository whose dependencies were never installed produces a confident
   * failure about the wrong thing.
   */
  lintCommand: string | null;
  testCommand: string | null;
  /** Knowledge (RAG) embedding config, bound to the index. Provider+model define
   * the vector space; changing either forces a re-index. Null until configured. */
  kbProviderId: string | null;
  kbEmbeddingModel: string | null;
  kbDimensions: number | null;
  kbIndexedAt: number | null;
  /** Per-project override for the knowledge default in new chats. Null = inherit
   * the global `knowledgeDefaultEnabled` setting. */
  kbDefaultEnabled: boolean | null;
  /** Study mode: chats answer only from the project's sources, and get the
   * flashcard and quiz tools. */
  studyMode: boolean;
  /**
   * Approval overrides for every chat in the project (0.20.0), as a JSON
   * `ApprovalPolicy` plus an optional `planEntry`, or null to inherit. Layered
   * between Settings → Approvals and the zone's own.
   */
  approvals: string | null;
  /** Session token ceiling for chats here with none of their own; 0 = unmetered,
   * null = the global default. */
  spendLimit: number | null;
  /** The reviewer for chats here (0.24), a JSON `ReviewSetting`, or null to
   * follow app_settings `reviewDefault`. */
  review: string | null;
  createdAt: number;
  updatedAt: number;
  /** When it was archived; null: it is in the lists (lib/archive.ts). */
  archivedAt?: number | null;
}

/** An icon a model drew as SVG, offered in the icon picker under "Generated". */
export interface GeneratedIcon {
  id: string;
  name: string;
  svg: string;
  createdAt: number;
}

// ─── Study mode ──────────────────────────────────────────────────────────────

/** One generated deck, quiz or cheat sheet, with its counts. */
export interface StudySet {
  id: string;
  projectId: string;
  chatId: string | null;
  /** `scratchpad`: the project's one drawing page (see `getStudyScratchpad`). */
  kind: "flashcards" | "quiz" | "probe" | "cheatsheet" | "scratchpad";
  title: string;
  createdAt: number;
  /** Cards in a deck, questions in a quiz. */
  itemCount: number;
  /** Cards due now (decks). */
  dueCount: number;
  /** Questions answered at least once, and right on the latest try (quizzes). */
  answered: number;
  correct: number;
}

export interface StudyCard {
  id: string;
  setId: string;
  ordinal: number;
  front: string;
  back: string;
  source: string | null;
  ease: number;
  intervalDays: number;
  repetitions: number;
  lapses: number;
  dueAt: number;
  lastReviewedAt: number | null;
}

export interface StudyQuestion {
  id: string;
  setId: string;
  ordinal: number;
  question: string;
  options: string[];
  answerIndex: number;
  explanation: string | null;
  source: string | null;
  lastChoice: number | null;
  attempts: number;
  wrong: number;
  /** A level check's topic and difficulty (1 basic, 2 working, 3 deep). */
  topic: string | null;
  difficulty: number | null;
}

/** Where a level check ("Find my level") stands. See `GET /api/study/sets/:id/probe`. */
export interface StudyProbe {
  setId: string;
  title: string;
  /** In teaching order, foundations first. `edge`: some answers right, some wrong. `requires`: the topics
   *  to know first. `reviewAt`: a known topic's next spaced review (ms); `due` once it has come. */
  topics: {
    name: string;
    status: "known" | "edge" | "unknown" | "untested";
    asked: number;
    right: number;
    requires: string[];
    reviewAt: number | null;
    due: boolean;
  }[];
  asked: number;
  /** The question to ask now, without its answer. */
  next: { id: string; question: string; options: string[]; topic: string; difficulty: number } | null;
  done: boolean;
  /** The curriculum as Mermaid, each topic marked by what the check found. */
  curriculum: string;
  /** "Teach next": a known topic due for review first (`review`), else the first topic not known whose
   *  prerequisites are known, as the message and its hidden instructions. */
  teach: StudyTeachStep | null;
}

export interface StudyTeachStep {
  topic: string;
  text: string;
  instructions: string;
  review: boolean;
}

export interface StudySetDetail {
  set: StudySet;
  cards: StudyCard[];
  questions: StudyQuestion[];
  /** A cheat sheet's Markdown and when it last changed (cheat sheets only). */
  body: string | null;
  updatedAt: number | null;
}

export interface StudyOverview {
  projectId: string;
  indexed: boolean;
  dueCount: number;
  cardCount: number;
  nextDueAt: number | null;
  sets: StudySet[];
  /** Each indexed source, studied once a card or question names it or an answer cites it. */
  sources: SourceCoverage[];
  /** Level checks with known topics due for a spaced review, and the review turn to send to their chat. */
  reviews: { setId: string; chatId: string | null; topics: string[]; step: StudyTeachStep }[];
  /** When the next topic not yet due comes due. */
  nextReviewAt: number | null;
}

export interface SourceCoverage {
  path: string;
  /** Cards and quiz questions made from it. */
  items: number;
  /** Answers that cited it. */
  cited: number;
  studied: boolean;
}

export type StudyGrade = "again" | "hard" | "good" | "easy";

export interface StudyAnswerResult {
  correct: boolean;
  answerIndex: number;
  explanation: string | null;
  source: string | null;
}

/** A document in a project's knowledge index. */
export interface KbDocument {
  id: string;
  path: string;
  title: string;
  chunkCount: number;
  status: string;
  error: string | null;
  indexedAt: number;
}

export interface KnowledgeStatus {
  documentCount: number;
  chunkCount: number;
  /** An index run is going or queued: the counts are still growing. */
  indexing?: boolean;
}

/** The default embedding config + global-KB index status (Settings → Knowledge). */
export interface GlobalKbView {
  providerId: string | null;
  embeddingModel: string | null;
  /** The app's default directory — the global KB's source. */
  directory: string | null;
  indexedAt: number | null;
  dimensions: number | null;
  documentCount: number;
  chunkCount: number;
  indexing?: boolean;
}

/** Result of (re)indexing a project's directory. */
export interface IndexSummary {
  indexed: number;
  unchanged: number;
  removed: number;
  failed: number;
  totalChunks: number;
  dimensions: number | null;
  errors: string[];
}

export interface Tag {
  id: string;
  name: string;
  color: string | null;
  contextSnippet: string | null;
  createdAt: number;
  updatedAt: number;
}

/** A perspective zone assigned to a chat (beyond the primary zone). */
export interface ChatZone {
  chatId: string;
  zoneId: string;
}

/**
 * A node in a chat's sub-agent call tree (0.6.1 stack tracer). One per subchat
 * descended from the root chat. `zoneId` is the answering sub-agent;
 * `initiatedByZoneId` is the zone that spawned it; nesting is reconstructed via
 * `parentChatId`. `messageCount` is the subchat's user/assistant turn count.
 */
export interface SubchatNode {
  id: string;
  title: string;
  zoneId: string | null;
  initiatedByZoneId: string | null;
  parentChatId: string | null;
  messageCount: number;
  /** Turns of this subchat that loop detection stopped (0.14.1). */
  runawayCount: number;
  createdAt: number;
}

/**
 * A portable zone preset in the on-disk zone library. Provider/model are not
 * bound — installing resolves them from the user's settings. `curated` entries
 * ship with the app; the rest are user "Save to library" snapshots.
 */
export interface LibraryEntry {
  /** The zone's approval rules as JSON (CN, CH 1); absent in entries saved before 0.23.3. */
  approvals?: string | null;
  id: string;
  name: string;
  curated: boolean;
  icon: string | null;
  accentColor: string | null;
  model: string | null;
  systemPrompt: string | null;
  /** null = installs with no temperature set, so the provider's default applies. */
  temperature: number | null;
  maxTokens: number | null;
  topP: number | null;
  /** JSON array string of tool ids. */
  toolsEnabled: string;
  /** JSON object string of per-tool config. */
  toolConfig: string;
  thinkingEnabled: boolean;
  /** Missing in older library files; medium. */
  thinkingEffort?: ThinkingEffort;
  includeThinkingInContext: boolean;
  /** Response Leader preset — installs as a sub-agent-coordinating zone. */
  isLeader: boolean;
  description: string | null;
  /** Library-detail metadata (cosmetic). */
  author: string | null;
  source: string | null;
  version: string | null;
  examples: string[];
  /** True for shipped MultiZone presets; false for user imports/snapshots. */
  curatedTeam: boolean;
  /**
   * Name of the multi-zone team this preset belongs to, when it only works as
   * part of a set (a Response Leader plus its specialists). The library groups
   * these and installs them together. Null for a stand-alone zone.
   */
  team: string | null;
  createdAt: number;
  /** Saved from a zone on this computer: it keeps its own rules. Never set on an import. */
  savedHere?: boolean;
  /** What to say before installing one from elsewhere, as a pack's preview does (the backend's, on every read). */
  runsCode?: string[];
  /** All it says and sets, whole, to read before installing it (the backend's, on every read). */
  texts?: import("./itemTexts").ItemText[];
}

/** Joined tag info + per-chat context toggle returned by get_chat_tags. */
export interface ChatTagEntry {
  tagId: string;
  name: string;
  color: string | null;
  contextSnippet: string | null;
  contextEnabled: boolean;
}

/** Flat chat↔tag link for the sidebar (all chats' tags in one fetch). */
export interface ChatTagLink {
  chatId: string;
  tagId: string;
  name: string;
  color: string | null;
}

/**
 * A global, on-demand instruction set (Anthropic Agent Skills model). Every
 * enabled skill's name + description is offered to agents that have the skills
 * tool; the agent loads `content` on demand via `load_skill`.
 */
export interface Skill {
  id: string;
  name: string;
  description: string | null;
  content: string;
  /** When true, the skill appears in the catalog offered to agents. */
  enabled: boolean;
  /**
   * Id of the zone that wrote this skill itself via `create_skill` (0.9.2), or
   * null when you wrote it. Self-authored skills arrive disabled and stay out of
   * every agent's catalog until reviewed and enabled.
   */
  authoredByZoneId: string | null;
  createdAt: number;
  updatedAt: number;
}

/**
 * A folder-backed skill discovered on disk (0.9.9) — the multi-file format the
 * wider agent-skill ecosystem publishes in (Anthropic Agent Skills, impeccable,
 * HyperFrames): a directory with `SKILL.md` plus reference pages and scripts.
 *
 * Unlike a {@link Skill}, this is not a DB row and is not editable here: the
 * installer owns the tree and its own `update` command overwrites it. All the
 * app stores is whether it is switched on (`disabledSkillPacks` in settings).
 */
export interface SkillPack {
  name: string;
  description: string;
  /** Absolute path of the skill's own folder (the one holding SKILL.md). */
  dir: string;
  /** The scanned root it was found under. */
  root: string;
  /** Whether the folder holds more than SKILL.md. */
  multiFile: boolean;
  /**
   * Files in the tree. Only filled by `listSkillPacks` (counting means walking
   * the folder, which is skipped on the per-message catalog path).
   */
  fileCount: number | null;
  enabled: boolean;
}

/** A registered MCP (Model Context Protocol) server. */
export interface McpServer {
  id: string;
  name: string;
  /** "stdio" (spawn a command) or "sse" (connect to a URL). */
  transport: "stdio" | "sse";
  /** stdio: command line to run. */
  command: string | null;
  /** sse: endpoint URL. */
  url: string | null;
  /** stdio: JSON object string of env vars. */
  env: string | null;
  /** sse/http: JSON object string of headers — where `Authorization` lives. */
  headers: string | null;
  /** The catalog entry this was installed from, if it wasn't typed in by hand. */
  catalogId: string | null;
  enabled: boolean;
  createdAt: number;
  updatedAt: number;
}

/** One value a connector needs from the user: an env var or an HTTP header. */
export interface ConnectorField {
  key: string;
  label: string;
  description?: string | null;
  /** The page this value comes from — the most useful line in the form. */
  credentialUrl?: string | null;
  required?: boolean;
  secret?: boolean;
  /** `Bearer {value}` — the user pastes a token, not a header. */
  template?: string | null;
  default?: string | null;
}

/** A curated MCP server: everything but the credential. */
export interface ConnectorEntry {
  id: string;
  name: string;
  description: string;
  category?: string | null;
  transport: "stdio" | "sse";
  command?: string | null;
  url?: string | null;
  env?: ConnectorField[];
  headers?: ConnectorField[];
  prerequisites?: string[];
  docsUrl?: string | null;
  /** Shipped with the app, so it cannot be deleted — only overridden. */
  curated?: boolean;
  source?: string | null;
}

export interface ConnectorCatalog {
  entries: ConnectorEntry[];
  /** catalogId → the id of the server installed from it. */
  installed: Record<string, string>;
  /** Earlier imports not listed, because each has the id or name of one that comes with the app (`shipped`). */
  leftOut?: { id: string; name: string; shipped: string }[];
}

/** One question a diagnosis answered. */
export interface McpCheck {
  name: string;
  ok: boolean;
  detail: string;
}

/** Why a server isn't working — the first failing check, and what to do. */
export interface McpDiagnosis {
  serverId: string;
  ok: boolean;
  summary: string;
  checks: McpCheck[];
  nextStep?: string | null;
  docsUrl?: string | null;
}

/** A tool advertised by an MCP server, with a user-assigned danger level. */
export interface McpTool {
  id: string;
  serverId: string;
  name: string;
  description: string | null;
  /** JSON-schema string for the tool's input. */
  inputSchema: string | null;
  /** 0 safe / 1 moderate / 2 dangerous. */
  dangerLevel: number;
  createdAt: number;
  updatedAt: number;
}

/** Runtime connection status for an MCP server (not persisted). */
export interface McpServerStatus {
  state: "connected" | "connecting" | "error" | "disconnected";
  error?: string;
}

/** A server plus its persisted tools and live status — Settings → MCP shape. */
export interface McpServerView extends McpServer {
  tools: McpTool[];
  status: McpServerStatus;
  /** Whether its command may run: "pending" until approved, and again after any edit. */
  trust: McpServerTrust;
  /** Its `approvals.mcpAllow` entry, `<id>@<pin>`: any edit to the server changes it. */
  toolRule: string;
  /** Tools that say something else than when you last agreed to them → what they said then. They ask until `keepMcpTools`. */
  changedTools?: Record<string, Pick<McpTool, "description" | "inputSchema">>;
  /** What the tools say now, for `keepMcpTools`. */
  toolsFingerprint?: string;
}

export interface McpServerTrust {
  /** "needsComputer": it starts a program and this app is a phone on its own. */
  state: "trusted" | "pending" | "notNeeded" | "needsComputer";
  fingerprint: string | null;
  program: string | null;
  args: string[];
  /** Names only; the values are part of what is approved but never shown. */
  envKeys: string[];
  /** Who approved the command as it is now (trusted only). */
  reviewedBy: "you" | "claude" | null;
  /** Claude's one-line reason about this exact command: why it approved, or why it asks. */
  reason: string | null;
}

/**
 * The per-zone enable id for an MCP tool: `mcp__<shortServerId>__<tool>`, where
 * shortServerId is the first 8 hex chars of the server's UUID (dashes stripped).
 * Mirrors the Rust `mcp::qualified_name`.
 */
export function mcpToolEnableId(serverId: string, toolName: string): string {
  const short = serverId.replace(/-/g, "").slice(0, 8);
  return `mcp__${short}__${toolName}`;
}

/** A model-managed long-term memory entry. */
export interface Memory {
  id: string;
  /** "global" (shown as App: every chat) | "project" | "chat" */
  scope: "global" | "project" | "chat";
  /** Owning project/chat id; null for global. */
  scopeId: string | null;
  content: string;
  createdAt: number;
  updatedAt: number;
  /** On a topic: when a fact last moved out of it or was deleted; later than
   *  updatedAt means its summary is stale. */
  contentsChangedAt?: number | null;
  /** Carried every turn instead of recalled by relevance (0.22). */
  pinned: boolean;
  /** "user" when the user stated it or typed it in; "model" (or null, before
   *  0.22) when the model inferred it. */
  source: "user" | "model" | null;
  /** The chat it was remembered in, if any: hidden while that chat is locked. */
  originChatId?: string | null;
  /** The topic it sits under, in the same scope; null at the top level. */
  parentId?: string | null;
  /** Set on a topic, whose `content` is then its summary. */
  title?: string | null;
  /** A fact's 1–3 word short title, when one was given. */
  label?: string | null;
  /** The title listings derive from the content when no label was given (not stored). */
  autoLabel?: string | null;
}

/** What a turn in a chat carries from memory (`recall_memories`). */
export interface MemoryRecall {
  query: string;
  budget: number;
  pinnedTokens: number;
  recalledTokens: number;
  pinned: (Memory & { tokens: number })[];
  recalled: (Memory & { tokens: number })[];
  leftOut: number;
}

export type Role = "user" | "assistant" | "tool" | "system";

export interface Message {
  id: string;
  chatId: string;
  role: Role;
  /** JSON-encoded ContentPart[] */
  content: string;
  /** JSON-encoded ToolCall[] */
  toolCalls: string | null;
  toolCallId: string | null;
  /** Raw reasoning text from the model, if any. */
  reasoning: string | null;
  /** Set for perspective assistant messages; null for primary conversation messages. */
  zoneId: string | null;
  /** Zone that answered this primary assistant turn. Null for user/tool messages. */
  activeZoneId: string | null;
  /** True when the user hand-edited this message's content after it was saved. */
  edited: boolean;
  createdAt: number;
  /** Set on a zone's answer to another zone's `ask_zone`: `<asking zone id>.<unique>`. */
  consultId?: string | null;
  /** The user asked for sub-agents on this message (`/agents`, taken out of the text, 0.24). */
  agentsAsked?: boolean;
  /** A guest's name on their message in a shared chat (docs/LIVE_SHARING.md); null is you. */
  author?: string | null;
  /** That guest's id (two may share a name) and the icon they picked (lib/guestIcons.ts). */
  authorId?: string | null;
  authorIcon?: string | null;
  /** JSON list of the ids of the memories recalled for this answer. */
  recalledMemories?: string | null;
}

export type ContentPart =
  | { type: "text"; text: string }
  | { type: "image_url"; image_url: { url: string; detail?: string } }
  | { type: "hidden_text"; text: string }
  | { type: "hidden_image"; image_url: { url: string; detail?: string } }
  /** A recording sent as sound, to a model that hears (0.18.1). `data` is bare base64. */
  | { type: "input_audio"; input_audio: { data: string; format: string } }
  /** A clip sent as video, to a model that watches (0.18.1). */
  | { type: "video_url"; video_url: { url: string } };

export interface ToolCall {
  id: string;
  callType: string;
  function: { name: string; arguments: string };
}

export interface Attachment {
  id: string;
  messageId: string | null;
  chatId: string | null;
  fileName: string;
  fileType: "image" | "pdf" | "text" | "other";
  storagePath: string;
  content: string | null;
  pageCount: number | null;
  createdAt: number;
}

export type InputPart =
  | { type: "text"; text: string }
  | { type: "image"; data_url: string }
  | { type: "hidden_text"; text: string }
  | { type: "hidden_image"; data_url: string }
  | { type: "audio"; data: string; format: string }
  | { type: "video"; data_url: string };

/**
 * What kind of work a tool does, from the user's point of view — a different
 * axis from how dangerous it is (0.14.2). `delete_file` and `bash` are
 * both dangerous and belong in different categories: letting an agent edit a
 * repo is not agreeing to let it run anything.
 */
export type ApprovalCategory =
  | "read"
  | "edit"
  | "shell"
  | "web"
  | "mcp"
  | "spawn"
  | "state"
  | "submit";

/**
 * An approval policy, global or per zone. Every field optional-by-omission:
 * a category that is absent inherits, and a zone's lists are added to the
 * global ones rather than replacing them — a deny list that can be dropped by
 * configuring something else is not a deny list.
 */
export interface ApprovalPolicy {
  /** true = auto-approve, false = always ask, absent = inherit. */
  categories: Partial<Record<ApprovalCategory, boolean>>;
  /** Command prefixes that run without asking. */
  shellAllow: string[];
  /** Command prefixes that are refused outright. */
  shellDeny: string[];
  /**
   * Paths an edit may touch without being asked about (0.14.5). `{project}`
   * stands for the chat's own working directory.
   *
   * Unlike `shellAllow`, a non-empty list here is a *boundary*: an edit outside
   * every entry is asked about even when the edit category is auto-approved,
   * because being asked about exactly those is the reason to draw one.
   */
  editAllow: string[];
  /** Paths an edit is refused outright, longest match winning over `editAllow`. */
  editDeny: string[];
  /** A project's override of the global `planEntry` setting (0.20.0); read
   * from project policies only. Absent = inherit. */
  planEntry?: PlanEntry;
  /** Overrides the global `competeAutoPick` (0.23.3). Absent = inherit. */
  competeAutoPick?: boolean;
  /** MCP servers whose tools run without asking, as `McpServerView.toolRule`
   *  (`<id>@<pin>`): an edit to the server asks again. Global settings only. */
  mcpAllow?: string[];
  /** MCP server ids whose tools are refused. */
  mcpDeny?: string[];
}

export type PlanEntry = "auto" | "ask" | "manual";

/** A zone whose provider stopped answering, and the zone answering for it
 *  until a background probe finds it back (0.22, `fallback.rs`). */
export interface ZoneFallback {
  zoneId: string;
  zoneName: string;
  fallbackZoneId: string;
  fallbackName: string;
  since: number;
  error: string;
  probes: number;
  lastProbeAt: number | null;
  lastProbeError: string | null;
  nextProbeAt: number;
}

/** Stream event payloads emitted by the backend over the `stream` event. */
export type StreamEvent =
  | { type: "user_message_saved"; message: Message }
  | { type: "assistant_start"; messageId: string; draft?: boolean }
  /** `at`: how much of the answer came before it (none from an older version). */
  | { type: "token"; delta: string; at?: number }
  | { type: "thinking_token"; delta: string; at?: number }
  | { type: "tool_call_start"; index: number; id: string; name: string }
  | { type: "tool_call_args_delta"; index: number; delta: string }
  | { type: "routing_started" }
  | { type: "routing_done"; zoneId: string; zoneName: string }
  | { type: "tool_approval_required"; index: number; name: string; arguments: string; diff: FileDiff | null; requestedAt: number }
  | { type: "question_asked"; id: string; questions: AskedQuestion[] }
  | { type: "tool_call_executing"; index: number; name: string }
  | { type: "tool_call_result"; index: number; name: string; result: string }
  /** Done, while one before it still runs: its result follows in the model's order. */
  | { type: "tool_call_ready"; id: string }
  | { type: "tool_message_saved"; message: Message }
  | { type: "assistant_saved"; message: Message }
  /** An answer is made again and its turn has begun: the old one is gone. */
  | { type: "answer_removed"; ids: string[] }
  | { type: "steer_delivered"; id: string; message: Message }
  | { type: "pending_cleared"; ids: string[] }
  | { type: "pending_queued"; id: string; text: string; mode?: "steer" | "next" } & MessagePick
  | { type: "pending_held"; items: ({ id: string; text: string } & MessagePick)[] }
  | { type: "cancelled" }
  /**
   * The provider was busy and the request is being retried after a wait.
   * Emitted once a second while that wait runs; `secondsLeft` counts down to 0.
   * The turn's stop button ends it. `attempt` 0: the server is still loading the
   * model, and none of the tries is spent.
   */
  | { type: "retrying"; attempt: number; max: number; secondsLeft: number }
  /** An unattended run waits for its provider's free slot; `provider: null` once it has one. */
  | { type: "queued"; provider: string | null }
  /** Loop detection stopped the run (0.14.1); one tool-free step still follows. */
  | { type: "runaway"; kind: "repeat" | "stuck_error" | "oscillation" | "handoff"; label: string }
  /** A one-line aside (0.23.8): the working folder couldn't be read in time (macOS may be asking). */
  | { type: "notice"; text: string }
  /**
   * The session spend limit stopped the run (0.14.3). A hard stop: no further
   * request is made, in this chat or any other in the session, until the limit
   * is raised or removed.
   */
  | { type: "spend_limit"; spent: number; cap: number; midTurn: boolean }
  | { type: "done" }
  /** The finished turn's changed files were recorded (0.22.1); sent after `done`. */
  | { type: "files_changed"; count: number }
  /** A research run moved (0.22.x): taken, charged, noted, answered or stopped. */
  | { type: "research"; run: ResearchRun }
  /** A compete run moved (0.23.3): armed, a candidate's progress, ranked, picked or stopped. */
  | { type: "compete"; run: CompeteRun }
  /** A review of a response moved (0.24): started, or finished with its findings. */
  | { type: "review"; review: Review }
  | { type: "error"; message: string };

/** One labelled component of a chat's fixed per-turn cost. */
export interface OverheadPart {
  label: string;
  tokens: number;
  /** What it is made of — each tool of a tool group (0.18.1). */
  parts?: OverheadPart[];
}

/** One chat's share of a sub-agent session's context (see commands::usage). */
export interface AgentUsage {
  chatId: string;
  title: string;
  zoneName: string | null;
  isCurrent: boolean;
  /** Subchat levels below the session root; 0 for the root itself. */
  depth: number;
  messages: number;
  inputTokens: number;
  outputTokens: number;
  /** Conversation only, less `trimmedTokens`: drops after a compaction, as the meter does. */
  messageTokens: number;
  /** System prompt: zone prompt, skills catalog, memories, project/tag context. */
  systemTokens: number;
  /** Tool schemas sent alongside it. */
  toolsTokens: number;
  toolCount: number;
  /** systemTokens + toolsTokens — what a turn costs before anyone speaks. */
  overheadTokens: number;
  /** The system prompt by what put each piece there, largest first. */
  overheadParts: OverheadPart[];
  /** The tool schemas by the group that put them there, largest first. */
  toolParts: OverheadPart[];
  /**
   * What smart compaction and rolling context take out of the next request
   * (0.18). Already subtracted from `totalTokens`; the meter subtracts it from
   * its live estimate of the conversation.
   */
  trimmedTokens: number;
  /** The model this chat's turns go to, when its zone resolves. */
  model: string | null;
  /** How much that model can carry, when anything knows (0.17.9). */
  contextWindow: ContextWindow | null;
  totalTokens: number;
  /** What this chat has actually sent, measured on the requests themselves. */
  spent: SpentUsage;
}

/**
 * Tokens actually sent and received, accumulated one request at a time.
 *
 * Not the same quantity as the context figures above, and the difference is
 * large: every step of an agentic turn re-sends the whole context, so a chat
 * carrying 50k over ten steps has spent 500k. The context number answers "will
 * this fit in the window"; this one answers "what did it cost".
 */
export interface SpentUsage {
  /** API calls, not turns — one turn is many. */
  requests: number;
  /** How many of those carried the provider's own counts rather than our
   *  estimate. Below `requests` means the totals are partly estimated. */
  reportedRequests: number;
  inputTokens: number;
  /** Of `inputTokens`, the part served from the provider's prompt cache, which
   *  bills at a fraction of the rate. */
  cachedInputTokens: number;
  outputTokens: number;
  totalTokens: number;
  /** The most recent request's size — what the next one will carry. */
  lastInputTokens: number;
}

/**
 * Everything the app has ever sent, across every chat.
 *
 * Session spend answers "what is this conversation costing"; this answers "what
 * has all of it cost", which is the question the provider's monthly bill asks
 * and which no per-chat figure could be added up into by hand. Counted from the
 * request ledger, so a deleted chat's spend stays in the total.
 *
 * A standing figure about the install rather than about a conversation, so it
 * lives in Settings → Data, not in the chat header's context meter.
 */
export interface LifetimeUsage {
  /** Chats that have ever sent a request, including since-deleted ones. */
  chats: number;
  /** Of `chats`, the ones since deleted; their spend stays in the totals. */
  deletedChats: number;
  spent: SpentUsage;
  /** Input written to the prompt cache, all time, and of it the part kept an hour.
   *  Counts chats recorded since 0.23.2 (migration 082); null when none has any. */
  cacheWriteTokens: number | null;
  cacheWrite1hTokens: number | null;
}

/** Context carried by every chat in one sub-agent family. */
/** A model's context ceiling and where the figure came from. */
export interface ContextWindow {
  tokens: number;
  source: "provider" | "ollama" | "lmstudio" | "koboldcpp" | "catalog" | "heuristic";
}

export interface SessionUsage {
  rootChatId: string;
  /** Root first, then descendants in creation order. */
  agents: AgentUsage[];
  inputTokens: number;
  outputTokens: number;
  overheadTokens: number;
  totalTokens: number;
  /** Every member's spend added up — the figure a provider's dashboard shows. */
  spent: SpentUsage;
}

/** How a message queued mid-turn reaches the model (see commands::pending). */
export type PendingMode = "steer" | "next";

/** A message the user sent while a turn was still running, not yet delivered. */
/** The zone and model picked for one message alone; the chat's own when absent. */
export interface MessagePick {
  zoneId?: string;
  model?: string;
}

export interface PendingMessage extends MessagePick {
  id: string;
  text: string;
  mode: PendingMode;
  /** Left behind by a stopped or failed turn: offered as Send now / Discard, not sent on its own. */
  held?: boolean;
}

export interface StreamEnvelope {
  chatId: string;
  /** Present when this event belongs to a perspective zone's stream. */
  perspectiveZoneId?: string;
  event: StreamEvent;
}

export interface AppSettings {
  /** Which key combination triggers a send. */
  sendKey: "enter" | "ctrl_enter";
  /**
   * Where a chat opens when clicked in the sidebar, search or the palette, and
   * where New chat puts its screen (0.21.0): "tab" adds a tab (a chat already
   * open is brought forward instead); "replace" swaps out the chat on screen,
   * as before 0.21.0. Anything else reads as "tab".
   */
  chatClickOpens: "tab" | "replace";
  /**
   * Where jumping to a message search result opens it (0.22): "tab" always
   * adds a tab, so the chat on screen is never swapped out from under the
   * search; "click" follows `chatClickOpens`, as before 0.22. Anything else
   * reads as "tab".
   */
  searchJumpOpens: "tab" | "click";
  /**
   * Where Settings opens (0.21): the dialog, as always, or a tab in the main
   * column that docks, splits and floats like any other. While a Settings tab
   * is open every way in goes to it, whichever this says; a phone keeps the
   * dialog. Anything else reads as "dialog".
   */
  settingsOpenIn: "dialog" | "tab";
  /** As the window changes size the sidebar and the workspace keep their width ("steady"), or their share of it ("share"). */
  sideColumns: "steady" | "share";
  /**
   * Where a turn's changed files are listed (0.22.1): one collapsed dropdown
   * at the end of the turn, or under the tool call that made each change (a
   * change no tool can be credited with stays in the end-of-turn dropdown).
   * Anything else reads as "dropdown".
   */
  changedFilesShow: "dropdown" | "tool";
  /**
   * The quick assistant (0.22.2): a system-wide shortcut opens a small window
   * on the base zone. On by default; `quickShortcut` is the accelerator
   * (`Alt+Space`, `CmdOrCtrl+Shift+K`, …), applied as soon as it is saved.
   */
  quickAssistant: boolean;
  quickShortcut: string;
  /**
   * Deep research (0.22.x): the budget `/research` gives one agent — searches,
   * page reads — and how much of each page reaches the model.
   */
  /** "auto": the agent sets its own budget under a ceiling of 20 searches / 15 pages; "fixed": the two numbers below. */
  researchBudget: "auto" | "fixed";
  researchSearches: number;
  researchFetches: number;
  researchExcerptChars: number;
  /** Team research (0.23.3): `/research` splits the question across 2-4 sub-agents on the same budget. Off: one agent. */
  researchTeam: boolean;
  /**
   * The budget is a requirement (4 Dec review): a run answers only after every search and page read, unless a
   * safety valve ends it early (searches finding nothing new, no progress, 8 answers sent back, the step limit).
   * Off: the budget is a ceiling and the agent may answer sooner.
   */
  researchRequirement: boolean;
  /** Automatically generate a chat title after the first assistant response. */
  autoTitle: boolean;
  /** Start thinking/reasoning blocks expanded instead of collapsed. */
  expandThinkingByDefault: boolean;
  /**
   * Collapse a turn's thinking and tool steps into a single compact activity
   * rail instead of stacking one card per step. The rail names whatever the
   * model is doing right now ("Reading file · notes.md") and expands to the
   * full per-step cards on click. Results people actually asked for — plans,
   * diagrams, plots, presented files, questions — are lifted out of the rail
   * and stay visible either way. On by default: the step-by-step trace is a
   * power-user view, not the answer.
   */
  compactSteps: boolean;
  /** Base font size for message text (px). */
  fontSize: number;
  /**
   * Base font size for the interface itself (px, default 16). Sets the root
   * font size, so every rem-based size in the UI — text and spacing — scales
   * with it.
   */
  uiFontSize: number;
  /**
   * The interface and message text at the size that suits the screen the
   * window is on (lib/uiScale.ts), whatever the two sizes say. Off: the two
   * sizes. A stored row without it follows the screen unless it holds a size
   * other than 16 or 14.
   */
  uiSizeAuto: boolean;
  /** When true, the interface size follows the message size. */
  fontSizeLinked: boolean;
  /** Font family for message text. Empty string = Inter (default). */
  fontFamily: string;
  /**
   * Fallback filesystem directory when a chat has no project with a directory
   * set. Defaulted to the OS Downloads folder on first run (see App.tsx) so the
   * file tools work out of the box; machine-local, so never exported.
   */
  defaultDirectory: string;
  /** Set once the one-time starter-zone seeding has run, so it never repeats. */
  seededStarterZones: boolean;
  /** Set once the curated zone library has been written to disk, so it never repeats. */
  seededLibrary: boolean;
  /** Highest curated-library version seeded to disk; re-seeds when the shipped set grows. */
  libraryCuratedVersion: number;
  /** Zone-library cards shown per page. One of 6 / 9 / 12 / 15 / 30. */
  zoneLibraryPageSize: number;
  /** When true, the embedded local HTTP API server runs. */
  apiEnabled: boolean;
  /** Port the API server binds to. */
  apiPort: number;
  /** Bearer token required by the API server. */
  apiToken: string;
  /**
   * Remote access (0.17.0): bind a network interface rather than loopback, so
   * a phone, a tablet or a second laptop can reach the app.
   *
   * Deliberately separate from `apiEnabled`. Switching the API on for a local
   * script and putting the app on the network are different decisions, and
   * only the second one changes who can knock.
   */
  apiLan: boolean;
  /** Which interface, by IPv4 address. Empty means "pick the obvious one". */
  apiBindAddress: string;
  /** Advertise over mDNS so a phone need not be told the address at all. */
  apiDiscovery: boolean;
  /**
   * Serve the UI itself on the network address too (0.21), while `apiLan` is
   * on, so a browser can open it by IP and pair like a phone. Read per request.
   */
  apiServeUi: boolean;
  /**
   * Serve the web app to your own Tailscale devices at an https `…ts.net`
   * address, through `tailscale serve` (tailnet only, never Funnel). Applied
   * at once while the API server is listening (`remote::tailnet`). Off by default.
   */
  apiTailnetHttps: boolean;
  /** A phone on its own syncs chats with its paired computer (phase B). On by default. */
  phoneSync: boolean;
  /**
   * Which tool safety classes are auto-approved without showing an approval prompt.
   * "all"           — approve everything (default, preserves old behavior)
   * "safe_moderate" — auto-approve safe (0) and moderate (1); prompt for dangerous (2)
   * "safe"          — auto-approve safe (0) only
   * "none"          — prompt for every tool call
   */
  autoApproveLevel: "none" | "safe" | "safe_moderate" | "all";
  /**
   * How many tool steps one turn may take before the model is forced to give a
   * final answer (0.9.6). A step is one assistant message, which can carry
   * several parallel tool calls — so this is far more than N tool calls.
   *
   * The last two steps of the budget are spent finishing: the model is warned
   * it is running out, then called once with tools switched off. Raising this
   * lets longer tasks complete in a single turn; lowering it caps how long a
   * runaway model can churn before it has to report back. Clamped to 4–200.
   */
  /**
   * Per-category approval policy (0.14.2), which is the axis
   * `autoApproveLevel` above could never express: "how dangerous is this tool"
   * and "do I want to be asked about this kind of work" are different
   * questions. A category left out falls back to the slider, so an install that
   * never opens this panel behaves exactly as it did.
   *
   * `shellAllow` / `shellDeny` are command prefixes, longest match wins — so
   * "allow `git`, deny `git push`" resolves the way it reads. A deny is a
   * refusal rather than a prompt: writing the rule down *is* the answer.
   *
   * `editAllow` / `editDeny` are the same shape over paths (0.14.5), and answer
   * *where* an edit may land rather than whether edits are approved at all.
   */
  approvals: ApprovalPolicy;
  /**
   * Refuse file edits inside any `.git` folder (0.22), whatever the path lists
   * say and with or without a project. Anything but false reads as on.
   */
  protectGit: boolean;
  /** Pictures linked from the web in answers, diagrams, boards and exports (lib/webPictures). Never an agent's to change. */
  webPictures: "show" | "ask" | "never";
  /** Sites whose pictures show without asking while `webPictures` is "ask". */
  webPictureSites: string[];
  /**
   * Notify when a run stops and waits for you — a tool approval or an
   * `ask_user` (0.14.3). The taskbar entry is highlighted, and an OS
   * notification is posted if the window is in the background.
   */
  notifyWhenWaiting: boolean;
  /**
   * Notify when a run the user started ends — a final answer, an error, a
   * loop guard or the spend limit (0.18.1). With the window closed to the tray
   * a finished run is as blocked on the user as an approval is. Sub-agent
   * turns never notify, and neither does a Stop the user pressed.
   */
  notifyWhenFinished: boolean;
  /**
   * Put the chat's name and the answer's first line in the notification
   * (0.18.3). Off keeps them to "Finished" or "Waiting for your approval" —
   * a notification is on a lock screen, or a shared screen, as often as not.
   */
  notifyPreview: boolean;
  /** Flash the taskbar entry too (0.18.3); the quiet half of a notice. */
  notifyFlashTaskbar: boolean;
  /** Boards (Settings → Boards). What a right click, or a pen's barrel button, does on a board. */
  boardRightClick: "erase" | "pan" | "select" | "menu" | "none";
  /** The tool a board opens with. */
  boardTool: "pen" | "highlighter" | "eraser" | "select" | "pan";
  /** The pen colour a board opens with: "ink" (the theme's text colour) or a CSS colour. */
  boardColour: string;
  /** The pen width a board opens with: 0 to 4, thinnest to thickest (1 is medium). */
  boardSize: number;
  /** A pen's pressure sets the line width, by `boardPressureAmount`; off draws one width. */
  boardPressure: boolean;
  /** How much of the line's width a light press takes away, 0 (none) to 0.95. */
  boardPressureAmount: number;
  /** The opacity a board's pen, and its highlighter, start with: 0.1 to 1. */
  boardOpacity: number;
  boardHighlighterOpacity: number;
  /** How much a finished line is steadied, 0 (almost not) to 1 (strongly); corners stay sharp. */
  boardSmoothing: number;
  /** Hold still at the end of a stroke this long (ms) to snap it to a line, arrow or shape; 0 is off. */
  boardHoldMs: number;
  /** Scribbling over drawing rubs it out. */
  boardScribbleErase: boolean;
  /** The plain scroll wheel: pans (Ctrl or a pinch zooms), or zooms. */
  boardWheel: "pan" | "zoom";
  /** The eraser takes whole strokes, or only the part it touches. */
  boardEraser: "object" | "partial";
  /** Dragging a selection lines it up with the edges and middles of what is near, with pink guide lines. */
  boardGuides: boolean;
  /** Dimensions, rulers and protractors start and end on the ends, corners and middles of what is near. */
  boardSnapPoints: boolean;
  /** A round pad to zoom with a thumb: drag up to zoom in, down to zoom out. */
  boardZoomPad: "touch" | "always" | "off";
  /** A bar of actions just over the selection: for touch and pen only, always, or never. */
  boardActionBar: "touch" | "always" | "off";
  /** Dragging a selection puts its corner on the paper's grid or dots; plain and lined paper have none. */
  boardSnapGrid: boolean;
  /** Two fingers tapped together undo and three redo, on touch. */
  boardTapUndo: boolean;
  /** The most a board may weigh, in MB (pictures count); 0 is no limit. A board already over keeps saving at its size. */
  boardMaxMb: number;
  /** The most pages a board may have; 0 is no limit. */
  boardMaxPages: number;
  /** How many undo steps a board keeps; 0 is no limit. */
  boardUndo: number;
  /** How many times a second a chat card on a board shows new words (1 to 60; the chat you are in stays live at full speed). */
  gridCardUpdatesPerSecond: number;
  /** How many chat cards and windows on a board are real at once (1 to 8): the last you used; the rest are still cards and pictures. */
  gridLiveWindows: number;
  /** The most workers a goal that isn't code may run at once (1 to 12); a goal asks for its own number within it. */
  goalMaxWorkers: number;
  /** GB of free disk below which no new goal worker starts (0 = no guard). */
  goalMinFreeGb: number;
  /** A Monday notice of last week's goals (numbers only; no model call). */
  goalWeeklySummary: boolean;
  /** When the weekly notice goes out, HH:MM on Mondays. */
  goalWeeklyAt: string;
  /** Paper for new boards. */
  boardPaper: "plain" | "lined" | "grid" | "dots";
  /** Paper colour for new boards: a CSS colour, or empty for the theme's own. */
  boardPaperColor: string;
  /** What one finger does on every board, at once: "auto" draws until a pen has been used on this device, then pans. */
  boardTouch: "auto" | "draw" | "pan";
  /** How big a board's controls and handles are: 1 to 2, or 0 for the same size as the rest of the app. */
  boardControlSize: number;
  /** A board's panels, each folded away by its own handle: the tools on the left, the style panel on the right, the actions along the top, the zoom bar and pages along the bottom. */
  boardToolsShown: boolean;
  boardStyleShown: boolean;
  /** Beside the style panel's colours and sizes, the rest of it: opacity, pressure, fill, text, arrange and so on. */
  boardStyleMore: boolean;
  boardTopShown: boolean;
  boardBottomShown: boolean;
  /** The Add panel: docked beside the board (false: a pop-up over the tools), and out or put away. */
  boardAddDocked: boolean;
  boardAddShown: boolean;
  /** Every panel put away at once (Ctrl+\), whatever each one's own state. */
  boardClear: boolean;
  /** The line under the pen goes straight to the screen, ahead of the page; off if it flickers. */
  boardFastInk: boolean;
  /** Pen setups: saved pens to switch between (toolbar, right-click menu, Alt+1…8), at most eight. */
  boardPens: BoardPen[];
  /** Holding a finger still on a board opens the right-click menu there. */
  boardHoldMenu: boolean;
  /** A pen held still where it landed opens the menu too (the original's "for the pen too"). */
  boardHoldPen: boolean;
  /** How long a finger or pen is held for the menu, in ms. */
  boardHoldDelay: number;
  /** After drawing a shape, note or connector the tool stays in hand and nothing is selected; off, the new item is selected under the select tool. */
  boardStickyTools: boolean;
  /** The nib a board opens with: round, or a flat chisel that draws thick and thin like a calligraphy pen. */
  boardNib: "round" | "chisel";
  /** Export (the board's Export dialog, kept as the original's Settings → Export): PNG and SVG theme. */
  boardExportTheme: "auto" | "light" | "dark";
  /** PNG pixels for each board unit: 2 is 192 dpi at the board's size. */
  boardExportScale: number;
  /** Margin round the whole board or a selection, in board units (0, 24, 48, 96). */
  boardExportMargin: number;
  /** A PDF's paper for an area: the area at its actual size, or fitted to A4, A3 or Letter. */
  boardExportPaper: "actual" | "a4" | "a3" | "letter";
  /** Pictures, maths and other painted parts of a PDF, in dots per inch. */
  boardExportDpi: number;
  /** A PNG or SVG has a transparent background (the original's default) rather than the paper colour. */
  boardExportClear: boolean;
  /**
   * How streamed text arrives (0.18.3) — see lib/streamReveal.ts. Smoothing
   * trails the model by about this many ms to even out bursty tokens; 0 shows
   * text the moment it lands.
   */
  streamSmoothingMs: number;
  /** Reveal by character, by whole word, or by word only when text comes fast. */
  streamUnit: "char" | "word" | "adaptive";
  /** How each newly shown piece appears. */
  streamAnimation: "none" | "fade" | "rise" | "blur" | "grow";
  /** How long that takes, ms. */
  streamAnimationMs: number;
  /**
   * The window's close button hides it to the tray instead of quitting
   * (0.18), so running agents and scheduled runs carry on. Read by the
   * backend, which handles the close request.
   */
  closeToTray: boolean;
  /**
   * The main window opens at the size and place it had when it last closed,
   * never full screen or minimized. Read by the backend at launch.
   */
  restoreWindow: boolean;
  /**
   * Where MultiZone opens at launch (0.21): its own window, or a tab in the
   * default browser with the window hidden and the tray icon left. Read by the
   * backend at startup, so a change applies on the next launch.
   */
  openIn: "window" | "browser";
  /**
   * Minutes without the person's own activity before unlocked chats lock
   * again (0.21), on whichever screen or device unlocked them; 0 is never
   * (and also keeps them open when the window goes to the tray). Read by the
   * backend too, which closes unlocks a frontend could not. An agent may only
   * shorten it — see `chat_lock::agent_may_set_idle`.
   */
  chatLockIdleMinutes: number;
  maxToolSteps: number;
  /**
   * The longest `timeout` a `bash` call may ask for, in seconds (0.23.3); 0 is
   * no limit. Stop still ends a running command. A zone's own
   * shell_exec.timeout_secs, when higher, wins.
   */
  bashMaxTimeoutSecs: number;
  /**
   * `read` prefixes each line of text with its line number, like `cat -n`; the
   * read tool's description then tells the model to leave the numbers out of
   * `edit`. A zone's tool_config `file_system.line_numbers` overrides it. On
   * (10 Dec 2026 benchmark on the local model: 14/20 solved with it, 10/20 without).
   */
  readLineNumbers: boolean;
  /**
   * Tools on demand (docs/TOOLS_ON_DEMAND.md): heavy, rarely used tool groups
   * (browser, terminal, charts, boards, schedule, Google, app control, crawl)
   * go to the model as one line each until it loads one with `load_tools`.
   * Off sends every schema in full. A zone's tool_config `tools_on_demand` overrides it.
   */
  toolsOnDemand: boolean;
  /**
   * The shell sandbox (computer use phase 1, docs/SANDBOX.md): `bash` and
   * `execute_code` may write only inside the project, folders added to the
   * chat, temp and tool caches. "unattended" (default) is on for scheduled
   * runs, compete and their sub-agents and off in ordinary chats. A zone's
   * tool_config `shell_sandbox` and an API send's `sandbox` override it.
   * macOS only for now; elsewhere commands run as before and say so.
   */
  shellSandbox: "unattended" | "always" | "off";
  /**
   * Minutes a provider may send nothing before a run nobody watches (automations, scheduled runs, goals, their
   * sub-agents) gives up on the request and goes the way of any outage: its retries, else failed. A local model gets
   * a minute more for each 3,000 tokens of prompt. Chats and CLI agents wait on. 0: never gives up; at most 240.
   */
  unattendedSilenceMinutes: number;
  /**
   * Places with saved keys and passwords agents may open without asking, and
   * sandboxed commands may read (`~/.aws`, `~/.ssh/id_ed25519`). The rest of the built-in list
   * (secret_places.rs) stays shut. An agent can't add to it, and it is never
   * exported or imported.
   */
  sandboxReadAllow: string[];
  /**
   * Your own Google OAuth client (docs/GOOGLE.md): the JSON file Google's
   * console downloads for a "Desktop app" client, or just its client ID.
   * Empty until set; Gmail and Calendar stay off without it.
   */
  googleOAuthClient: string;
  /**
   * Let zones put email drafts in Gmail (`gmail_create_draft`, docs/GOOGLE.md).
   * Off by default; takes effect at the next Connect, which asks Google for
   * `gmail.compose`. Google has no draft-only permission, so that one could send
   * too: MultiZone has no send tool, and every draft asks you first.
   */
  googleDrafts: boolean;
  /**
   * The agent's browser (docs/BROWSER.md): the Chromium-based browser it drives
   * in a throwaway profile. Empty finds Chrome, Edge, Chromium or Brave.
   */
  browserPath: string;
  /**
   * The user's SearXNG server, e.g. `http://192.168.1.9:8080`. `smart_search` asks
   * it first; empty uses the built-in engines. No password in it: agents can read it.
   */
  searxngUrl: string;
  /**
   * Repair a malformed tool call against its schema before it runs (0.22.0):
   * broken JSON, a double-encoded object, `"5"` for a number, a near-miss tool
   * or argument name. What was fixed shows on the tool result and in Replay.
   */
  repairToolCalls: boolean;
  /**
   * Run a tool call the model wrote out as text instead of making. Off: the same text can be a
   * quote from a web page, a file, an email or a guest. Needs `repairToolCalls`.
   */
  rescueTextCalls: boolean;
  /**
   * A turn refused at the plan's usage limit waits for the reset and then
   * sends a continue message into the chat (0.23.0), up to three times.
   */
  autoResumeOnLimit: boolean;
  /**
   * Which graphics chip draws the app, on a Windows PC with two (R27): Windows decides, the built-in chip, the card, or the
   * built-in chip on battery and the card when plugged in. Read at start, so it takes effect next time. Mac and phones have one.
   */
  graphics: "auto" | "builtIn" | "card" | "battery";
  /**
   * Hold scheduled runs while the plan's weekly use is at or above this
   * percent (0.23.0). Null: never hold.
   */
  planUsagePauseAt: number | null;
  /**
   * Keep the plan's use over time and tokens per day for Settings → Usage
   * (0.23.3). Passive: read off reports the CLIs already send.
   */
  usageHistory: boolean;
  /** Days of usage history kept (0.23.3). */
  usageRetentionDays: number;
  /**
   * Show "your plan is going unused" on Settings → Usage and atop Automations
   * (0.23.3), with a one-click night run. Never a notification.
   */
  usageNudge: boolean;
  /** Chats and boards the sidebar's Recent list draws before "Show more" (a very long history is slow to draw); 0 = all. */
  sidebarChatLimit: number;
  /** The home screen lists what needs you and your latest work under the box (docs/designs/home-screen.md). Off: just the box. */
  homeWork: boolean;
  /** Under each chat on the home screen, the opening line of its latest message. Off: names only. Locked chats never show one. */
  homeLastLines: boolean;
  /** Rows in the home screen's list; 0 fits the pane (3 to 8). */
  homeRows: number;
  /** The share of the weekly plan, in percent, projected unused before the nudge shows (0.23.3). */
  usageNudgeUnusedPct: number;
  /**
   * Prices per model in dollars per million tokens (0.23.3), entered on
   * Settings → Usage. A cost the provider reports (OpenRouter) wins.
   */
  modelPrices: Record<string, ModelPrice>;
  /**
   * "keep": each chat keeps its zone's role (prompt, tools, approvals,
   * sampling, thinking) as at its first turn there; "live": edits reach old
   * chats (0.23.3).
   */
  zoneSnapshots: "live" | "keep";
  /**
   * After a step whose tool calls failed, tell the model once what failed and
   * what the tool takes (0.22.0). Each note is listed in Replay.
   */
  correctiveNudge: boolean;
  /**
   * Cut off a streamed reply that writes tool calls as text (`<invoke>`) with no
   * real call, or that keeps repeating itself, and say why (0.23.3).
   */
  replyGuard: boolean;
  /**
   * Ceiling on the billed tokens one session — a chat plus every sub-agent
   * under it — may spend before the run is stopped and made to report (0.14.1).
   *
   * `0` (the default) is no limit. Off by default because the usual case here is
   * a model on the same machine, where a long session costs time rather than
   * money; the cap is for the case where a panel is spending someone's budget
   * unattended. Checked at step boundaries, never mid-call.
   */
  maxSessionTokens: number;
  /**
   * Smart compaction's rules (0.18) — see `tools/smart_compact.rs`. Applied
   * to messages before a chat's smart-compaction cutoff.
   */
  /**
   * Rolling context default (0.18): chats keep their conversation under this
   * many tokens by forgetting the oldest messages, except what the model marks
   * important. 0 is off; a chat can set its own.
   */
  rollingContextTokens: number;
  smartCompact: {
    /** A compacted tool result keeps this many characters, head and tail. */
    outputChars: number;
    /** A tool-call argument longer than this is replaced by its length. */
    inputChars: number;
    /** Drop results of calls repeated later with the same arguments. */
    dedupe: boolean;
    /** Strip inline thinking from old answers. */
    stripThinking: boolean;
  };
  /**
   * How PDF files are processed when attached in the input bar.
   * "images" — render each page to a JPEG and send visually (default)
   * "text"   — extract text content from pages and send as text
   */
  pdfMode: "images" | "text";
  /**
   * How much of the run a chat's PDF export spells out (1.0).
   * "steps" — a card per tool call and reasoning block (the full trace)
   * "rails" — each run of steps condensed to one line, as the chat does with
   *           compact steps on; plans, diagrams, plots and files still drawn
   * "text"  — the conversation only: questions, attachments, answers
   */
  pdfExportDetail: "steps" | "rails" | "text";
  /**
   * Theme the PDF export is drawn in (1.0). "app" follows the interface; the
   * other two override it, for someone who works in dark mode but documents in
   * light (or the reverse).
   */
  pdfExportTheme: "app" | "dark" | "light";
  /**
   * Whether a chat's PDF export closes with the session log — the run as it was
   * *recorded*: every turn started and finished, every tool run, the approvals
   * declined, the failures the prose never mentions.
   *
   * Off by default (0.13.4). It is evidence rather than reading, and on a long
   * run it is a table of hundreds of rows appended to a document usually being
   * exported for someone who wants the conversation. Turn it on when the export
   * is a record — a bug report, an audit, showing what an agent actually did.
   *
   * PDF only: the Markdown export keeps its own log section, since a markdown
   * file is far more often the machine-readable copy.
   */
  pdfExportSessionLog: boolean;
  /**
   * Whether a chat export folds in the sub-agent conversations the run spawned
   * (0.9.11), nested under the turns that started them and labelled as
   * agent-to-agent throughout.
   *
   * On by default: in a Multizone run the delegated conversations *are* the
   * work, and an export without them reads as if the leader's answer arrived
   * from nowhere. Worth turning off when handing a transcript to someone who
   * only wants the conversation they were part of — a seven-zone run can carry
   * far more sub-agent text than primary text.
   *
   * Applies to both the Markdown and PDF exports.
   */
  exportSubchats: boolean;
  /**
   * Default execution mode for perspective zones (overridable per chat).
   * "parallel"   — run all perspective zones at once (default; how most people
   *                use several models — ask once, compare the answers together)
   * "sequential" — run one zone at a time; gentler on local model VRAM
   */
  perspectiveMode: "sequential" | "parallel";
  /**
   * When one zone asks another with `ask_zone`.
   * "concurrent" — the asked zone answers at once, beside its own reply (default)
   * "wait"       — it finishes its own reply first
   * "off"        — zones are not offered the tool
   */
  zoneAsk: "concurrent" | "wait" | "off";
  /**
   * Sub-agents for zones that don't choose (0.24). "auto" (default) offers
   * them as today; "on_request" offers them only on a message that asks
   * (`/agents`, the per-message switch, or words like "use sub-agents").
   */
  agentsDefault: "auto" | "on_request";
  /**
   * The reviewer for chats whose project does not set one (0.24). Off by
   * default; when on, each agent response that changed files is checked in the
   * background and flagged under the response when something is wrong.
   */
  reviewDefault: ReviewSetting;
  /**
   * Everything, the second brain (docs/SECOND_BRAIN.md): one index over chats,
   * boards, memories and files. On by default; embeddings only from a local
   * model (keyword search without one); decisions and to-dos read out of quiet
   * chats by `extractProviderId`/`extractModel`, else each chat's own provider.
   */
  brain: BrainSetting;
  /**
   * How the replies of a multi-zone chat are laid out.
   * "chronological" — one column, in the order the replies arrived (default)
   * "stacked"       — one column, the chat's own zone first, then the others
   * "columns"       — side-by-side columns for direct comparison
   * Replaces `perspectiveLayout`, whose "columns" is carried over on load.
   */
  zoneLayout: "chronological" | "stacked" | "columns";
  /**
   * New and changed MCP commands (R24): "ask" waits for your approval (the
   * default); "claude" has Claude check each one first and approve only the
   * ordinary ones, the rest still waiting with its reason.
   */
  mcpCommandReview: "ask" | "claude";
  /**
  /**
   * The zone that answers a Quick Chat — the app-wide default assistant, and
   * the single answer to "what runs when no zone is chosen?" (0.9.9; the old
   * `defaultProviderId` setting sat one rung under this asking the same thing).
   * Null = no zone: the first provider's `defaultModel` answers, with no system
   * prompt and only the safe tools. See `resolveBaseProvider`.
   */
  baseZoneId: string | null;
  /** Soft cap on memory entries per scope; oldest are trimmed past this. */
  memoryScopeLimit: number;
  /** Tokens a turn may spend on memory: pinned entries first, then the ones
   *  most relevant to the message. 0 sends pinned entries only. */
  memoryBudgetTokens: number;
  /** Whether the model may save memories by itself. Off, it can still read
   *  and forget them; only the user adds. */
  memoryAutoSave: boolean;
  /** Whether the system prompt lists the app's and the project's top-level
   *  memory topics (those made before the chat began), so the model can open
   *  one with read_memory and file new facts under it. */
  memoryMap: boolean;
  /** Most topics a scope may hold; the model is told to reuse one past it. */
  memoryTopicLimit: number;
  /** Set once the built-in skill templates have been seeded, so it never repeats. */
  seededSkills: boolean;
  /**
   * Highest version of the built-in skill set this install has seeded. When the
   * shipped set grows, this falls behind `SKILL_SEED_VERSION` and the missing
   * ones are created — matched by name, so edited or deleted originals are not
   * disturbed. Mirrors `libraryCuratedVersion`, which does the same job for the
   * curated zone library.
   */
  seededSkillsVersion: number;
  /**
   * Extra folders scanned for folder-backed skills, on top of the app's managed
   * skills folder (0.9.9). Point one at a repo that already ran an installer
   * (`npx impeccable install`) and its packs are picked up in place — each root
   * is checked for `<name>/SKILL.md`, `skills/<name>/SKILL.md`, and the harness
   * layouts (`.claude/skills/<name>/`, `.agents/skills/<name>/`, …).
   */
  skillPackDirs: string[];
  /**
   * Names of discovered skill packs the user has switched off. Packs default to
   * enabled — installing one into a scanned folder is the deliberate act, so a
   * second opt-in would just be a step to forget.
   */
  disabledSkillPacks: string[];
  /**
   * OCR language hint used when falling back to text extraction for
   * vision-incapable models (0.4.0). Tesseract-style 3-letter code, e.g. "eng".
   */
  ocrLanguage: string;
  /**
   * When true (default), indexed knowledge directories are watched on disk and
   * re-indexed automatically as files change (0.4.3 live auto re-index).
   */
  autoReindex: boolean;
  /**
   * When true, new chats start with knowledge enabled (the search_local_files tool
   * is offered from the first message). Projects can override this per-project.
   */
  knowledgeDefaultEnabled: boolean;
  /**
   * Maximum subchat nesting depth (0.5.1). A zone can spawn subagents up to this
   * many levels deep; deeper spawn_subagent calls are refused. Prevents runaway
   * recursion. Default 3.
   */
  subchatDepthLimit: number;
  /**
   * When true (0.9.12), the context meter also reports the whole sub-agent
   * session's context — the leader plus every subchat under it — beside the
   * open chat's own. Only ever shown when the chat actually has sub-agents, so
   * turning it off only matters to people running teams.
   */
  teamContextMeter: boolean;
  /**
   * When true (0.7.2), every chat is mirrored to a `.md` file under
   * `markdownMirrorDir` and kept in sync on each message save, with zone
   * configs written as JSON in a `zones/` subdirectory alongside.
   */
  markdownMirrorEnabled: boolean;
  /** Output directory for the markdown mirror. Empty = unset (mirror is a no-op). */
  markdownMirrorDir: string;
  /**
   * Checkpoint retention (0.10.0). The store grows on every turn that writes a
   * file and nothing ever took anything away, so both limits ship with a real
   * value rather than "keep forever". `0` on either means no limit; the newest
   * checkpoint is never pruned whatever these say, so the turn that just ran is
   * always revertible.
   */
  checkpointRetentionDays: number;
  /**
   * Review before apply (0.10.2). When on, a zone's `write` / `edit`
   * writes stage in a review queue instead of landing, and the user applies the
   * batch after reading it. Reads are served the staged version, so an agent
   * editing one file repeatedly works against its own last version rather than
   * silently against the stale disk.
   */
  reviewQueue: boolean;
  /**
   * Read the project's own `AGENTS.md` / `CLAUDE.md` into the system prompt
   * (0.14.5), from the working directory up to the repository root.
   *
   * On by default: a file written to tell an agent how to work in this
   * repository is the cheapest context there is. Off is for the case the
   * default cannot cover — a repository whose instruction file is enormous,
   * wrong, or aimed at a different tool — and it has to be switchable without
   * moving the file, since the file is not usually ours to move.
   */
  projectInstructions: boolean;
  /**
   * Whether the system prompt's planning offer is the full block or one line
   * (0.18.1). The full block restates the `enter_plan_mode` tool description;
   * off is the trial of whether the schema plus a pointer is enough.
   */
  planOfferFull: boolean;
  /**
   * App-wide prompt-section switches (0.21.0), `{sectionId: false}` to leave a
   * section out of every zone's system prompt. A zone's own `prompt_sections`
   * in its tool config wins. Empty = everything on, as before.
   */
  promptSections: Record<string, boolean>;
  /**
   * How the model may enter plan mode by itself (`plans::PlanEntry`). The user
   * always can, with `/plan` or the Plan panel's switch.
   * "auto"   — like any other tool
   * "ask"    — through the approval prompt (default)
   * "manual" — never; the model is not offered the tool
   */
  planEntry: "auto" | "ask" | "manual";
  /**
   * Compete, fully automatic (BX 2): the lead's pick of a compete run's
   * winner is applied without asking. Off by default. A project's or zone's
   * `approvals.competeAutoPick` overrides it; an edit deny list still asks.
   */
  competeAutoPick: boolean;
  /**
   * Compete stragglers (BZ 6): once one candidate has passed its tests, the
   * lead hears every this many seconds where each candidate still working
   * spends its time, and may message or stop it (`compete_wait`). 0 waits
   * for every candidate silently.
   */
  competeStragglerReportSecs: number;
  /**
   * A short reply such as "looks good, go ahead" to a waiting plan approves
   * it (0.22.1). Anything longer, or with words beyond the approval, goes to
   * the model as feedback.
   */
  planApproveByMessage: boolean;
  /**
   * Under planEntry "ask": when the user's own message asks for a plan ("make a
   * plan", "what's your plan for…"), `enter_plan_mode` skips the approval card
   * (4 Dec). The plan itself still waits for approval.
   */
  planAskedSkipsApproval: boolean;
  /**
   * What a shared chat's turns may use (docs/LIVE_SHARING.md): a subset of the
   * guest-safe tools (search, the date, charts). A zone's toolConfig.guestTools
   * beats it; nothing outside the guest-safe set is ever offered.
   */
  guestTools: string[];
  /** The daily spending cap for a share's guests together, in dollars; the host pays. */
  shareGuestDailyCapUsd: number;
  /**
   * Tokens of repository map injected at session start (0.14.5), or 0 for none.
   *
   * The map is every source file's definitions, ranked by a PageRank over which
   * files refer to which — so what fits is what the codebase is organised
   * around rather than the first N names alphabetically. Its cost is fixed and
   * paid on every request, which is why it is a number rather than a switch:
   * the useful question is how much of the context budget a map is worth here,
   * and the answer differs between a 40-file project and a monorepo.
   */
  repoMapTokens: number;
  /** Size ceiling for the checkpoint store, in MB. 0 = no ceiling. */
  checkpointMaxMb: number;
  /**
   * Per-model manual override for image input (0.7.4), keyed by exact model
   * name. "on" = always send images, "off" = always OCR to text. Models absent
   * from the map use the automatic name heuristic (lib/vision.ts).
   */
  visionOverrides: Record<string, "on" | "off">;
  /** Per-model audio and video input, like `visionOverrides` (0.18.1). Absent = the name heuristic. */
  audioOverrides: Record<string, "on" | "off">;
  videoOverrides: Record<string, "on" | "off">;
  /** Per-model thinking parameter (0.18.1), for gateways the name heuristic
   * and the catalogue both get wrong. Absent = automatic. */
  thinkingOverrides: Record<string, ThinkingControl>;
  /**
   * Dictation input (0.8.0). The id of one of this app's own `Provider` rows —
   * the same providers zones already point at — so any provider exposing an
   * OpenAI-compatible transcription endpoint (OpenAI itself, or a local server
   * like LM Studio serving a whisper model) works the same way. There's no
   * fixed vendor list. Null = no dictation provider configured yet; the mic
   * prompts the user to pick one in Settings → Dictation.
   */
  sttProviderId: string | null;
  /** Model name requested from sttProviderId (e.g. "whisper-1"). */
  sttModel: string;
  /** BCP-47-ish language code (e.g. "en"), or "" for auto-detect. */
  sttLanguage: string;
  /** Meeting notebook (docs/NOTEBOOK.md): the provider it transcribes with; null = this computer's whisper (the default, so recordings stay here). */
  notebookSttProviderId: string | null;
  /** When the notebook's provider labels speakers, use its labels instead of telling voices apart on this computer. */
  notebookProviderSpeakers: boolean;
  /** Show the words as they are spoken while a notebook records (a preview; the transcript after Stop replaces it). Off: it costs processor while recording. */
  notebookLiveWords: boolean;
  /** Also lay a notebook's write-up and transcript out on two pages of its board. Off: they are read on its card, whose menu puts them on the board when asked. */
  notebookPages: boolean;
  /** The notebook's transcription model; "" = dictation's when it uses the same provider, else the first local model downloaded. */
  notebookSttModel: string;
  /** The provider that reads numbers off bench photos (docs/NOTEBOOK.md); null = the base zone's. */
  notebookVisionProviderId: string | null;
  /** Its model; "" = the provider's default. */
  notebookVisionModel: string;
  /** Remembered input device by name; null = system default. */
  sttInputDevice: string | null;
  /** "hold" = push-to-talk (mic button must be held); "toggle" = click to start/stop. */
  sttActivationMode: "hold" | "toggle";
  /** Where the committed transcript goes relative to the textarea's content. */
  sttInsertionMode: "cursor" | "replace";
  /** Auto-send the message after this many ms of sustained silence while dictating; 0 = off. */
  sttAutoSendSilenceMs: number;
  /**
   * Live partials (0.11.5): re-transcribe the recording so far every this many
   * ms while the user is still speaking, so words appear as they are said.
   * 0 = off (the default), because each pass is a full request to the provider
   * — cheap and private against a local server, billable against a hosted one.
   */
  sttLivePartialMs: number;
  /**
   * Audio upload → auto-transcribe (0.12.0). Dropping an audio file into a
   * composer transcribes it through the same STT provider dictation uses, which
   * is what lets a text-only model receive spoken input: the model sees text, so
   * it never needs an audio channel of its own.
   *
   * "quick" injects the transcript the moment it arrives. "review" holds it in
   * the chip for the user to read and correct first — worth the extra step for a
   * recording that matters, wrong as a default for a ten-second voice note.
   */
  sttUploadMode: "quick" | "review";
  /**
   * Where a finished transcript goes. "message" makes it the user's own text in
   * the composer, ready to edit or send. "context" keeps it as an attachment —
   * the model gets the full transcript as hidden context while the composer stays
   * free for the actual instruction ("summarise this meeting"), which is the only
   * workable shape for an hour-long recording.
   *
   * There is no "system message" option because MultiZone has no per-turn system
   * message to inject into — system prompts belong to a zone. "context" is the
   * same effect: content the model reads, not presented as the user's utterance.
   */
  sttUploadInjection: "message" | "context";
  /**
   * Ask the endpoint for `verbose_json` and prepend a header carrying duration,
   * detected language and per-segment timestamps. Off by default: most turns
   * don't want it, and some OpenAI-compatible shims only implement plain JSON.
   */
  sttUploadMetadata: boolean;
  /** Refuse audio uploads larger than this many MB. OpenAI's own ceiling is 25. */
  sttUploadMaxMb: number;
  /** Refuse audio longer than this many minutes; 0 = no duration limit. */
  sttUploadMaxMinutes: number;
  /**
   * Text-to-speech (0.8.1). The id of one of this app's `Provider` rows — the
   * same providers zones point at — so any provider exposing an
   * OpenAI-compatible `/audio/speech` endpoint (OpenAI, or a local server)
   * works. Null = no speech provider configured yet.
   */
  ttsProviderId: string | null;
  /** Model name requested from ttsProviderId (e.g. "tts-1"). */
  ttsModel: string;
  /** Default voice name (e.g. "alloy"). Zones may override per-zone. */
  ttsVoice: string;
  /** Playback speed multiplier passed to the endpoint (0.25–4.0). */
  ttsRate: number;
  /** Condense long responses via the LLM before speaking them. */
  ttsAutoSummarize: boolean;
  /** Character count above which auto-summarize kicks in (when enabled). */
  ttsSummarizeThreshold: number;
  /** Automatically speak assistant responses as they stream in. */
  ttsAutoSpeak: boolean;
  /**
   * How many sentences to synthesize in parallel ahead of playback (1–8). Higher
   * values start later clips sooner (less gap between sentences) at the cost of
   * more concurrent requests to the provider.
   */
  ttsPrefetch: number;
  /**
   * Whether the selected speech provider supports voice cloning via an
   * OpenAI-shim `/audio/voices` upload endpoint (e.g. a local F5-TTS server).
   * Gates the voice-cloning UI; most hosted providers (OpenAI) do not.
   */
  ttsSupportsCloning: boolean;
  /**
   * Hands-free conversation mode (0.8.2): after a spoken response finishes,
   * automatically start listening again so the user can reply by voice, chaining
   * STT → send → TTS → STT into a continuous loop.
   */
  voiceConversationEnabled: boolean;
  /**
   * Local dictation uses the GPU when its GPU build is installed (0.18).
   * Off runs the same build on the CPU.
   */
  sttLocalGpu: boolean;
  /**
   * Set when the user dismisses first-run setup without configuring a provider
   * (1.0). Onboarding is a helpful default, not a toll gate — someone who wants
   * to look around first, or who is about to drop in a settings export, gets to.
   * A standing banner offers both routes back until a provider exists, so the
   * app can't quietly sit in a state where nothing will ever send.
   *
   * Machine-local: it describes this install's first run, not a preference worth
   * carrying to another machine.
   */
  onboardingSkipped: boolean;
  /**
   * First-run setup got as far as Connect (4 Dec): a reload before Start
   * chatting reopens it on that provider instead of leaving no setup and no
   * banner. Cleared on Start chatting. Machine-local, like the skip.
   */
  onboardingStarted: boolean;
  /**
   * Whether the app checks for a new version shortly after launch (1.0).
   *
   * This is the one network request MultiZone makes that the user did not
   * initiate — a plain GET for the updater manifest, no identifier, silent on
   * failure — and [PRIVACY.md](../../docs/PRIVACY.md) can only claim "nothing
   * leaves the machine unless you choose" while there is a way to stop it.
   * Defaults on, because an app that never mentions a security fix is its own
   * problem; off means update checks happen only when the button is pressed.
   *
   * Machine-local: whether this install phones home is a property of this
   * machine, not a preference worth carrying to another one.
   */
  updateCheckOnLaunch: boolean;
  /** Show a version's release notes once, the first time the app starts on it. */
  whatsNew: boolean;
  /** Version whose notes were last shown (machine-local; "" = never recorded). */
  whatsNewSeenVersion: string;
}

// Sizes set by hand start from 125% on a 2560 px or wider screen at 1x (16 -> 20 px).
const BIG_SCREEN_UI_FONT_SIZE =
  typeof window !== "undefined" && window.devicePixelRatio === 1 && window.screen?.width >= 2560 ? 20 : 16;

export const DEFAULT_APP_SETTINGS: AppSettings = {
  sendKey: "enter",
  chatClickOpens: "tab",
  searchJumpOpens: "tab",
  settingsOpenIn: "dialog",
  sideColumns: "steady",
  changedFilesShow: "dropdown",
  quickAssistant: true,
  quickShortcut: "CmdOrCtrl+Shift+Space",
  researchBudget: "auto",
  researchSearches: 8,
  researchFetches: 6,
  researchExcerptChars: 1500,
  researchTeam: false,
  researchRequirement: true,
  autoTitle: true,
  expandThinkingByDefault: false,
  compactSteps: true,
  fontSize: 14,
  uiFontSize: BIG_SCREEN_UI_FONT_SIZE,
  uiSizeAuto: true,
  fontSizeLinked: false,
  fontFamily: "",
  defaultDirectory: "",
  seededStarterZones: false,
  seededLibrary: false,
  libraryCuratedVersion: 0,
  zoneLibraryPageSize: 6,
  apiEnabled: false,
  apiPort: 8765,
  apiToken: "",
  apiLan: false,
  apiBindAddress: "",
  apiDiscovery: true,
  apiServeUi: false,
  apiTailnetHttps: false,
  phoneSync: true,
  autoApproveLevel: "all",
  approvals: { categories: {}, shellAllow: [], shellDeny: [], editAllow: [], editDeny: [] },
  protectGit: true,
  webPictures: "show",
  webPictureSites: [],
  notifyWhenWaiting: true,
  notifyWhenFinished: true,
  notifyPreview: true,
  notifyFlashTaskbar: true,
  boardRightClick: "menu",
  boardTool: "pen",
  boardColour: "ink",
  boardSize: 1,
  boardPressure: true,
  boardPressureAmount: 0.6, // the original's
  boardOpacity: 1,
  boardHighlighterOpacity: 0.4,
  boardSmoothing: 0.5,
  boardHoldMs: 550,
  boardScribbleErase: true,
  boardWheel: "pan",
  boardEraser: "object",
  boardGuides: true,
  boardSnapGrid: false,
  boardActionBar: "touch",
  boardZoomPad: "touch",
  boardSnapPoints: true,
  boardTapUndo: true,
  boardMaxMb: 24,
  boardMaxPages: 100,
  boardUndo: 200,
  gridCardUpdatesPerSecond: 4,
  gridLiveWindows: 4,
  goalMaxWorkers: 3,
  goalMinFreeGb: 5,
  goalWeeklySummary: true,
  goalWeeklyAt: "08:00",
  boardPaper: "dots", // the original's dotted paper
  boardPaperColor: "",
  boardTouch: "auto",
  boardControlSize: 0,
  boardToolsShown: true,
  boardStyleShown: true,
  boardStyleMore: false,
  boardTopShown: true,
  boardBottomShown: true,
  boardAddDocked: false,
  boardAddShown: false,
  boardClear: false,
  boardFastInk: true,
  boardPens: [],
  boardHoldMenu: true,
  boardHoldPen: true,
  boardHoldDelay: 500,
  boardStickyTools: true,
  boardNib: "round",
  boardExportTheme: "auto",
  boardExportScale: 2,
  boardExportMargin: 48,
  boardExportPaper: "actual",
  boardExportDpi: 200,
  boardExportClear: true,
  streamSmoothingMs: 250,
  streamUnit: "adaptive",
  streamAnimation: "fade",
  streamAnimationMs: 250,
  closeToTray: true,
  restoreWindow: true,
  graphics: "auto",
  openIn: "window",
  chatLockIdleMinutes: 15,
  maxToolSteps: 200,
  bashMaxTimeoutSecs: 3600,
  readLineNumbers: true,
  toolsOnDemand: true,
  shellSandbox: "unattended",
  unattendedSilenceMinutes: 10,
  sandboxReadAllow: [],
  googleOAuthClient: "",
  googleDrafts: false,
  browserPath: "",
  searxngUrl: "",
  repairToolCalls: true,
  rescueTextCalls: false,
  autoResumeOnLimit: true,
  planUsagePauseAt: null,
  usageHistory: true,
  usageRetentionDays: 90,
  usageNudge: true,
  sidebarChatLimit: 0,
  homeWork: true,
  homeLastLines: true,
  homeRows: 0,
  usageNudgeUnusedPct: 30,
  modelPrices: {},
  zoneSnapshots: "live",
  correctiveNudge: true,
  replyGuard: true,
  maxSessionTokens: 0,
  rollingContextTokens: 0,
  smartCompact: { outputChars: 1500, inputChars: 300, dedupe: true, stripThinking: true },
  pdfMode: "images",
  pdfExportDetail: "steps",
  pdfExportTheme: "app",
  pdfExportSessionLog: false,
  exportSubchats: true,
  perspectiveMode: "parallel",
  zoneAsk: "concurrent",
  agentsDefault: "auto",
  reviewDefault: { enabled: false },
  brain: { enabled: true, extract: true, quietMinutes: 10, perHour: 20, extractOlder: false },
  zoneLayout: "chronological",
  mcpCommandReview: "ask",
  baseZoneId: null,
  memoryScopeLimit: 50,
  memoryBudgetTokens: 400,
  memoryAutoSave: true,
  memoryMap: true,
  memoryTopicLimit: 20,
  seededSkills: false,
  seededSkillsVersion: 0,
  skillPackDirs: [],
  disabledSkillPacks: [],
  ocrLanguage: "eng",
  autoReindex: true,
  knowledgeDefaultEnabled: false,
  subchatDepthLimit: 3,
  teamContextMeter: true,
  markdownMirrorEnabled: false,
  markdownMirrorDir: "",
  checkpointRetentionDays: 30,
  reviewQueue: false,
  projectInstructions: true,
  planOfferFull: true,
  competeAutoPick: false,
  competeStragglerReportSecs: 120,
  promptSections: {},
  planEntry: "ask",
  planApproveByMessage: true,
  planAskedSkipsApproval: true,
  guestTools: ["smart_search", "web_search", "get_current_datetime", "render_chart", "plot_function", "draw_diagram"],
  shareGuestDailyCapUsd: 1,
  repoMapTokens: 1000,
  checkpointMaxMb: 512,
  visionOverrides: {},
  audioOverrides: {},
  videoOverrides: {},
  thinkingOverrides: {},
  onboardingSkipped: false,
  onboardingStarted: false,
  updateCheckOnLaunch: true,
  whatsNew: true,
  whatsNewSeenVersion: "",
  sttProviderId: null,
  sttModel: "",
  notebookSttProviderId: null,
  notebookSttModel: "",
  notebookProviderSpeakers: true,
  notebookLiveWords: false,
  notebookPages: false,
  notebookVisionProviderId: null,
  notebookVisionModel: "",
  sttLanguage: "",
  sttInputDevice: null,
  sttActivationMode: "toggle",
  sttInsertionMode: "cursor",
  sttAutoSendSilenceMs: 0,
  sttLivePartialMs: 0,
  sttUploadMode: "quick",
  sttUploadInjection: "message",
  sttUploadMetadata: false,
  sttUploadMaxMb: 25,
  sttUploadMaxMinutes: 120,
  ttsProviderId: null,
  ttsModel: "",
  ttsVoice: "",
  ttsRate: 1.0,
  ttsAutoSummarize: false,
  ttsSummarizeThreshold: 800,
  ttsAutoSpeak: false,
  ttsPrefetch: 3,
  ttsSupportsCloning: false,
  voiceConversationEnabled: false,
  sttLocalGpu: true,
};

export interface DbStats {
  chats: number;
  messages: number;
  zones: number;
  projects: number;
  tags: number;
}

/** What `vacuum_database` freed: the database file plus its WAL, in bytes. */
/** Long command results older versions left in the temporary folder. */
export interface OldResults {
  files: number;
  bytes: number;
  /** Not to be deleted: a chat points to them, or a locked one may. */
  kept: number;
}

export interface VacuumResult {
  bytesBefore: number;
  bytesAfter: number;
}

/** A microphone input device, from `cpal::Host::input_devices()` (0.8.0). */
export interface VoiceInputDevice {
  name: string;
  isDefault: boolean;
}

/** 0 = safe, 1 = moderate, 2 = dangerous — mirrors the Rust backend. */
export type ToolSafety = 0 | 1 | 2;

/**
 * One callable function inside a tool group, as reported by Rust (0.9.3). A group
 * (`file_system`) can expose several functions (`read`, `edit`, …), and
 * a per-zone description override is keyed by function name.
 */
/** What is set up for Claude Code on this machine (0.20.0) — `claude_import.rs`. */
export interface ClaudeCodeSetup {
  agents: {
    name: string;
    description: string;
    prompt: string;
    tools: string[];
    readOnly: boolean;
    model: string;
    path: string;
    /** The MultiZone project whose folder it was found in; null for the home folder's. */
    project: string | null;
  }[];
  mcpServers: {
    name: string;
    transport: string;
    command: string | null;
    url: string | null;
    /** JSON objects; may hold credentials, so only their keys are ever shown. */
    env: string | null;
    headers: string | null;
    scope: string;
    /** The MultiZone project whose `.mcp.json` it is in; null for what `~/.claude.json` sets up. */
    project: string | null;
  }[];
}

/** A zone's built-in toolset in one pick (0.20.0) — Rust's `tools::presets`.
 *  Never touches MCP tools. `readOnly` goes on the zone's tool config. */
export interface ToolPreset {
  id: string;
  label: string;
  description: string;
  tools: string[];
  readOnly: boolean;
}

export interface ToolFunctionInfo {
  /** The group id stored in a zone's `toolsEnabled`. */
  toolId: string;
  /** The function name the model calls. */
  name: string;
  /** The shipped description an override replaces. */
  description: string;
  /** A read-only zone's model is offered it; not said by a computer before 0.23.18. */
  readOk?: boolean;
}

/**
 * Per-zone, per-tool call counters (0.9.3). Every tool in a zone's set costs
 * context on every turn, so these exist to show which ones actually earn it.
 */
export interface ToolUsage {
  zoneId: string;
  /** The function name the model called, e.g. "read". */
  toolName: string;
  calls: number;
  errors: number;
  lastUsedAt: number;
}

/** One path a checkpoint covers (0.10.1). */
export interface CheckpointFile {
  /** Absolute, normalised — the key a restore is addressed by. */
  path: string;
  /** The path as the assistant wrote it, which is what the user recognises. */
  displayPath: string;
  /** What the turn did: `created` · `changed` · `deleted`. */
  change: "created" | "changed" | "deleted";
  /** Set when the prior contents could not be captured, and why. */
  unstorable: string | null;
  /** The file has changed since the assistant wrote it — restoring would
   *  discard that change, so the UI says so before offering the button. */
  diverged: boolean;
  /** With `diverged`: the answer was cut off before it was noted how it left the file, so it only may have changed since. */
  leftUnknown?: boolean;
  /** Going back past this turn would leave the file as found: someone else edited it. */
  leftByRewind: boolean;
  /** Back as it was before the turn: nothing left to undo. */
  undone: boolean;
}

/** The reviewer's setting (0.24). No provider: the answering zone's, on its
 * side model; a provider with no model: its default model. */
export interface ReviewSetting {
  enabled: boolean;
  providerId?: string;
  model?: string;
}

export interface BrainSetting {
  enabled: boolean;
  embedProviderId?: string | null;
  embedModel?: string | null;
  extract: boolean;
  extractProviderId?: string | null;
  extractModel?: string | null;
  /** Also read chats not active in the last 14 days for decisions (default: only recent and new chats). */
  extractOlder?: boolean;
  quietMinutes: number;
  perHour: number;
}

export type BrainKind = "chat" | "board" | "memory" | "file" | "email";

/** A mailbox that can be put in Everything (off until opted in). */
export interface BrainMailSource {
  id: string;
  kind: "imap" | "gmail";
  label: string;
  via: string;
  defaultFolder: string;
  enabled: boolean;
  folder: string | null;
  fromDate: number | null;
  facts: boolean;
  indexed: number;
  error: string | null;
  syncedAt: number | null;
}

/** One indexed email, for the read view. */
export interface BrainMail {
  id: string;
  subject: string;
  from: string;
  to: string;
  at: number;
  folder: string | null;
  body: string;
  attachments: { name: string; text: string }[];
  sourceId: string;
}

/** One passage found in Everything. `ref` is where to open it: a message id or a board item id. */
export interface BrainHit {
  kind: BrainKind;
  sourceId: string;
  title: string;
  ref: string | null;
  at: number;
  /** A line or two in plain words, from where it matches best. */
  text: string;
  /** The words that matched, for highlighting. */
  marks?: string[];
  projectId: string | null;
  path: string | null;
}

/** A decision or to-do taken from a chat, an email or a meeting notebook. */
export interface BrainFact {
  id: string;
  kind: "decision" | "todo";
  text: string;
  chatId: string;
  chatTitle: string;
  messageId: string | null;
  at: number;
  /** Set when the fact was read out of an email (then chatId is empty and chatTitle the subject). */
  mailId?: string | null;
  /** Set when it is in a meeting notebook's write-up: its board (then chatId is empty, chatTitle the notebook's name). */
  boardId?: string | null;
}

export interface BrainSource {
  n: number;
  kind: "decision" | "todo" | BrainKind;
  sourceKind: BrainKind;
  sourceId: string;
  ref: string | null;
  title: string;
  at: number;
  text: string;
  path?: string | null;
}

export interface BrainAnswer {
  answer: string | null;
  sources: BrainSource[];
  note?: string;
  error?: string;
}

/** A person or topic found in Everything (docs/SECOND_BRAIN.md, phase 4). */
export interface BrainEntity {
  id: string;
  kind: "person" | "topic";
  name: string;
  hidden: boolean;
  aliases: string[];
  emails: string[];
  /** How many chats, emails and notebooks they are in. */
  sources: number;
  lastAt: number;
}

export interface BrainEntityItem {
  kind: BrainKind;
  sourceId: string;
  title: string;
  ref: string | null;
  at: number;
  text: string;
}

/** A person's or topic's page: what they are in, over time. */
export interface BrainEntityPage {
  id: string;
  kind: "person" | "topic";
  name: string;
  hidden: boolean;
  aliases: string[];
  emails: string[];
  facts: BrainFact[];
  chats: BrainEntityItem[];
  boards: BrainEntityItem[];
  emailsList: BrainEntityItem[];
  other: BrainEntityItem[];
  notebookLines: { notebookId: string; boardId: string; title: string; speaker: string; text: string; start: number; at: number }[];
}

export interface BrainStatus {
  enabled: boolean;
  sources: Partial<Record<BrainKind, { documents: number; chunks: number }>>;
  pendingChanges: number;
  /** How far the change log has been read. */
  readTo: number;
  embedding: { providerId: string; model: string } | null;
  embeddingNote: string | null;
  /** The providers it can embed with (absent from an older computer). */
  localProviders?: string[];
  search: string;
  waitingForVectors: number;
  extract: boolean;
  facts: Partial<Record<"decision" | "todo", number>>;
  people?: number;
  topics?: number;
  optedOut: { chats: string[]; projects: string[] };
}

export interface ReviewFinding {
  severity: "high" | "medium" | "low";
  file?: string;
  line?: number;
  text: string;
}

/** One review of one response (0.24): `GET /api/reviews/:id`. */
export interface Review {
  id: string;
  chatId: string;
  turnId: string;
  /** The response's last message: the card sits under its turn. */
  messageId: string | null;
  status: "running" | "ok" | "issues" | "failed";
  findings: ReviewFinding[];
  /** What Fix puts in the composer, for issues. */
  fixPrompt: string | null;
  error: string | null;
  subchatId: string | null;
  providerId: string | null;
  model: string | null;
  dismissed: boolean;
  createdAt: number;
  updatedAt: number;
}

/** Deep research with one agent (0.22.x): `GET /api/research/:id`. */
/** One candidate of a compete run (0.23.3). Its diff text is `competeDiff`. */
export interface CompeteCandidate {
  k: number;
  /** null: told to find a cause other than the listed ones. */
  diagnosis: { title: string; hypothesis: string; where: string } | null;
  subchatId: string;
  copy: { dir: string; method: "clone" | "worktree" | "copy" } | null;
  status: "working" | "testing" | "done" | "failed" | "stopped";
  tokens: number;
  costUsd: number | null;
  tests: { regressions: string[]; fixed: string[]; passed: boolean } | null;
  testTail: string;
  reproCommand: string | null;
  reproFiles: string[];
  crossPassed: number;
  ownRepro: boolean;
  diffStat: { files: string[]; added: number; removed: number };
  summary: string;
  error: string | null;
  /** Where its time goes (BZ 6): its turn's start and end (ms), tool calls so far, the latest
   * while it works, and the most repeated call with its count once one repeats (more than twice). */
  startedAt?: number;
  endedAt?: number | null;
  steps?: number;
  activity?: string;
  repeated?: [string, number] | null;
  /** Its own test run passed as its turn ended. */
  passed?: boolean | null;
  stoppedByLead?: boolean;
}

/** A compete run (0.23.3): candidates fixing one issue in copies, ranked by tests, one picked. */
export interface CompeteRun {
  id: string;
  chatId: string;
  status: "armed" | "running" | "ranked" | "applied" | "stopped" | "failed";
  task: string;
  testCommand: string | null;
  n: number | null;
  candidates: CompeteCandidate[];
  /** Candidate numbers, best first. */
  ranking: number[];
  winner: number | null;
  reason: string | null;
  review: { findings?: { severity: string; file?: string; line?: number; text: string }[]; fixed?: boolean; error?: string } | null;
  tokens: number;
  costUsd: number | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface ResearchRun {
  id: string;
  chatId: string;
  turnId: string | null;
  question: string;
  status: "queued" | "running" | "done" | "stopped";
  maxSearches: number;
  maxFetches: number;
  searches: number;
  fetches: number;
  queries: string[];
  /** The pages read, numbered as the answer cites them. */
  sources: { n: number; url: string; title: string }[];
  subQuestions: string[];
  notes: { text: string; sources: number[] }[];
  stopReason: "budget" | "answered" | "ended" | "replaced" | "cancelled" | "interrupted" | "dry" | "stuck" | "nudges" | "limit" | `failed: ${string}` | null;
  answerMessageId: string | null;
  createdAt: number;
  updatedAt: number;
  /** Team research (0.23.3): this run may split; a part names its lead and its sub-chat. */
  team?: boolean;
  parentRunId?: string | null;
  subchatId?: string | null;
  /** A team lead's parts, once it has split. */
  parts?: ResearchRun[];
}

/** `GET /api/quick` (0.22.2). `registered` is false when another app holds the shortcut. */
export interface QuickStatus {
  enabled: boolean;
  shortcut: string;
  registered: boolean;
  error: string | null;
  visible: boolean;
}

/** One file a turn changed, found by diffing its folders before and after (0.22.1). */
export interface ChangedFile {
  /** Absolute. */
  path: string;
  /** Relative to the chat folder it is in. */
  displayPath: string;
  change: "created" | "changed" | "deleted";
  added?: number;
  removed?: number;
  /** The tool call after which the change first showed. */
  toolCallId?: string;
}

/** One turn's changed files (`GET /api/chats/:id/turn-changes`). */
export interface TurnChangeSet {
  turnId: string;
  messageId: string | null;
  zoneId: string | null;
  createdAt: number;
  files: ChangedFile[];
  /** A folder was too big to scan whole, or the turn changed over 500 files. */
  truncated: boolean;
}

/** A turn's worth of file changes, revertible as one (0.10.1). */
export interface Checkpoint {
  id: string;
  chatId: string;
  /** As in `TurnChangeSet`. */
  turnId: string;
  /** The assistant message the turn opened with — where the revert hangs. */
  messageId: string | null;
  /** The participant that did the mutating; null in a single-zone chat. */
  zoneId: string | null;
  createdAt: number;
  /** `createdAt` as a message saved then would have it: later, where the chat's messages run ahead of the clock (absent from an older computer). */
  place?: number;
  /** The tool that opened the checkpoint. */
  label: string | null;
  restoredAt: number | null;
  files: CheckpointFile[];
}

/** What a restore actually did to each path it was asked about. */
export interface RestoredFile {
  path: string;
  displayPath: string;
  /** `restored` · `deleted` · `unchanged` · `conflict` · `skipped`. */
  outcome: string;
  detail: string | null;
}

// ─── Review before apply (0.10.2) ────────────────────────────────────────────

/** One line of a diff. */
export interface DiffLine {
  kind: "context" | "add" | "remove";
  /** 1-based old-side line number; absent for an addition. */
  oldLine: number | null;
  /** 1-based new-side line number; absent for a removal. */
  newLine: number | null;
  text: string;
}

/** A run of changes plus its context — what a reviewer takes or leaves whole. */
export interface Hunk {
  index: number;
  oldStart: number;
  oldLen: number;
  newStart: number;
  newLen: number;
  added: number;
  removed: number;
  lines: DiffLine[];
  /** The hunk's file, when one diff shows a change to several (a multi-file edit). */
  file?: string;
}

/** A proposed change to one path, as the approval prompt shows it. */
export interface FileDiff {
  path: string;
  displayPath: string;
  change: "create" | "modify" | "delete" | "rename";
  hunks: Hunk[];
  added: number;
  removed: number;
  /** Why there is no diff: binary, too large, or nothing changed. */
  note: string | null;
}

/** A change queued by review mode, waiting for the user to apply or discard. */
export interface StagedEdit {
  id: string;
  chatId: string;
  zoneId: string | null;
  path: string;
  displayPath: string;
  /** The tool that proposed it: `write` or `edit`. */
  tool: string;
  createdAt: number;
  /** The file changed on disk after this was queued — applying discards that. */
  diverged: boolean;
  diff: FileDiff;
  /** Shared by the files of one multi-file change; they apply and discard together. */
  changeId: string | null;
}

/** What applying a queued change did. */
export interface ApplyOutcome {
  id: string;
  displayPath: string;
  outcome: "applied" | "conflict" | "failed";
  detail: string | null;
}

/**
 * What happened the last time the app tried to bind the API socket (0.11.0).
 * Persisted rather than reported once, so "enabled" and "actually listening"
 * stop being the same claim.
 */
export interface ApiBindState {
  ok: boolean;
  port: number;
  /**
   * Which address it bound, or tried to (0.17.0). "Switched on" and "on the
   * network" became different facts when the LAN bind landed, and a row that
   * only recorded the port could not tell them apart.
   */
  address: string;
  /** Why the bind failed, in the OS's own words. */
  error: string | null;
  at: number;
}

// ─── Remote access (0.17.0) ──────────────────────────────────────────────────

/** One address the API could bind, as the interface picker shows it. */
export interface NetworkInterface {
  /** The OS's name for it — `Wi-Fi`, `en0`, `eth0`. */
  name: string;
  address: string;
  loopback: boolean;
  /** An RFC1918 or link-local address: a home LAN rather than the internet. */
  private: boolean;
}

/** Where remote access stands, assembled from four facts that used to live in
 *  four different places. */
export interface RemoteStatus {
  apiEnabled: boolean;
  /** Bound to something other than loopback. */
  lan: boolean;
  address: string;
  port: number;
  bound: boolean;
  bindError: string | null;
  /** mDNS is advertising. False when switched off *or* when it failed —
   *  `discoveryError` tells them apart, and a blocked mDNS is not a reason the
   *  phone cannot connect. */
  discovering: boolean;
  discoveryError: string | null;
  /** What a phone should point at, or null when the bind is loopback. */
  baseUrl: string | null;
  interfaces: NetworkInterface[];
  /** False on a machine whose only address is loopback. */
  lanAvailable: boolean;
  /** The web app's https address on the tailnet while Tailscale serves it, and why not when that failed. */
  tailnetUrl: string | null;
  tailnetError: string | null;
}

/** A device that has been through pairing. The token is never here — the
 *  desktop keeps only its hash. */
export interface PairedDevice {
  id: string;
  name: string;
  platform: string;
  createdAt: number;
  lastSeenAt: number | null;
  lastSeenIp: string | null;
  /** Set rather than deleted, so a revoke is visible. */
  revokedAt: number | null;
  /** True for the device making the request — only ever set over the API, and
   *  what stops a phone's device list being five similar names each with a
   *  revoke button. */
  self?: boolean;
}

/** A device that has asked the desktop for a code. */
export interface PairingRequester {
  name: string;
  platform: string;
  address: string;
}

/** The pairing window on the desktop. */
export interface PairingOffer {
  /**
   * `null` while armed and waiting for a device to ask (0.17.4). There is
   * nothing to show yet, and a blank where the code goes is the honest
   * rendering of that.
   */
  code: string | null;
  expiresAt: number;
  /** Wrong guesses left before this code is burned. */
  attemptsRemaining: number;
  /** The device that asked, once one has. `null` for a code the desktop
   *  produced on its own — the QR path, where nothing has identified itself. */
  requester: PairingRequester | null;
}

/** One attempt at pairing, accepted or not. */
export interface PairingAttempt {
  id: string;
  address: string;
  deviceName: string | null;
  ok: boolean;
  reason: string | null;
  createdAt: number;
}

/** The pairing dialog's whole state. */
export interface PairingView {
  offer: PairingOffer | null;
  /** The `multizone://pair` deep link a QR encodes. Null without an offer, or
   *  without a LAN address to name. */
  link: string | null;
  attempts: PairingAttempt[];
}

/** A tool call blocked on a human, as the queue reports it (0.17.0). */
/** One question of an `ask_user` call, as the card draws it. */
export interface AskedQuestion {
  question: string;
  options?: string[];
  recommended?: string | null;
  multi_select?: boolean;
  allow_free_text?: boolean;
}

/** A turn paused on `ask_user`, waiting for these answers (GET /api/questions). */
export interface PendingQuestion {
  id: string;
  chatId: string;
  /** The zone answering beside the chat's own that asked; none is the chat's own. */
  zoneId?: string | null;
  questions: AskedQuestion[];
  requestedAt: number;
}

export interface PendingApproval {
  /** The approval key: the chat id, or `chatId::zoneId` for a perspective. */
  key: string;
  chatId: string;
  zoneId: string | null;
  tool: string;
  /** The call's arguments as the model wrote them, JSON. */
  arguments: string;
  diff: FileDiff | null;
  requestedAt: number;
  /** Seconds before the call denies itself. A queue without this reads a
   *  timeout as a bug. */
  /** null: waits until answered (asking to plan first). */
  expiresInSecs: number | null;
}

/** What the checkpoint store is holding, for Settings → Data (0.10.0). */
export interface CheckpointUsage {
  checkpoints: number;
  files: number;
  /** Bytes on disk, counting content shared between checkpoints once. */
  bytes: number;
  /** Creation time of the oldest checkpoint held; null when the store is empty. */
  oldestAt: number | null;
}

/** What a retention pass took away. */
export interface PruneOutcome {
  removedCheckpoints: number;
  removedBlobs: number;
  freedBytes: number;
}

export interface RestoreReport {
  checkpointId: string;
  files: RestoredFile[];
  /** The checkpoint taken of the restore itself, so undo is undoable. */
  undoCheckpointId: string | null;
}

/** The outcome of a rewind: what moved, and the mark it can be undone from. */
export interface RewindReport {
  /** Null when the rewind found nothing to undo, and so left no trace. */
  markId: string | null;
  reports: RestoreReport[];
}

/** Whether a chat has a rewind that can be walked forward again. */
export interface RewindStatus {
  canForward: boolean;
  /** Paths the forward step would put back. */
  forwardFiles: number;
  /** When the rewind that left this mark was taken. */
  forwardAt: number | null;
  /** The message it was taken at — the way forward is offered in the same place
   *  the user asked to go back. */
  forwardMessageId: string | null;
}

/** Groups the zone editor's tool list is sorted into, in display order (0.9.0). */
export const TOOL_CATEGORIES = ["Files", "Web", "Knowledge", "Agents", "System"] as const;
export type ToolCategory = (typeof TOOL_CATEGORIES)[number];

export interface ToolInfo {
  /** Machine id stored in a zone's `toolsEnabled`. Must match Rust's `ToolId::as_str`. */
  id: string;
  /** Human-facing name shown in the UI — never sent to the model. */
  label: string;
  description: string;
  safety: ToolSafety;
  category: ToolCategory;
  /** Deprecated tools kept only so existing zones/history still resolve their
   *  label. Hidden from the tool picker; never offered on new or edited zones. */
  hidden?: boolean;
}

/**
 * Every built-in tool a zone can enable. `label`/`description` are for the user;
 * the model sees the machine names and the descriptions written in the Rust tool
 * definitions. Renamed ids keep working via the alias map in Rust's
 * `ToolId::from_str`, so a zone saved before a rename still resolves.
 */
export const ALL_TOOLS: ToolInfo[] = [
  // Files
  { id: "file_system",  label: "Read & write files",  category: "Files", safety: 1, description: "Read a file, list a folder, make a file and change parts of one, in the project folder and any folder you gave access to." },
  { id: "file_search",  label: "Find files by name or contents", category: "Files", safety: 1, description: "Find files by name, or by an exact word inside them. Knowledge searches by meaning instead." },
  { id: "file_manage",  label: "Rename, move & delete files",    category: "Files", safety: 2, description: "Rename, move, copy and delete files, and make folders. Every delete asks for your approval." },
  { id: "present_file", label: "Show a file in the chat",        category: "Files", safety: 0, description: "Show a file it made in the chat. Web pages show live; other files get a card that opens them." },

  // Web
  // The single-provider `web_search` and the `extract` page reader were removed
  // at 1.0 — `smart_search` and `smart_fetch` below do the same jobs keylessly
  // and more reliably. Their ids still resolve (to the replacements) in the Rust
  // `ToolId::from_str`, so a zone that predates the change keeps its capability;
  // for a paid provider, connect a search MCP.
  // Hound-based searching tools — https://github.com/dondai1234/master-fetch
  { id: "smart_search", label: "Search the web",      category: "Web", safety: 1, description: "Search the web through a few independent engines (Yandex, DuckDuckGo, Bing, Brave, Yahoo, Ecosia), with Wikipedia, Hacker News and Stack Overflow when they refuse. Free, with no key. For a paid one like Tavily, connect its MCP server." },
  { id: "smart_fetch",  label: "Fetch a page or PDF", category: "Web", safety: 1, description: "Read web pages and PDFs in full, or only the parts that matter. It can't read a page that needs JavaScript, and says so." },
  { id: "smart_crawl",  label: "Crawl a site",        category: "Web", safety: 1, description: "Follow links within one site and read several pages, the most useful first. Good for a site's help or manual." },
  { id: "http_request", label: "Call an API",         category: "Web", safety: 2, description: "Send a request to any web address and get the raw answer, for services rather than pages. You see each request and approve it first." },

  // Knowledge
  { id: "skills",       label: "Skills",              category: "Knowledge", safety: 0, description: "Use the instructions in your skills when a task calls for them, and write a new skill when it works out something worth keeping (off until you have read it)." },
  { id: "memory",       label: "Remember things",     category: "Knowledge", safety: 0, description: "Save, read and delete facts, kept for this chat, this project or every chat." },
  { id: "compact",      label: "Shorten a long chat", category: "Knowledge", safety: 1, description: "Shrink what the model reads again in a long chat: cut old tool output for free, or sum up the earlier messages. You still see the whole conversation." },
  { id: "context_usage", label: "Read its own context meter", category: "Knowledge", safety: 0, description: "See the figures in the workspace panel's Context section: what the next message is made of, what the chat has used and how full the model is. Then it can say why a chat is expensive." },

  { id: "browser",      label: "Use a browser",       category: "Web", safety: 1, description: "Drive your installed Chrome or Edge in a throwaway profile with none of your logins: open pages, look, click, type, scroll and read. You watch it live in the Browser pane, and can take over or open it in a window of its own. Submitting a form, signing in or paying follows the Submit approval rule (asks unless allowed). The profile is deleted when it closes." },
  { id: "boards",       label: "Drawing boards",      category: "Knowledge", safety: 1, description: "Read your drawing boards as text, and add sticky notes, boxes, arrows or a Mermaid flowchart to one (or a new board) while you watch. Off in most zones: it changes what is on your boards, though you can undo it there." },
  { id: "google",       label: "Gmail & Calendar",     category: "Knowledge", safety: 1, description: "Search and read your Gmail and list your Google Calendar events. With drafts turned on in Settings → Connections, Gmail & Calendar, it can also put a draft in your Gmail Drafts, which you see and approve first; it never sends. Needs Google connected there. Mail goes to the zone's model provider, so pick a local model for private mail." },
  { id: "github",       label: "Comment on GitHub",    category: "Web", safety: 2, description: "Post a comment on, or add a label to, a GitHub issue or pull request. Every one asks you first and shows exactly what will be posted where. Uses the token of a GitHub automation watching that repository (Settings → Automations), which needs write access to issues." },

  // Agents
  { id: "subchat",      label: "Ask other zones", category: "Agents", safety: 1, description: "Give a task to another zone, talk with it and read what it did. Multizone needs this. Several can work at once while the lead carries on." },
  { id: "teamwork",     label: "Work alongside other zones", category: "Agents", safety: 0, description: "Let several zones edit one project at once, with a shared board for decisions. They can't overwrite each other: an edit that clashes is refused and shown. Turn it on for every zone in the team." },
  { id: "plan",         label: "Plan a multi-step task",  category: "Agents", safety: 0, description: "Keep a visible checklist of the steps in a long task, ticking them off as it goes. Helps the assistant stay on track and shows you what it is doing." },
  { id: "ask_user",     label: "Ask you a question",      category: "Agents", safety: 0, description: "Pause and ask you a clarifying question, with answer buttons, instead of guessing." },
  { id: "switch_zone",  label: "Switch zone",             category: "Agents", safety: 1, description: "List your zones and switch this chat to a better-suited one mid-conversation." },

  // System
  { id: "render_graph", label: "Charts & graphs",  category: "System", safety: 0, description: "Draw charts, diagrams and maths functions in the chat." },
  { id: "date_time",    label: "Check the date & time",    category: "System", safety: 0, description: "Look up the current date and time." },
  { id: "manage_tags",  label: "Tag this chat",            category: "System", safety: 0, description: "Create tags and apply them to this chat so it is easier to find later." },
  { id: "code_exec",    label: "Run code",                 category: "System", safety: 2, description: "Run Python, Node, Bash or PowerShell code with the same rights as you. It is held to the project only when the shell sandbox is on." },
  { id: "shell_exec",   label: "Run terminal commands",    category: "System", safety: 2, description: "Run any command in the chat's folder. The most powerful and most dangerous tool here." },
  { id: "terminal",     label: "Keep terminals open",      category: "System", safety: 2, description: "Start terminals that keep running between messages, like a dev server or a log, then read them and type into them. They stay open until stopped or you close the app." },
  { id: "wsl_exec",     label: "Run Linux commands (WSL)", category: "System", safety: 2, description: "Run Linux commands in WSL, one by one or in a shell that stays open for this chat. WSL must be installed." },
  { id: "schedule",     label: "Schedule runs",           category: "System", safety: 2, description: "Set prompts to run later or again and again: a reminder, a daily check, a progress report. You approve every run it schedules, and Settings → Automations lists them." },
  { id: "app_control",  label: "Change MultiZone itself",  category: "System", safety: 2, description: "Read and change MultiZone: switch to dark mode, make a zone, add a provider, file a chat under a project. It can do what you can do in the app and no more. You approve every change; reading needs no approval." },
];

/**
 * One message matching a cross-chat search (0.15.0). `snippet` carries the
 * matched terms wrapped in STX/ETX control characters rather than markup, so it
 * can be rendered as plain text without a message being able to inject markup
 * of its own; see `splitSnippet`.
 */
export interface SearchHit {
  messageId: string;
  chatId: string;
  chatTitle: string;
  /** Set when the hit is in a sub-agent or a branch rather than a top-level chat. */
  parentChatId: string | null;
  role: string;
  snippet: string;
  createdAt: number;
}

/**
 * How much of a conversation a fork carries (0.15.2).
 *
 * - `visible` — this chat's thread up to the pivot. The original behaviour.
 * - `branches` — the above, plus the branches and sub-agent runs hanging off it.
 * - `all` — the whole transcript including later turns, plus every child chat.
 */
export type ForkScope = "visible" | "branches" | "all";
export const FORK_SCOPES: readonly ForkScope[] = ["visible", "branches", "all"];

/** A resource offered by an MCP server (0.15.3) — context, not capability. */
export interface McpResource {
  uri: string;
  name: string;
  description: string | null;
  mimeType: string | null;
}

/** A prompt template offered by an MCP server (0.15.3) — a slash command. */
export interface McpPrompt {
  name: string;
  description: string | null;
  /** `{ name, description?, required? }` per the MCP spec. */
  arguments: { name: string; description?: string; required?: boolean }[];
}

/** One declared parameter of a saved run (0.15.4). */
export interface RunParam {
  name: string;
  label?: string;
  description?: string;
  default?: string;
  required?: boolean;
}

/**
 * A saved parameterised run (0.15.4) — the task, the way a zone is the worker.
 * `paramsJson` is the stored JSON; use `runParams()` to read it.
 */
export interface SavedRun {
  id: string;
  name: string;
  description: string | null;
  template: string;
  paramsJson: string;
  zoneId: string | null;
  createdAt: number;
  updatedAt: number;
}

/** The declared parameters of a run, or none if the column is unreadable. */
export function runParams(run: SavedRun): RunParam[] {
  let declared: RunParam[] = [];
  try {
    const v = JSON.parse(run.paramsJson);
    if (Array.isArray(v)) declared = v as RunParam[];
  } catch {
    // An unreadable list still leaves the template's blanks to ask for.
  }
  // A run saved before blanks were declared on save still asks for them (as the backend's `with_blanks`).
  const out = [...declared];
  for (const m of run.template.matchAll(/\{\{(.*?)\}\}/gs)) {
    const name = m[1].trim();
    if (name && !out.some((p) => p.name === name)) out.push({ name, required: true });
  }
  return out;
}

/** What a run's template produces for a set of values. */
export interface RenderedRun {
  prompt: string;
  missing: string[];
  zoneId: string | null;
}

// ── Terminals (0.17.9) ──────────────────────────────────────────────────────

/** One of the chat's long-lived terminals, as `list_terminals` reports it. */
export interface TerminalInfo {
  id: string;
  name: string;
  shell: string;
  command: string | null;
  cwd: string | null;
  running: boolean;
  exitCode: number | null;
  cursor: number;
  idleMs: number;
  createdAt: number;
}

/** One follow-read of a terminal. */
export interface TerminalRead {
  output: string;
  cursor: number;
  running: boolean;
  exitCode: number | null;
  gap: boolean;
}

// ── Workspace files (0.17.9) ────────────────────────────────────────────────

/** One file's text, as the workspace viewer reads it (0.17.9). */
export interface FileText {
  path: string;
  name: string;
  size: number;
  content: string;
  binary: boolean;
  modifiedMs: number | null;
  /** What its first bytes say it is written in: "utf-16le", "utf-16be" or "utf-8-bom". */
  encoding?: string | null;
}

export interface DirEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number | null;
  modifiedMs: number | null;
}

// ── Paths handed to a chat (0.19.3) ──────────────────────────────────────────

export type ChatPathSource = "drop" | "paste" | "picker" | "launch";

/** A folder or file a chat may reach beyond its working directory. */
export interface ChatPath {
  path: string;
  isDir: boolean;
  source: ChatPathSource;
  createdAt: number;
  /** False once it has been moved or deleted — shown as stale. */
  exists: boolean;
  /** Granted on a parent chat; read-only here. */
  inherited: boolean;
}

export interface PathStat {
  exists: boolean;
  isDir: boolean;
  /** Canonical form, when it exists. */
  path: string | null;
}

export interface ProjectMatch {
  projectId: string;
  name: string;
  directory: string;
  /** The path is the project directory itself, not somewhere inside it. */
  exact: boolean;
}

export interface PathContext {
  path: string;
  isDir: boolean;
  project: ProjectMatch | null;
  looksLikeProject: boolean;
}

// ── Thinking (0.17.9) ───────────────────────────────────────────────────────

export type ThinkingEffort = "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max";

/**
 * How one model is asked to think, from `thinking_profile`. `control` says
 * which knob exists: `effort` (reasoning_effort with `levels`), `toggle` (a
 * local server's enable_thinking), `inline` (Gemma's tags, no parameter),
 * `always` (reasons regardless) or `none` (no reasoning mode at all).
 */
/** How a model is asked to think — see `llm::thinking::Control`. */
export type ThinkingControl =
  | "effort" | "reasoning_object" | "thinking_object" | "enable_thinking"
  | "toggle" | "inline" | "always" | "none" | "budget";

export interface ThinkingProfile {
  family: string;
  control: ThinkingControl;
  levels: string[];
  canDisable: boolean;
  note: string;
}

/** A run the app did not finish: it closed mid-run, or the provider went away (0.22.0). */
export interface InterruptedRun {
  chatId: string;
  chatTitle: string;
  turnId: string;
  /** "stopped": the user pressed Stop; offered as Continue in its own chat only (0.23.3). */
  /** "gave_up": MultiZone stopped waiting for a usage limit; `error` is what it said then. */
  reason: "crash" | "outage" | "stopped" | "failed" | "gave_up";
  error: string | null;
  at: number;
}

/** What a chat's last run left behind (`chat_turn_state`, 0.22.0). */
export interface TurnState {
  running: boolean;
  /** The chat's own answer is still being written; false while only the zones beside it work. */
  answering?: boolean;
  interrupted: InterruptedRun | null;
  /** The last turn failed outright and nothing has happened since: the red card and its Retry, kept across a reload (reason "failed"). */
  failed: InterruptedRun | null;
  runaway: { id: string; label: string; zoneId: string | null; at: number }[];
  /** The token limit stopped the latest turn and is still in force: its card, kept across a reload. */
  spendStop?: { spent: number; cap: number; midTurn: boolean; at: number } | null;
  /** Why an automation's daily limit stopped the latest turn. */
  stopNote?: { text: string; at: number } | null;
  /** Told in the latest turn: that the model has no more room for the chat's oldest messages. Not said by an older version. */
  leftOut?: { text: string; at: number }[];
  /** Waiting for the plan's usage limit to reset (0.23.0). */
  limitResume: LimitResume | null;
  /** The provider an unattended run is waiting on for a free slot, when this is asked mid-wait. */
  queuedFor?: string | null;
  /** It asks before anything with an effect, whatever its zone allows (Run once): for good, or until your next message. */
  asksFirst?: "always" | "now" | null;
  /** What is being written now, as far as it goes. */
  writing?: import("./catchUp").Writing[];
  /** How long each running lane's turn has been writing (ages, not clock times). */
  timings?: import("./joinTurn").Timing[];
  /** The zones beside the chat's own whose turns run now. Not said by an older version. */
  lanes?: string[];
}

/** A chat waiting out a usage limit: the continue message goes at `resetsAt` + 1 min. */
export interface LimitResume {
  chatId: string;
  zoneId: string | null;
  resetsAt: number;
  attempts: number;
  createdAt: number;
}

/** One rate window of a plan (`rate_limit_info.unifiedWindows`). `resetsAt` is in seconds. */
export interface PlanWindow {
  utilization?: number;
  resetsAt?: number;
  status?: string;
}

/** A chat's snapshot of its zone (`GET /api/chats/:id/zone-snapshot`, 0.23.3). */
export interface ZoneSnapshot {
  zoneId: string;
  takenAt: number;
  /** The zone was edited since and a role field differs. */
  stale: boolean;
  changed: string[];
  promptDiff: FileDiff | null;
  /** The zone as the chat keeps it, and as it is now (null once deleted). */
  snapshot: Zone;
  current: Zone | null;
}

/** One day's tokens for a provider, zone and model (`GET /api/usage/history`). */
export interface UsageDay {
  day: string;
  providerId: string;
  providerName: string | null;
  zoneId: string;
  zoneName: string | null;
  model: string;
  requests: number;
  inputTokens: number;
  cachedInputTokens: number;
  /** Of inputTokens, those written to the cache, and of those the ones kept for an hour. */
  cacheWriteTokens: number;
  cacheWrite1hTokens: number;
  outputTokens: number;
  /** Dollars: what the provider reported, else priced from `modelPrices`, else 0 for a model on your own computer or network; null when none is known. */
  cost: number | null;
  costSource: "reported" | "price" | "free" | null;
}

/** Dollars per million tokens; cached input falls back to the input price. */
export interface ModelPrice {
  input: number;
  cachedInput?: number;
  /** A cache write, 5-minute or unknown (default 1.25× input), and one kept an hour (2×). Set through the API. */
  cacheWrite?: number;
  cacheWrite1h?: number;
  output: number;
}

export interface PlanSample {
  window: "five_hour" | "seven_day";
  utilization: number;
  /** Unix seconds. */
  resetsAt: number;
  status: string;
  /** Unix ms. */
  seenAt: number;
}

/** `GET /api/usage/projects` (0.23.13). */
export interface ProjectUsage {
  /** The first day counted by project, or null. */
  since: string | null;
  /** Highest cost first; chats in no project (projectId null) last. `cost` is null when nothing says what it cost. */
  projects: { projectId: string | null; name: string | null; tokens: number; cost: number | null; unpriced: boolean }[];
}

/** `GET /api/usage/history` (0.23.3). */
export interface UsageHistory {
  /** The computer's own date, as its days are named; not said by one before 0.23.17. */
  today?: string;
  since: string | null;
  plans: Record<string, {
    samples: PlanSample[];
    windows: { window: string; resetsAt: number; peak: number; hitLimit: boolean }[];
  }>;
  daily: UsageDay[];
}

/** "Your plan is going unused", with a run ready for `POST /api/schedules`. */
export interface UsageNudge {
  cli: string;
  unusedPct: number;
  resetsAt: number;
  timeOfDay: string;
  sentence: string;
  templates: { name: string; prompt: string }[];
  suggestedRun: ScheduleInput;
}

/** One CLI's trends (`GET /api/usage/trends`). */
export type UsageTrends = Record<string, {
  fiveHour: { opened: number; avgPeak: number; hitLimit: number };
  weekly: { used: number; projected: number; unused: number; resetsAt: number; msLeft: number } | null;
  /** Each day's rise in weekly use and the adaptive daily average after it, in % of the weekly plan (last 28 days). */
  daily: { day: string; pct: number; avgPct: number | null }[];
  /** % of the weekly plan a day, recent days weighted most. */
  dailyAvgPct: number | null;
  /** Where the week ends if every day to the reset is average, in %. */
  projectedWeekPct: number | null;
  /** The allowance left after that projection, in %. */
  headroomPct: number | null;
  /** Rises in weekly use, Mon first. */
  byWeekday: number[];
  byHour: number[];
  elsewhere: number;
  sentences: string[];
  nudge: UsageNudge | null;
}>;

/** The latest plan usage a CLI reported (`GET /api/plan-usage`), keyed by program. */
export type PlanUsage = Record<string, {
  status?: string;
  resetsAt?: number;
  rateLimitType?: string;
  unifiedWindows?: { five_hour?: PlanWindow; seven_day?: PlanWindow };
  seenAt: number;
}>;

/** One pen or highlighter stroke on a board: `p` is x, y, pressure (0–1) triples in board units. */
export interface BoardStroke {
  c: string;
  w: number;
  p: number[];
  /** A highlighter: drawn translucent, under the ink. */
  e?: boolean;
  /** A chisel nib: the line is as wide as the flat of the nib is across its way (45 degrees), thin along it. */
  nib?: "chisel";
  /** Opacity, 0.1 to 1 (when absent 1, a highlighter 0.4). */
  o?: number;
}
/** A shape snapped from a stroke: a line or arrow from (x1, y1) to (x2, y2), a rectangle or ellipse in that box. */
export interface BoardShape {
  t: "shape";
  k: "line" | "arrow" | "rect" | "ellipse" | "diamond" | "poly";
  /** A regular polygon's sides (`poly`), 3 to 12; the default is 6. */
  n?: number;
  /** A line's head at its end (`he`) and at its start (`hs`): an open V, a filled triangle, a dot, or none. An arrow's end is an open V unless said. */
  he?: "open" | "closed" | "dot" | "none"; hs?: "open" | "closed" | "dot" | "none";
  c: string; w: number; x1: number; y1: number; x2: number; y2: number;
  /** Names the item so a connector can stay attached to it. */
  id?: string;
  /** A closed shape's label, centred inside; a connector's, at its middle. */
  s?: string;
  /** The label's font size in board units. */
  size?: number;
  /** A line or arrow's ends: the `id`s of the items it stays attached to, which it follows. */
  a?: string; b?: string;
  /** Connected (The Grid, step 4): an arrow into a chat card that hands what it starts on to that chat's next message.
   * Set when the board's owner draws it into the card, or with Connect; an agent's or a guest's save can't set it (src-tauri handover.rs). */
  cn?: boolean;
  /** A wire's ends tied to a part: which of its terminals (a key of the symbol's pins). */
  ap?: string; bp?: string;
  /** Where on `a` / `b` an end that was put on its edge is held, as fractions of its unturned box (the original's snap "on"); without, the end faces the other end. */
  af?: [number, number]; bf?: [number, number];
  /** A closed shape's section hatching: up to the right (true), down to the right (`back`), or both (`cross`). */
  hatch?: boolean | "back" | "cross";
  /** A line's heads, scaled: 0.7 (S), 1 (M, the default), 1.4 (L) or 2 (XL), as the original's head size. */
  hz?: number;
  /** A connector's route: straight (the default) or with right angles. */
  r?: "elbow";
  /** A rectangle's corner radius (the original draws new ones at 10). */
  rr?: number;
  /** A closed shape's fill: a CSS colour or "ink"; none when absent. */
  f?: string;
  /** The line style: 1 dashed, 2 dotted, 3 centre line (dash-dot), 4 hidden line (short dashes); solid when absent. */
  dash?: 1 | 2 | 3 | 4;
  /** Opacity, 0.1 to 1 (1 when absent). */
  o?: number;
  /** A box shape's turn about its middle, in radians clockwise (the box x1..y2 is the shape before turning). */
  rot?: number;
  /** A line or arrow drawn through more points (a polyline, or a moment's arc): x, y pairs from (x1, y1) to (x2, y2). */
  pts?: number[];
  /** A straight line or arrow bent (the original's `curve`): where its middle sits, as fractions of the chord along it and across it (to the left of travel on screen is negative), so the bend survives moving, stretching and turning. */
  cv?: [number, number];
}
/** Text on the board: (x, y) is its top-left; `size` is its font size in board units. */
export interface BoardText { t: "text"; id?: string; /** a calc block: each line is a sum, and its answer is drawn after it */ calc?: boolean; x: number; y: number; s: string; c: string; size: number; /** the original's Hand font; Clean (sans) when absent */ font?: "hand"; /** lines centred or to the right of the widest; left when absent */ al?: "c" | "r";
  /** a width the words wrap to (dragged out with the text tool, as the original's); grows with the words when absent */ w?: number }
/** A sticky note: a coloured box (`bg`) with text. */
export interface BoardNote { t: "note"; id?: string; x: number; y: number; w: number; h: number; s: string; bg: string }
/** A pasted picture, as a data URL. */
export interface BoardImage { t: "image"; id?: string; /** cropped: the part of the picture shown, as fractions [left, top, right, bottom] of the whole */ cr?: [number, number, number, number]; x: number; y: number; w: number; h: number; /** a data URL, or `blob:<sha256>` for one kept beside the board (read with `pictures: "refs"`; components/Board/paint.ts fetches it) */ src: string; /** mirrored left to right, top to bottom */ fx?: boolean; fy?: boolean; /** a PDF page placed from this file (absolute path) and its 1-based number, so it can be drawn sharper when zoomed */ pdf?: string; pn?: number;
  /** made by an agent in this chat and put beside its card (The Grid, step 5): what it shows is the chat's, so guests and pictures of the board get a private box */ from?: string;
  /** a guest put it here from an address: it loads only once it is asked for (lib/webPictures) */ ask?: true }
/** A dimension line: it measures (x1, y1) to (x2, y2), drawn `off` board units to one side, and reads the length in the board's unit (or `s`). */
export interface BoardDim { t: "dim"; c: string; w: number; x1: number; y1: number; x2: number; y2: number; off: number; s?: string;
  /** a radius (centre to the circle) or a diameter (across it) instead of a length; read with R or Ø */
  k?: "r" | "d";
  /** an end attached to an item: its id and where on its box (fractions of its unturned width and height); the end follows it */
  ar?: [string, number, number]; br?: [string, number, number] }
/** A ruler: a ticked strip along (x1, y1) to (x2, y2), marked in the board's unit. */
export interface BoardRuler { t: "ruler"; c: string; x1: number; y1: number; x2: number; y2: number }
/** A protractor reading: the angle at the vertex (x, y) between the arms to (x1, y1) and (x2, y2). */
export interface BoardAngle { t: "angle"; c: string; w: number; x: number; y: number; x1: number; y1: number; x2: number; y2: number }
/** A drawing symbol (a resistor, a gate, a spring…) from the palette, stretched to the box; `s` is its label. */
export interface BoardSymbol { t: "symbol"; id?: string; kind: string; c: string; x: number; y: number; w: number; h: number; s?: string; /** turned about its middle, radians clockwise (a part laid along a slanted drag) */ rot?: number }
/** A plot of y = f(x) for each of `fns` over x0 to x1, in the box; the y range follows the curves unless y0 and y1 are set. `deg`: trig takes degrees. */
export interface BoardGraph {
  t: "graph"; c: string; x: number; y: number; w: number; h: number; fns: string[]; x0: number; x1: number; y0?: number; y1?: number; deg?: boolean;
  /** 3 for a surface z = f(x, y), as the original's: then y0, y1 are the y range, z0, z1 the height (following the surface when absent), and az, el the view, turned about the upright and tilted down (radians) */
  dim?: 3; z0?: number; z1?: number; az?: number; el?: number;
}
/** Typeset maths: `s` is TeX, drawn at (x, y) in a font of `size` board units. */
export interface BoardMath { t: "math"; c: string; x: number; y: number; s: string; size: number }
/** A frame: a named rectangle (`s`) that groups what lies inside it; dragging it carries them, and Present steps through a page's frames one at a time. */
export interface BoardFrame { t: "frame"; id?: string; /** the sheet's own ruling, drawn inside it */ rule?: "lined" | "grid" | "dots"; x: number; y: number; w: number; h: number; s?: string;
  /** A frame that fills itself (The Grid, step 6; src-tauri/src/grid.rs): what it holds, and the chats it has placed. The server fills it. */
  fill?: { by: "project" | "running"; id?: string }; had?: string[] }
/** A chat shown on the board as a live card (The Grid): which chat, where and how big; never what it says. `chat` is "" in
 * the box a guest, a public link or a joined app gets ("Private chat"). `title`, `state` and `words` are set only on the
 * copy an export draws when the chats are to be included, never saved. */
export interface BoardChat { t: "chat"; id?: string; chat: string; x: number; y: number; w: number; h: number; title?: string; state?: string; words?: string;
  /** Placed by the rule of the frame with this id, at `rp` ([dx, dy, w, h] from its corner); moved or sized by hand, it is yours. */
  rf?: string; rp?: number[];
  /** Only on the cards a goal frame lays out in the window (never saved): the goal, which item (none: the lead) and how it is doing. */
  sub?: BoardSub }
/** A goal frame's card, as laid out in the window from the goal (components/Board/chatCards.ts). */
export interface BoardSub { of: BoardGoal; goal: string; item?: string; status?: import("./gridCards").ItemStatus; title?: string; attempts?: number; spent?: number | null; note?: string }
/** A goal shown on the board in detail (The Grid, step 3): which goal, where and how big. The window lays its lead and
 * sub-agents out inside it from the goal; a guest, a public link or a joined app gets it as an empty chat card box. */
export interface BoardGoal { t: "goal"; id?: string; goal: string; x: number; y: number; w: number; h: number }
/** What a widget shows (The Grid, step 7): a list of chats, the chats that need you, today's spend, or a goal's progress. */
export type WidgetKind = "chats" | "needs" | "spend" | "goal" | "goals-week";
/** Which chats a list shows: a zone, a project, a state (needs you, working, done) and words in the name; `goal` is the
 * goal whose progress a "goal" widget shows. */
export interface WidgetFilter { zone?: string; project?: string; state?: "needs" | "working" | "done"; q?: string; goal?: string }
/** A widget on the board: only its kind and filter are stored; the window fills it in from the app. A guest, a public link,
 * a joined app or a picture of the board gets it as an empty private box. */
export interface BoardWidget { t: "widget"; id?: string; kind: WidgetKind; filter?: WidgetFilter; x: number; y: number; w: number; h: number }
/** A tab of the app on the board as a window (The Grid, step 7): `tab` is its tab id (src/lib/tabLayout.ts), `chat` the chat
 * a workspace section (@ws:terminals, @ws:browser, @ws:files, …) is about. Far out a picture of itself, at reading size the
 * real thing; a guest, a public link, a joined app or a picture of the board gets it as an empty private box. */
export interface BoardWindow { t: "window"; id?: string; tab: string; chat?: string; x: number; y: number; w: number; h: number }
/** An automation on the board as a frame of nodes (The Grid, step 8): `trigger` is its id, `at` `np` the places of the nodes
 * moved by hand ({node: [x, y]} inside the frame; on, s1, s2…, if2…). What it does stays in the automation, so the board and
 * the Automations list never disagree. A guest, a public link, a joined app or a picture of the board gets an empty box. */
export interface BoardAuto { t: "auto"; id?: string; trigger: string; x: number; y: number; w: number; h: number; np?: Record<string, [number, number]> }
/** A meeting notebook on the board as a card (docs/NOTEBOOK.md): `notebook` is its id, `tab` what is open in it. A copied card
 * is a second view of the same recording. `keep` is what the server last wrote of it here, for where the recording is not
 * (another device); the words said are never in it. A guest, a public link or a joined app gets an empty private box. */
export interface BoardNotebook { t: "notebook"; id?: string; notebook: string; tab?: NotebookTab; keep?: NotebookKeep; x: number; y: number; w: number; h: number }
export type NotebookTab = "transcript" | "notes" | "todos" | "readings";
/** `at` when it was made, `ms` how long it is, `strip` who spoke most in each equal part (-1: nobody), `names` theirs. */
export interface NotebookKeep { title: string; at?: number; ms?: number; strip?: number[]; names?: string[]; summary?: string; decisions?: string[]; todos?: NotebookTodo[] }
/** Any item: `g` names the group it is in, `pg` is its page's id (none: the first page); `at` is when it was drawn, in ms into the board's recording, and `d` how long a stroke took. */
export type BoardItem = ((BoardStroke & { t: "stroke" }) | BoardShape | BoardText | BoardNote | BoardImage | BoardDim | BoardRuler | BoardAngle | BoardSymbol | BoardGraph | BoardMath | BoardFrame | BoardChat | BoardGoal | BoardWidget | BoardWindow | BoardAuto | BoardNotebook) & { g?: string; pg?: string; at?: number; d?: number; /** locked in place: not picked, moved or erased until unlocked */ lk?: boolean; /** a link to another board (its id), followed from the right-click menu */ ln?: string; /** the item's own id on a shared board, which edits merge by (src/lib/boardLive.ts) */ u?: string };
/** A saved pen: what it draws with, and optionally how the line is steadied (applied to Settings → Boards when it is picked). */
export interface BoardPen { id: string; name: string; tool: "pen" | "highlighter"; colour: string; /** 0 thinnest to 4 thickest (the first three were thin, medium, thick) */ size: 0 | 1 | 2 | 3 | 4; /** An amount, 0 to 0.95; true is 0.6 and false none (pens kept before it was one). */ pressure?: boolean | number; opacity?: number; smoothing?: number; holdMs?: number; nib?: "round" | "chisel" }
export type BoardUnit = "px" | "mm" | "cm" | "in";
export type BoardPaper = "plain" | "lined" | "grid" | "dots";
/** A drawing board (Workings phases 1–2). Lists leave `items` and `strokes` out. */
export interface Board {
  id: string;
  title: string;
  projectId: string | null;
  createdAt: number;
  /** The board's revision too: any change moves it on, a rename as well. */
  updatedAt: number;
  /** When it was last drawn or written on, for lists (`drawnAt` in src/lib/sideList.ts). An app from before 0.23.13 leaves it out. */
  drawnAt?: number;
  /** When it was pinned to the top of the sidebar's Recent list, if it is. */
  pinnedAt?: number;
  paper: BoardPaper;
  /** A CSS colour, or empty for the theme's own. */
  paperColor: string;
  /** What one finger does on touch: draw, or pan. */
  touch: "draw" | "pan";
  /** How a pen's pressure sets the width. */
  pressure: "light" | "normal" | "firm";
  /** What a dimension line reads in, and how many of it one board unit is. */
  unit: BoardUnit;
  scale: number;
  /** `[]` is one page. */
  pages: { id: string; name: string }[];
  /** Length of the sound recorded with the board, when there is one. */
  recordingMs?: number;
  /** The meeting notebook on this board, if it has one. */
  notebookId?: string;
  items?: BoardItem[];
  /** The stroke items without `t`, for older clients. */
  strokes?: BoardStroke[];
  /** Joined from another app's share (live sharing phase 4): saves go to that host; read-only once `ended`. */
  joined?: { host: string; name: string; chatId: string | null; ended: boolean; /** Its sign-in is in the keychain and macOS keeps it shut. */ unread?: boolean; /** Why the host's board is no longer read: it outgrew the limit here. */ tooBig?: string | null };
  /** Read `since` a revision: in place of `items`, how the list went from that revision's to this one's, one delta per write (lib/boardPages.ts applySteps). */
  itemsSince?: ([number, number] | BoardItem)[][];
  /** The room the items take (bytes) and the limit in MB (0 for none); a whole read adds what takes it, in bytes. */
  size?: { bytes: number; limit: number; pictures?: number; ink?: number; recordings?: number };
}

/** One stretch of a notebook's transcript: ms into the audio, the speaker (0 is "Speaker 1"). */
export interface NotebookSeg { start: number; end: number; speaker: number; text: string }
/** A to-do as the notebook's write-up has it. */
export interface NotebookTodo { text: string; who: string | null; due: string | null }
/** A photo or reading at the bench: `at` when added (ms since 1970), `ms` its moment in the recording. Only state ok with a value is a reading; `check` is a number read off the photo waiting for the user. */
export interface NotebookEntry { id: string; at: number; ms: number | null; photo: boolean; label: string; value: number | null; unit: string; text: string; state: "ok" | "reading" | "check" | "failed"; note: string | null }
/** A meeting notebook (docs/NOTEBOOK.md): a recording on a board, its transcript with speakers, and a write-up. */
export interface Notebook {
  id: string;
  boardId: string;
  title: string;
  status: "new" | "recording" | "transcribing" | "summarising" | "ready" | "failed";
  progress: string;
  error: string | null;
  hasAudio: boolean;
  audioMs: number;
  segments: NotebookSeg[];
  /** Names given to speakers, by number from 0. */
  speakers: Record<string, string>;
  lines: (NotebookSeg & { name: string })[];
  speakerCount: number;
  summary: { summary: string; decisions: string[]; todos: NotebookTodo[] } | null;
  /** Bench mode: photos and readings, in the order added. */
  entries: NotebookEntry[];
  /** The lines with the photos and readings at their moment (`ms` null: no moment in the recording, listed last). */
  timeline: ({ kind: "line"; ms: number; end: number; speaker: number; name: string; text: string } | { kind: "entry"; ms: number | null; id: string })[];
  /** When the current recording began (ms since 1970). */
  recStartedAt: number | null;
  /** Words heard so far while recording on the computer: a preview. */
  liveWords: string;
  /** Why there are none, said quietly. */
  liveNote: string | null;
  /** It has had its card on the board once (it may have been taken off since). */
  carded: boolean;
  /** Its pages on the board, when it has them, are `nb-summary{pageTag}` and `nb-transcript{pageTag}`: a board's second recording has its own. */
  pageTag: string;
  createdAt: number;
  updatedAt: number;
}
/** A reminder: a notebook's to-do (or one made over the API) that notifies at `dueAt`. */
export interface Reminder {
  id: string;
  title: string;
  body: string;
  dueAt: number;
  done: boolean;
  boardId: string | null;
  notebookId: string | null;
  firedAt: number | null;
  createdAt: number;
  updatedAt: number;
  /** Where it was sent on: a scheduled run or an automation's run. */
  links: { kind: "schedule" | "automation"; targetId: string; name: string; at: number }[];
}

/** A chat's live share, as `GET /api/chats/:id/share` answers (docs/LIVE_SHARING.md). */
export interface SharePerson { id: string; name: string; kind: "host" | "guest" | "agent"; icon?: string | null; typing: boolean }
export interface ShareGuest { id: string; name: string; icon?: string | null; here: boolean; spentUsd: number; unpriced: boolean; /** false: view-only */ canEdit?: boolean }
export interface ChatShare {
  active: boolean;
  /** Until when the link lets new guests in. */
  share?: { expiresAt: number };
  code?: string;
  path?: string;
  link?: string | null;
  onNetwork?: boolean;
  /** A public link through Tailscale Funnel is on (phase 3); `link` is then the public one. */
  public?: boolean;
  publicLink?: string | null;
  networkLink?: string | null;
  /** What all guests together may cost in a day, and what they have so far (removed ones too). */
  capUsd?: number;
  spentUsd?: number;
  /** Some of it has no price, so the limit can't count it. */
  unpriced?: boolean;
  capped?: boolean;
  guests?: ShareGuest[];
  people: SharePerson[];
  guestTools?: string[];
  /** The chat the share is of: a shared board's room chat. */
  chatId?: string;
  /** Set when this is a board's share (phase 2). */
  boardId?: string | null;
}
/** Where someone on a shared board is pointing (board units), on which page, and the `u` of what they have selected. */
export interface BoardCursor { chatId: string; boardId: string; id: string; name: string; kind: "host" | "guest"; x: number; y: number; pg: string | null; sel: string[] }
