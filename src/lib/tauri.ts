// The one seam (0.17.1). These were `@tauri-apps/api`'s `invoke` and `listen`
// directly; they are now the transport, which is those two functions on the
// desktop and HTTP + SSE when this window is a remote for one. Every binding
// below is unchanged — that was the point of there being a single seam.
import { invoke, invokeJson, listen, isRemote, isLocalBrowser, currentSession, THIS_WINDOW, type UnlistenFn } from "@/lib/remote/transport";
import { convertFileSrc, invoke as shellInvoke, isTauri } from "@tauri-apps/api/core";
import { noteLocalSend } from "@/lib/stickToBottom";
import { plainGoal } from "@/lib/goals";
import { goneIsDone, settledIsDone } from "@/lib/goneIsDone";
import { askedAgain, gradeArrived, unlessArrived } from "@/lib/unreachable";
import { ownWrites } from "@/lib/ownWrites";
import type { ProcessUse } from "@/lib/idleUse";
import type { PdfReadPage } from "@/lib/pdf";
import { wellFormed, type RecEvent } from "@/lib/boardPages";
import type {
  Board,
  Notebook,
  Reminder,
  BoardItem,
  BoardPaper,
  BoardUnit,
  InterruptedRun,
  TurnState,
  PlanUsage,
  UsageHistory,
  ProjectUsage,
  UsageTrends,
  ZoneSnapshot,
  DirEntry,
  ChatPath,
  ChatPathSource,
  PathStat,
  PathContext,
  FileText,
  TerminalInfo,
  TerminalRead,
  ThinkingProfile,
  Attachment,
  Chat,
  ChatTagEntry,
  ChatTagLink,
  ChatZone,
  LibraryEntry,
  ApiBindState,
  ApplyOutcome,
  NetworkInterface,
  PairedDevice,
  PairingView,
  PendingApproval,
  PendingQuestion,
  RemoteStatus,
  Checkpoint,
  QuickStatus,
  ResearchRun,
  CompeteRun,
  Review,
  TurnChangeSet,
  FileDiff,
  CheckpointUsage,
  StagedEdit,
  PruneOutcome,
  RestoreReport,
  RewindReport,
  RewindStatus,
  SearchHit,
  BrainHit,
  BrainMail,
  BrainMailSource,
  BrainAnswer,
  BrainStatus,
  BrainFact,
  BrainEntity,
  BrainEntityPage,
  ForkScope,
  McpResource,
  SavedRun,
  RunParam,
  RenderedRun,
  McpPrompt,
  DbStats,
  VacuumResult,
  OldResults,
  IndexSummary,
  InputPart,
  GlobalKbView,
  KbDocument,
  KnowledgeStatus,
  LifetimeUsage,
  ConnectorCatalog,
  ConnectorEntry,
  McpDiagnosis,
  McpServer,
  McpServerView,
  Memory,
  MemoryRecall,
  Plan,
  PlanStep,
  PlanEntry,
  ZoneFallback,
  SessionEvent,
  Message,
  MessagePick,
  PendingMode,
  Project,
  GeneratedIcon,
  StudyAnswerResult,
  StudyCard,
  StudyGrade,
  StudyOverview,
  StudyProbe,
  StudySetDetail,
  Provider,
  SessionUsage,
  Skill,
  SkillPack,
  StreamEnvelope,
  SubchatNode,
  Tag,
  ToolFunctionInfo,
  ToolPreset,
  ClaudeCodeSetup,
  ToolUsage,
  VoiceInputDevice,
  Zone,
} from "./types";

/** A delete: of what is gone already it is done, also by an earlier ask whose answer was lost. */
const gone = (command: string, args: Record<string, unknown>) => goneIsDone(askedAgain(() => invoke<void>(command, args)));

// Providers
export const listProviders = () => invoke<Provider[]>("list_providers");
/** `readAt` as for `upsertZone`. */
export const upsertProvider = (provider: Partial<Provider> & { name: string; baseUrl: string }, readAt?: number) => {
  provider = { ...provider, updatedAt: readAt };
  return invoke<Provider>("upsert_provider", { provider });
};
export const deleteProvider = (id: string) => gone("delete_provider", { id });
export const fetchModels = (providerId: string) =>
  invoke<string[]>("fetch_models", { providerId });

// Zones
/** The user's zones; with `all`, also those that belong to one chat (`Zone.chatId`). */
export const listZones = (all = false) => invoke<Zone[]>("list_zones", { all });
/** Makes a zone that belongs to one chat one of the user's own. */
export const keepZone = (id: string) => invoke<void>("keep_zone", { id });
/**
 * With `readAt`, the `updatedAt` it was read with, a zone changed since is not written over ("stale: …"). Without it, it is:
 * the one in `zone` is only what a caller that spreads a stored zone happens to carry. The same for projects, tags, skills, providers and MCP servers.
 */
export const upsertZone = (zone: Partial<Zone> & { name: string; model: string }, readAt?: number) => {
  zone = { ...zone, updatedAt: readAt };
  return invoke<Zone>("upsert_zone", { zone });
};
export const deleteZone = (id: string) => gone("delete_zone", { id });
/** Zones standing down behind their fallback, and their probes (0.22). */
export const listZoneFallbacks = () => invoke<ZoneFallback[]>("list_zone_fallbacks");
export const probeZone = (zoneId: string) => invoke<boolean>("probe_zone", { zoneId });
export const returnZone = (zoneId: string) => invoke<boolean>("return_zone", { zoneId });
export function onZoneFallbackChanged(handler: () => void): Promise<UnlistenFn> {
  return listen("zone-fallback-changed", () => handler());
}
/** What the thinking switch will do for `model` on `providerId` (0.17.9). */
export const thinkingProfile = (providerId: string | null, model: string) =>
  invoke<ThinkingProfile>("thinking_profile", { providerId, model });

// Chats
// MCP resources and prompts (0.15.3). The list calls answer with an empty array
// for a server that does not implement the method, which is most of them.
export const listMcpResources = (id: string) =>
  invoke<McpResource[]>("list_mcp_resources", { id });
export const readMcpResource = (id: string, uri: string) =>
  invoke<string>("read_mcp_resource", { id, uri });
export const listMcpPrompts = (id: string) =>
  invoke<McpPrompt[]>("list_mcp_prompts", { id });
export const getMcpPrompt = (id: string, name: string, args: Record<string, string> = {}) =>
  invoke<string>("get_mcp_prompt", { id, name, arguments: args });

// Saved parameterised runs (0.15.4).
export const listSavedRuns = () => invoke<SavedRun[]>("list_saved_runs");
// Scheduled runs (0.18)
export const listScheduledRuns = () =>
  invoke<import("./types").ScheduledRun[]>("list_scheduled_runs");
export const upsertScheduledRun = (run: import("./types").ScheduleInput) =>
  invoke<import("./types").ScheduledRun>("upsert_scheduled_run", { run });
export const deleteScheduledRun = (id: string) => gone("delete_scheduled_run", { id });

// Triggers and Google (docs/TRIGGERS.md)
/** `all`: the schedules too (kind "schedule", `asSchedule`). */
export const listTriggers = (all = false) => invoke<import("./types").Trigger[]>("list_triggers", { all });
export const upsertTrigger = (trigger: import("./types").TriggerInput) =>
  invoke<import("./types").Trigger>("upsert_trigger", { trigger });
export const deleteTrigger = (id: string) => gone("delete_trigger", { id });
export const setTriggerEnabled = (id: string, enabled: boolean) =>
  invoke<import("./types").Trigger>("set_trigger_enabled", { id, enabled });
/** `ask`: Run once, which asks before anything that sends, writes or runs a command. */
export const fireTrigger = (id: string, event?: Record<string, unknown>, ask = false) =>
  invoke<{ runId: string }>("fire_trigger", { id, event: event ?? null, ask });
export const listTriggerRuns = (opts: { triggerId?: string; status?: string; limit?: number; all?: boolean } = {}) =>
  invoke<import("./types").TriggerRun[]>("list_trigger_runs", { triggerId: opts.triggerId ?? null, status: opts.status ?? null, limit: opts.limit ?? null, all: opts.all ?? false });
/** `step`: which one this answers, by its number, when two paths wait at once. */
export const answerTriggerApproval = (id: string, approve: boolean, note?: string, again?: boolean, step?: number) =>
  invoke<import("./types").TriggerRun>("answer_trigger_approval", { id, approve, note: note ?? null, again: again ?? false, step: step ?? null });
export const googleStatus = () => invoke<import("./types").GoogleStatus>("google_status");
export const googleConnect = (services?: string[]) =>
  invoke<{ authUrl: string }>("google_connect", { services: services ?? null, open: true });
/** Connections: model servers and SearXNG already running on this computer (127.0.0.1 only). */
export const findLocalServices = () =>
  invoke<{ kind: "models" | "search"; name: string; url: string; models: string[]; needsKey: boolean }[]>("find_local_services");
/** Try a connection without saving it; resolves to a sentence saying it works. */
export const checkConnection = (
  check: { kind: "search"; url: string } | { kind: "mail"; config: Record<string, unknown>; password: string } | { kind: "github"; repo: string; token: string },
) => invoke<string>("check_connection", { check });
export const googleDisconnect = () => invoke<void>("google_disconnect");
// Saved secrets (docs/designs/secrets.md): names come back, values never do.
export const listSecrets = () => invoke<string[]>("list_secrets");
export const addSecret = (name: string, value: string) => invoke<string[]>("add_secret", { name, value });
export const updateSecret = (name: string, change: { rename?: string; value?: string }) => invoke<string[]>("update_secret", { name, ...change });
export const deleteSecret = (name: string) => invoke<string[]>("delete_secret", { name });
/** What macOS lets the app read in its keychain: how many saved secrets it refused, and whether its question is still open. */
export interface KeychainStatus { refused: number; waiting: boolean }
export const keychainStatus = () => invoke<KeychainStatus>("keychain_status");
export const askKeychain = () => invoke<KeychainStatus>("ask_keychain");
/** A trigger changed or fired; `approval` when a run now waits for the user. */
export function onTriggersChanged(handler: (e: { id?: string; runId?: string; approval?: { title: string; message: string; chatId?: string } }) => void): Promise<UnlistenFn> {
  return listen<{ id?: string; runId?: string; approval?: { title: string; message: string; chatId?: string } }>("triggers-changed", (e) => handler(e.payload ?? {}));
}
export const upsertSavedRun = (run: {
  id?: string;
  name: string;
  description?: string | null;
  template: string;
  params?: RunParam[];
  zoneId?: string | null;
}) => invoke<SavedRun>("upsert_saved_run", { run });
export const deleteSavedRun = (id: string) => gone("delete_saved_run", { id });
export const renderSavedRun = (id: string, values: Record<string, string> = {}) =>
  invoke<RenderedRun>("render_saved_run", { id, values });

/** A chat nobody named is stored as "New Chat" (`UNTITLED` in chats.rs); every screen says it as the app writes it. */
const shownTitle = (title: string) => (title === "New Chat" ? "New chat" : title);
const shownChat = (c: Chat) => (c.title === "New Chat" ? { ...c, title: "New chat" } : c);
const titled = <T extends { title: string }>(rows: T[]): T[] => rows.map((r) => ({ ...r, title: shownTitle(r.title) }));
const inChat = <T extends { chatTitle: string }>(rows: T[]): T[] => rows.map((r) => ({ ...r, chatTitle: shownTitle(r.chatTitle) }));
export const listChats = () => invoke<Chat[]>("list_chats").then((chats) => chats.map(shownChat));
/** The home screen's latest chats with words in them, each with its last line (null where it may not show). */
export const homeChats = (limit?: number) => invoke<{ id: string; line: string | null; at: number }[]>("home_chats", { limit });
/** Cross-chat message search (0.15.0). Safe to call on every keystroke. */
/** The start of a very long paste says which message it is; all of it would be too long an address to ask at (64 KB, nine bytes to a Korean letter). */
export const searchMessages = (query: string) =>
  invoke<SearchHit[]>("search_messages", { query: query.slice(0, 7_000).replace(/[\uD800-\uDBFF]$/, "") })
    .then(inChat);
/** Everything, the second brain (docs/SECOND_BRAIN.md). */
export const brainSearch = (opts: { q?: string; kinds?: string; from?: number; to?: number; projectId?: string; sort?: "relevance" | "date"; limit?: number; entities?: string }) =>
  invoke<BrainHit[]>("brain_search", opts).then(titled);
export const brainAsk = (question: string, entities?: string[]) => invoke<BrainAnswer>("brain_ask", { question, entities: entities?.length ? entities : null }).then((a) => ({ ...a, sources: titled(a.sources) }));
export const brainStatus = () => invoke<BrainStatus>("brain_status");
export const brainRefresh = (full?: boolean) => invoke<{ changed: number; extracted: number; seq: number; errors: string[] }>("brain_refresh", { full: full ?? null });
export const brainFacts = (kind?: "decision" | "todo", q?: string) => invoke<BrainFact[]>("brain_facts", { kind: kind ?? null, q: q ?? null }).then(inChat);
export const brainDeleteFact = (id: string) => gone("brain_delete_fact", { id });
export const brainMailSources = () => invoke<BrainMailSource[]>("brain_mail_sources");
export const brainMailSetSource = (s: { id: string; enabled: boolean; folder?: string | null; fromDate?: number | null; facts?: boolean }) =>
  invoke<void>("brain_mail_set_source", { id: s.id, enabled: s.enabled, folder: s.folder ?? null, fromDate: s.fromDate ?? null, facts: s.facts ?? false });
export const brainMailGet = (id: string) => invoke<BrainMail>("brain_mail_get", { id });
export const brainEntities = (opts: { kind?: "person" | "topic"; q?: string; hidden?: boolean; all?: boolean } = {}) => invoke<BrainEntity[]>("brain_entities", { kind: opts.kind ?? null, q: opts.q ?? null, hidden: opts.hidden ?? null, all: opts.all ?? null });
export const brainEntity = (id: string) => invoke<BrainEntityPage>("brain_entity", { id }).then((p) => ({ ...p, chats: titled(p.chats), facts: inChat(p.facts) }));
export const brainEntityUpdate = (id: string, patch: { name?: string; hidden?: boolean }) => invoke<void>("brain_entity_update", { id, name: patch.name ?? null, hidden: patch.hidden ?? null });
export const brainEntityMerge = (id: string, into: string) => invoke<void>("brain_entity_merge", { id, into });
export const brainSetOptout = (kind: "chat" | "project", id: string, excluded: boolean) => invoke<void>("brain_set_optout", { kind, id, excluded });
export const createChat = (zoneId: string | null, projectId?: string | null) =>
  invoke<Chat>("create_chat", { zoneId, projectId: projectId ?? null }).then(shownChat);
/** `ifUntitled`: only while the chat still has its "New Chat" title (automatic names). */
/** Pinned to the top of the sidebar's Recent list, or not. */
export const setChatPinned = (chatId: string, pinned: boolean) => invoke<void>("set_chat_pinned", { chatId, pinned });
export const renameChat = (id: string, title: string, ifUntitled?: boolean) =>
  invoke<void>("rename_chat", { id, title, ifUntitled: ifUntitled ?? null });
export const setChatZone = (id: string, zoneId: string | null) =>
  invoke<void>("set_chat_zone", { id, zoneId });
export const setChatSmart = (id: string, smart: boolean) =>
  invoke<void>("set_chat_smart", { id, smart });
/**
 * This session's own spend ceiling (0.14.4). `null` hands it back to the global
 * default; `0` means unmetered. Written to the session root, so setting it from
 * a sub-agent's chat still describes the whole session.
 */
export const setChatSpendLimit = (chatId: string, limit: number | null) =>
  invoke<void>("set_chat_spend_limit", { chatId, limit });
// Rolling context (0.18)
export const setChatRollingContext = (chatId: string, tokens: number | null) =>
  invoke<void>("set_chat_rolling_context", { chatId, tokens });
export const listContextPins = (chatId: string) =>
  invoke<import("./types").ContextPin[]>("list_context_pins", { chatId });
export const deleteContextPin = (chatId: string, pinId: string) =>
  gone("delete_context_pin", { chatId, pinId });
// Plan mode & plans (0.12.0)
export const setChatPlanMode = (chatId: string, on: boolean) =>
  invoke<void>("set_chat_plan_mode", { chatId, on });
export const setChatPlanEntry = (chatId: string, entry: PlanEntry | null) =>
  invoke<void>("set_chat_plan_entry", { chatId, entry });
export const listPlans = (chatId: string) =>
  invoke<Plan[]>("list_plans", { chatId });
export const pendingPlan = (chatId: string) =>
  invoke<Plan | null>("pending_plan", { chatId });
export const approvePlan = (planId: string, steps: PlanStep[] | null, edited: boolean) =>
  invoke<Plan>("approve_plan", { planId, steps, edited });
export const rejectPlan = (planId: string) =>
  invoke<void>("reject_plan", { planId });
/** "Discard plan": decline the waiting plan and leave plan mode (`POST /api/plans/:id/discard`). */
export const discardPlan = (planId: string) => invoke<Plan>("discard_plan", { planId });
export const continuePlan = (planId: string) => invoke<Plan>("continue_plan", { planId });
export const updatePlanSteps = (planId: string, steps: PlanStep[]) =>
  invoke<Plan>("update_plan_steps", { planId, steps });
/** Skip a step of a plan, or bring it back (`POST /api/plans/:id/steps/:stepId/skip`). */
export const skipPlanStep = (planId: string, stepId: string, skip: boolean) =>
  invoke<Plan>("skip_plan_step", { planId, stepId, skip });
export const requestPlanStop = (planId: string) =>
  invoke<void>("request_plan_stop", { planId });
export const planTree = (chatId: string) =>
  invoke<Plan[]>("plan_tree", { chatId });
export const listSessionEvents = (chatId: string, limit?: number, kind?: string) =>
  invoke<SessionEvent[]>("list_session_events", { chatId, limit: limit ?? null, kind: kind ?? null });

export const setChatProject = (chatId: string, projectId: string | null) =>
  invoke<void>("set_chat_project", { chatId, projectId });
export const setChatProjectContext = (chatId: string, enabled: boolean) =>
  invoke<void>("set_chat_project_context", { chatId, enabled });
export const getChatTags = (chatId: string) =>
  invoke<ChatTagEntry[]>("get_chat_tags", { chatId });
export const getAllChatTags = () =>
  invoke<ChatTagLink[]>("get_all_chat_tags");
export const addChatTag = (chatId: string, tagId: string) =>
  invoke<void>("add_chat_tag", { chatId, tagId });
export const removeChatTag = (chatId: string, tagId: string) =>
  gone("remove_chat_tag", { chatId, tagId });
export const setChatTagContext = (chatId: string, tagId: string, enabled: boolean) =>
  invoke<void>("set_chat_tag_context", { chatId, tagId, enabled });
export const getChatZones = (chatId: string) =>
  invoke<ChatZone[]>("get_chat_zones", { chatId });
export const addPerspectiveZone = (chatId: string, zoneId: string) =>
  invoke<void>("add_perspective_zone", { chatId, zoneId });
export const removePerspectiveZone = (chatId: string, zoneId: string) =>
  invoke<void>("remove_perspective_zone", { chatId, zoneId });
/** Side by side: these models answer in this chat, each through a zone only it has. */
export const setChatModels = (chatId: string, models: { providerId: string; model: string }[]) =>
  invoke<Zone[]>("set_chat_models", { chatId, models });
export const setChatPerspectiveMode = (
  chatId: string,
  mode: "sequential" | "parallel" | null,
) => invoke<void>("set_chat_perspective_mode", { chatId, mode });
/** Multizone sub-agent roster: zones the leader may delegate to. */
export const getChatSubagents = (chatId: string) =>
  invoke<ChatZone[]>("get_chat_subagents", { chatId });
export const setChatSubagents = (chatId: string, zoneIds: string[]) =>
  invoke<void>("set_chat_subagents", { chatId, zoneIds });
/** The leader→sub-agent(→nested) call tree for a chat (0.6.1 stack tracer). */
export const getSubchatTree = (chatId: string) =>
  invoke<SubchatNode[]>("get_subchat_tree", { chatId });
/** A chat under a closed lock needs its password (or the app password) to be deleted, and `studySets` when study sets came from it (an error that starts with how many asks for it). With `undoSeconds` it can be brought back (`restoreChat`) for that long. */
export const deleteChat = (id: string, password?: string, undoSeconds?: number, studySets?: "delete" | "keep") => gone("delete_chat", { id, password, undoSeconds, studySets });
export const restoreChat = (id: string) => invoke<void>("restore_chat", { id });
/**
 * Fork a chat at `messageId` into a new chat copying history up to that point.
 * `solo` follows a single participant out of a multi-responder chat: the branch
 * keeps every zone's answers in its history but continues with one responder —
 * `zoneId` for a perspective, or null to pin the chat's own primary zone.
 */
export const branchChat = (
  chatId: string,
  messageId: string,
  solo = false,
  zoneId: string | null = null,
  scope: ForkScope = "visible",
  standalone = false,
) => invoke<Chat>("branch_chat", { chatId, messageId, solo, zoneId, scope, standalone });

// Projects
export const listProjects = () => invoke<Project[]>("list_projects");
export const setChatArchived = (chatId: string, archived: boolean) => invoke<void>("set_chat_archived", { chatId, archived });
/** Tokens and cost by project over the last `days` days; null: all time. */
export const usageByProject = (days: number | null) => invoke<ProjectUsage>("usage_by_project", { days });
/** One that is there already keeps what is left out, its name too. */
export const upsertProject = (project: Partial<Project> & ({ id: string } | { name: string }) & { archived?: boolean }, readAt?: number) => {
  project = { ...project, updatedAt: readAt };
  return invoke<Project>("upsert_project", { project });
};
/** Delete a project. `deleteChats` false (default) moves its chats out of it; true deletes them too. With `undoSeconds` it can be brought back (`restoreProject`), its chats in it. */
export const deleteProject = (id: string, deleteChats = false, undoSeconds?: number) =>
  gone("delete_project", { id, deleteChats, undoSeconds });
export const restoreProject = (id: string) => invoke<void>("restore_project", { id });

// Projects set up by the model (name, icon, colour, folder) from a first message.
export const setupNewProject = (
  projectId: string,
  chatId: string,
  prompt: string,
  iconIds: string[],
  colors: string[],
) => invoke<Project>("setup_new_project", { projectId, chatId, prompt, iconIds, colors });
/** Ask a model to draw an SVG icon for a project; it lands in the icon picker
 *  under "Generated" and becomes the project's icon. Resolves when drawn. */
export const drawProjectIcon = (projectId: string, chatId?: string | null) =>
  invoke<Project>("draw_project_icon", { projectId, chatId: chatId ?? null });
export const listGeneratedIcons = () => invoke<GeneratedIcon[]>("list_generated_icons");
export const deleteGeneratedIcon = (iconId: string) => gone("delete_generated_icon", { iconId });
/** Copy files into a project's directory and index them. */
export const addProjectSources = (projectId: string, paths: string[]) =>
  invoke<number>("add_project_sources", { projectId, paths });
/** Save a web page into the project's folder as Markdown and index it; the file's name. */
export const addProjectUrl = (projectId: string, url: string) => invoke<string>("add_project_url", { projectId, url });

// Study mode — decks, quizzes and their review state, per project.
/** `sources: false` leaves out how far each source was studied: that reads all the project's chats. */
export const studyOverview = (projectId: string, sources?: boolean) =>
  invoke<StudyOverview>("study_overview", { projectId, sources });
/** Mind map, study guide, briefing, FAQ, timeline: a short ask and the instructions that ground it. */
export const listStudyTools = () =>
  invoke<{ kind: string; label: string; ask: string; instructions: string }[]>("list_study_tools");
export const getStudySet = (setId: string) => invoke<StudySetDetail>("get_study_set", { setId });
/** A level check: the next question, each topic's status, the curriculum and what to teach next. */
export const studyProbe = (setId: string) => invoke<StudyProbe>("study_probe", { setId });
export const dueStudyCards = (projectId: string, limit?: number) =>
  invoke<StudyCard[]>("due_study_cards", { projectId, limit });
export const reviewStudyCard = (cardId: string, grade: StudyGrade, setId: string) =>
  gradeArrived(cardId, invoke<StudyCard>("review_study_card", { cardId, grade }), async () => (await getStudySet(setId)).cards.find((c) => c.id === cardId));
export const answerStudyQuestion = (questionId: string, chosenIndex: number) =>
  invoke<StudyAnswerResult>("answer_study_question", { questionId, chosenIndex });
export const deleteStudySet = (setId: string) => gone("delete_study_set", { setId });
/** `base`: the body the edit started from; what was added since is kept, any other change refuses the save. */
export const updateStudyCheatsheet = (setId: string, body: string, title?: string, base?: string) =>
  invoke<StudySetDetail>("update_study_cheatsheet", { setId, body, title, base });
/** The study project's scratchpad, or null before anything is put on it. */
export const getStudyScratchpad = (projectId: string) =>
  invoke<StudySetDetail | null>("get_study_scratchpad", { projectId });
/** Add a section to the scratchpad under `## title`, or with `replace` set the whole page. */
export const writeStudyScratchpad = (projectId: string, content: string, title?: string, replace?: boolean) =>
  invoke<StudySetDetail>("write_study_scratchpad", { projectId, content, title, replace });

// Live sharing (docs/LIVE_SHARING.md): guests in one chat over the network or Tailscale.
type ChatShare = import("./types").ChatShare;
export const getChatShare = (chatId: string) => invoke<ChatShare>("get_chat_share", { chatId });
export const startChatShare = (chatId: string, capUsd?: number, hours?: number) => invoke<ChatShare>("start_chat_share", { chatId, capUsd, hours });
export const updateChatShare = (chatId: string, change: { capUsd?: number; hours?: number; newCode?: boolean; public?: boolean }) => invoke<ChatShare>("update_chat_share", { chatId, ...change });
export const endChatShare = (chatId: string) => invoke<void>("end_chat_share", { chatId });
export const removeChatGuest = (chatId: string, guestId: string) => invoke<ChatShare>("remove_chat_guest", { chatId, guestId });
export const chatSharePresence = (chatId: string, typing?: boolean) => invoke<void>("chat_share_presence", { chatId, typing });
// Live shared boards (phase 2): a board's share is the share of its room chat (`chatId` in the status).
export const getBoardShare = (boardId: string) => invoke<ChatShare>("get_board_share", { boardId });
export const startBoardShare = (boardId: string, capUsd?: number, hours?: number) => invoke<ChatShare>("start_board_share", { boardId, capUsd, hours });
export const endBoardShare = (boardId: string) => invoke<void>("end_board_share", { boardId });
/** `canEdit: false` makes a guest view-only. */
export const setChatGuestAccess = (chatId: string, guestId: string, canEdit: boolean) => invoke<ChatShare>("set_chat_guest_access", { chatId, guestId, canEdit });
/** The host's cursor (board units) and the `u` of each selected item, for the guests. */
/** Join another MultiZone app's shared board from its link (live sharing phase 4): a local copy synced live, and this app's own chat for it. */
export const joinBoard = (link: string, name: string) => invoke<{ boardId: string; chatId: string }>("join_board", { link, name });
/** Ask the host's agent from a joined board: the host's guest message route, so its cap, view-only and busy rules apply (the refusal is the host's words). */
export const askHostAgent = (boardId: string, text: string) => invoke<void>("ask_host_agent", { boardId, text });
export const getHostAgent = (boardId: string) => invoke<any>("get_host_agent", { boardId });
export function onHostAsk(handler: (e: { boardId: string; event?: any; ready?: boolean }) => void): Promise<UnlistenFn> {
  return listen<{ boardId: string; event?: any; ready?: boolean }>("host-ask", (e) => handler(e.payload));
}
export const boardShareCursor = (boardId: string, x: number, y: number, pg?: string, sel?: string[]) => invoke<void>("board_share_cursor", { boardId, x, y, pg, sel });
export function onBoardCursor(handler: (e: import("./types").BoardCursor) => void): Promise<UnlistenFn> {
  return listen<import("./types").BoardCursor>("board-cursor", (e) => handler(e.payload));
}
export function onSharePresence(handler: (e: { chatId: string; people: import("./types").SharePerson[] }) => void): Promise<UnlistenFn> {
  return listen<{ chatId: string; people: import("./types").SharePerson[] }>("share-presence", (e) => handler(e.payload));
}

// Goals (docs/GOALS.md): multi-day code goals; a lead plans, workers build in git worktrees.
export const listGoals = () => invoke<import("./goals").GoalSummary[]>("list_goals");
export const getGoal = (id: string) => invoke<import("./goals").GoalDetail>("get_goal", { id }).then(plainGoal);
export const createGoal = (goal: import("./goals").GoalInput) => invoke<import("./goals").GoalDetail>("create_goal", { goal });
/** Estimate a plan before it starts, from finished items like each one: ranges once 3 are alike, else just how many. */
export const estimateGoal = (plan: { kind?: string; items: { title: string; detail?: string }[]; model?: string; maxWorkers?: number; capUsd?: number }) =>
  invoke<import("./goals").PlanEstimate>("estimate_goal", { plan });
export const listGoalTemplates = () => invoke<import("./goals").GoalTemplate[]>("list_goal_templates");
/** A copy of a template (a built-in too) that can be changed. */
export const copyGoalTemplate = (from: string, name: string) => { const template = { from, name }; return invoke<import("./goals").GoalTemplate>("create_goal_template", { template }); };
export const deleteGoalTemplate = (id: string) => invoke<void>("delete_goal_template", { id });
/** Keep a goal as a template: its form and the plan's item titles. The folder is left blank unless `keepFolder`. */
export const saveGoalTemplate = (id: string, name: string, keepFolder?: boolean) => invoke<import("./goals").GoalTemplate>("save_goal_template", { id, name, keepFolder });
/** The week's numbers, all goals (or one with `id`); `week` like 2026-W51, default this week. Read-only. */
export const goalsWeek = (week?: string, id?: string) =>
  id ? invoke<import("./goals").WeekSummary>("goal_summary", { id, week }) : invoke<import("./goals").WeekSummary>("goals_summary", { week });
export const goalChanges = (id: string) => invoke<import("./goals").GoalChanges>("goal_changes", { id });
export const applyGoalChanges = (id: string, tree?: string) => invoke<{ applied: string[] }>("apply_goal_changes", { id, tree });
export const pauseGoal = (id: string) => invoke<import("./goals").Goal>("pause_goal", { id });
export const resumeGoal = (id: string, capUsd?: number) => invoke<import("./goals").Goal>("resume_goal", { id, capUsd });
export const cancelGoal = (id: string) => invoke<import("./goals").Goal>("cancel_goal", { id });
/** `deleteBoard` also deletes a general goal's results board (default: kept). */
export const deleteGoal = (id: string, deleteBoard = false) => gone("delete_goal", { id, deleteBoard });
export const checkInGoal = (id: string) => invoke<void>("check_in_goal", { id });
export const setGoalItems = (id: string, items: { title: string; detail?: string; model?: string }[]) => invoke<import("./goals").GoalItem[]>("set_goal_items", { id, items });
export const answerGoalCard = (id: string, answer: { rating?: number; ticked?: boolean; comment?: string; waiting?: boolean }) =>
  invoke<import("./goals").GoalCard>("answer_goal_card", { id, ...answer });
/** A goal changed; `notify` is a notice for the user (something needs them, or a check-in). */
export function onGoalsChanged(handler: (e: { id: string; notify?: { title: string; body: string; chatId?: string } }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; notify?: { title: string; body: string; chatId?: string } }>("goals-changed", (e) => handler(e.payload));
}

// Boards (Workings phase 1): drawing canvases that open as `board:<id>` tabs.
export const listBoards = (projectId?: string) => invoke<Board[]>("list_boards", { projectId });
/** `since`: the list this caller holds, as it was at that revision; the answer may then carry only what changed (`itemsSince`). */
export const getBoard = (boardId: string, since?: { rev: number; of: number }) => invoke<Board>("get_board", { boardId, pictures: "refs", ...(since && { since: since.rev, of: since.of }) });
/** A picture kept beside a board, by the fingerprint in its item's `src` (`blob:<hash>`). */
export const getBoardPicture = (hash: string) => invoke<{ hash: string; src: string }>("get_board_picture", { hash });
/** A pasted picture put beside the board first: its item's `src` is then the `blob:<hash>` this answers, so no save carries it. */
export const putBoardPicture = (boardId: string, src: string) => invoke<{ hash: string; src: string }>("put_board_picture", { boardId, src });
/** Pinned to the top of the sidebar's Recent list, or not. */
export const setBoardPinned = (boardId: string, pinned: boolean) => invoke<void>("set_board_pinned", { boardId, pinned });
export const createBoard = (title: string, projectId?: string) => invoke<Board>("create_board", { title, projectId });
/** The item kinds past the first twelve this app draws, sent with every save: a save that leaves one of them out deletes it,
 * where an older app's (which can't draw it, so never sends it) keeps it. */
export const BOARD_KNOWS = ["chat", "goal", "widget", "window", "auto", "notebook"];
/** Put a chat on a board as a live card: at x, y (board units), else in the next free place of a grid of cards. */
/** Shows goal `goalId` on a board in detail: on `boardId`, else its own results board, else a new board named after it. */
export const addBoardGoal = (goalId: string, boardId: string | null, at: { x?: number; y?: number; w?: number; h?: number; page?: number } = {}) =>
  invoke<{ board: Board; item: import("./types").BoardGoal }>("add_board_goal", { goalId, boardId, x: at.x ?? null, y: at.y ?? null, w: at.w ?? null, h: at.h ?? null, page: at.page ?? null });
/** A frame on board `boardId` that fills itself by a rule (The Grid, step 6): a project's chats (`id`: its id or name), what
 * is running now, or a goal (`id`) in detail. A frame there for the rule already is kept and filled. */
export const fillBoardFrame = (boardId: string, rule: "project" | "running" | "goal", id: string | null, at: { x?: number; y?: number; page?: number } = {}) =>
  invoke<{ board: Board; item: import("./types").BoardItem; made: boolean }>("fill_board_frame", { boardId, rule, id, x: at.x ?? null, y: at.y ?? null, page: at.page ?? null });
/** The Grid: one board with a frame for what is running now, each goal under way and each project; asked again, it tops that one up. */
export const makeTheGrid = () => invoke<{ board: Board; made: boolean }>("make_the_grid");
/** Shows automation `triggerId` on a board as a frame of its nodes: on `boardId`, else ("new" or null) a new board named after it. */
export const addBoardAuto = (triggerId: string, boardId: string | null, at: { x?: number; y?: number; page?: number } = {}) =>
  invoke<{ board: Board; item: import("./types").BoardAuto }>("add_board_auto", { triggerId, boardId, x: at.x ?? null, y: at.y ?? null, page: at.page ?? null });
/** Stop a run that is going, also while a step waits for its next try. */
export const stopTriggerRun = (id: string) => invoke<import("./types").TriggerRun>("stop_trigger_run", { id });
/** Retry a run that failed, from the step that failed, or start one that was skipped. */
export const retryTriggerRun = (id: string) => invoke<import("./types").TriggerRun>("retry_trigger_run", { id });
export const retryGoalItem = (id: string, itemId: string, capUsd?: number) => invoke<import("./goals").GoalItem>("retry_goal_item", { id, itemId, capUsd });
export type GoalMerge = { into: string; from: string; files: number; merged: boolean };
export const goalMergePreview = (id: string) => invoke<GoalMerge>("goal_merge_preview", { id });
export const mergeGoal = (id: string) => invoke<Omit<GoalMerge, "merged">>("merge_goal", { id });
export const addBoardCard = (boardId: string, chatId: string, at: { x?: number; y?: number; w?: number; h?: number; page?: number } = {}) =>
  invoke<{ board: Board; item: import("./types").BoardChat }>("add_board_card", { boardId, chatId, tab: null, x: at.x ?? null, y: at.y ?? null, w: at.w ?? null, h: at.h ?? null, page: at.page ?? null });
/** Put tab `tab` on a board as a window (The Grid, step 7): `chatId` is the chat a workspace section is about, else "". */
export const addBoardWindow = (boardId: string, tab: string, chatId = "", at: { x?: number; y?: number; w?: number; h?: number; page?: number } = {}) =>
  invoke<{ board: Board; item: import("./types").BoardItem }>("add_board_card", { boardId, chatId, tab, x: at.x ?? null, y: at.y ?? null, w: at.w ?? null, h: at.h ?? null, page: at.page ?? null });
/** The end of a chat as its cards show it: its newest words (about `chars`), oldest first. */
export interface ChatTail { title?: string; updatedAt?: number; messages?: { role: string; text: string; cut: boolean }[]; locked?: boolean; gone?: boolean }
export const getChatTail = (chatId: string, chars = 2000) => invoke<ChatTail>("get_chat_tail", { chatId, chars });
/** What arrows into this chat's cards hand it with its next message (The Grid, step 4; src/lib/handover.ts). */
export const getChatHandover = (chatId: string) => invoke<import("./handover").Handover>("get_chat_handover", { chatId });
/** What went with a message, each as the list gave it: it goes again only once it changes. */
export const markChatHandoverSent = (chatId: string, items: { key: string; hash: string }[]) => invoke<void>("mark_chat_handover_sent", { chatId, items });
/** Takes one off the next message, as it is now (it comes back when it changes). */
export const takeOffChatHandover = (chatId: string, key: string) => invoke<import("./handover").Handover>("take_off_chat_handover", { chatId, key });
/** Connect (the owner's yes) or disconnect an arrow into a chat card: `item` is "#n" or its id. */
export const connectBoardArrow = (boardId: string, item: string, on = true) => invoke<{ arrow: string; id: string; key: string; chat: string; connected: boolean }>("connect_board_arrow", { boardId, item, on });
/** `source` names the window that saved, so it skips reloading its own strokes. */
export const updateBoard = (boardId: string, patch: { title?: string; items?: BoardItem[]; /** instead of `items`, with `baseRev`: what changed (lib/boardPages.ts deltaOf); the answer then has no items */ itemsDelta?: ([number, number] | BoardItem | string)[]; /** how many items it counts from: refused when the app has another number */ itemsOf?: number; paper?: BoardPaper; paperColor?: string; touch?: "draw" | "pan"; pressure?: "light" | "normal" | "firm"; unit?: BoardUnit; scale?: number; pages?: { id: string; name: string }[]; /** the updatedAt this was made from: refused as "stale:" if the board changed since */ baseRev?: number }, source?: string) =>
  invoke<Board>("update_board", { boardId, ...wellFormed(patch), knows: BOARD_KNOWS, source });
/** The same save with its `itemsDelta` written out already, as JSON text (lib/boardPages.ts packBlob): many changed items, sent without being written out again. */
export const updateBoardWritten = (boardId: string, itemsDelta: Blob, rest: { itemsOf: number; pages: { id: string; name: string }[]; baseRev: number }, source?: string) =>
  invokeJson<Board>("update_board", "update_board_json", { boardId }, new Blob([`{"boardId":${JSON.stringify(boardId)},"source":${JSON.stringify(source ?? null)},"itemsDelta":`, itemsDelta, `,${JSON.stringify(rest).slice(1)}`]));
export const deleteBoard = (boardId: string) => gone("delete_board", { boardId });
export const layoutTree = (boardId: string, root: string) => invoke<{ board: Board; moved: number }>("layout_board_tree", { boardId, root });
export const addFlowchart = (boardId: string, mermaid: string, page?: number) => invoke<{ board: Board; added: number; notCarriedOver: string[] }>("add_flowchart", { boardId, mermaid, page });
export const addPdfPages = (boardId: string, path: string, pages?: string, page?: number) =>
  invoke<{ board: Board; placed: number[]; pageCount: number; truncated: boolean }>("add_pdf_pages", { boardId, path, pages, page });
export interface BoardVersion { id: string; createdAt: number; label: string; items: number }
export const listBoardVersions = (boardId: string) => invoke<BoardVersion[]>("list_board_versions", { boardId });
export const saveBoardVersion = (boardId: string, label?: string) => invoke<{ versions: BoardVersion[] }>("save_board_version", { boardId, label });
export const restoreBoardVersion = (boardId: string, versionId: string) => invoke<Board>("restore_board_version", { boardId, versionId });
export const copyJoinedBoard = (boardId: string) => invoke<Board>("copy_joined_board", { boardId });
export const copyBoardVersion = (boardId: string, versionId: string, title?: string) => invoke<Board>("copy_board_version", { boardId, versionId, title });
export const getBoardAudio = (boardId: string) => invoke<{ mime: string; ms: number; src: string; events?: RecEvent[] }>("get_board_audio", { boardId });
export const setBoardAudio = (boardId: string, src: string, ms: number, source?: string, events?: RecEvent[]) => invoke<Board>("set_board_audio", { boardId, src, ms, events, source });
export const deleteBoardAudio = (boardId: string) => invoke<Board>("delete_board_audio", { boardId });
export const importDpoBoard = (path: string, projectId?: string) =>
  invoke<{ board: Board; imported: number; dropped: Record<string, number> }>("import_dpo_board", { path, projectId });
/** The API asked to go into a chat card on a board (its real chat, in place), or to give the keys back to the board. */
export type CardEvent = { window: string; id: string; chat: string | null; tab?: string | null; notebook?: string; ms?: number | null; on: boolean };
export function onBoardCard(handler: (e: CardEvent) => void) {
  return listen<CardEvent>("board-card", (e) => forMe(e.payload.window) && handler(e.payload));
}
/** The API asked for a board to go into, or out of, Present mode. */
export function onBoardPresent(handler: (e: { id: string; on: boolean; page: number | null }) => void) {
  return listen<{ id: string; on: boolean; page: number | null }>("board-present", (e) => handler(e.payload));
}
// Meeting notebooks (docs/NOTEBOOK.md) and the reminders their to-dos become.
/** `brief`: without what was said and added at the bench (`segments`, `lines`, `entries` and `timeline` are empty). */
export const listNotebooks = (boardId?: string, brief?: boolean) => invoke<Notebook[]>("list_notebooks", { boardId, brief });
export const getNotebook = (notebookId: string) => invoke<Notebook>("get_notebook", { notebookId });
/** `new`: another recording on the board (pages of its own); without it the board's first is answered. */
/** `card`: where its card goes on the board (left out: the next free place); `false`: the caller puts it there. */
export const createNotebook = (opts: { title?: string; boardId?: string; projectId?: string; new?: boolean; card?: false | { x?: number; y?: number; w?: number; h?: number; page?: number } }) => invoke<Notebook>("create_notebook", opts);
export const updateNotebook = (notebookId: string, patch: { title?: string; speakers?: Record<string, string> }) => invoke<Notebook>("update_notebook", { notebookId, ...patch });
/** Puts the notebook's card on a board, or changes the one it has there. `once`: only if it never had one (both null then). */
export const placeNotebookCard = (notebookId: string, at: { boardId?: string; x?: number; y?: number; w?: number; h?: number; page?: number; tab?: import("./types").NotebookTab; once?: boolean } = {}) =>
  invoke<{ board: Board | null; item: import("./types").BoardNotebook | null }>("place_notebook_card", { notebookId, ...at });
/** Lays the write-up and transcript out on two pages of its board. */
export const layOutNotebook = (notebookId: string) => invoke<Notebook>("lay_out_notebook", { notebookId });
export const deleteNotebook = (notebookId: string) => invoke<void>("delete_notebook", { notebookId });
/** `path` (a file on this computer) or `src` (a data URL) with the file's `name`. */
export const setNotebookAudio = (notebookId: string, audio: { path?: string; src?: string; name?: string }) => invoke<Notebook>("set_notebook_audio", { notebookId, ...audio });
export const getNotebookAudio = (notebookId: string) => invoke<{ mime: string; ms: number; src: string }>("get_notebook_audio", { notebookId });
export const deleteNotebookAudio = (notebookId: string) => invoke<Notebook>("delete_notebook_audio", { notebookId });
/** `writeUp`: only write it up again (transcript and confirmed readings), without transcribing. */
export const processNotebook = (notebookId: string, writeUp?: boolean) => invoke<Notebook>("process_notebook", { notebookId, writeUp });
/** `inPage`: this page records (a phone or a browser) and sends the audio when it stops; the notebook only notes the start. */
export const startNotebookRecording = (notebookId: string, deviceName?: string | null, inPage?: boolean) => invoke<Notebook>("start_notebook_recording", { notebookId, deviceName, inPage });
/** Bench mode: a reading (`text` "pH 7.2"), a photo (an image data URL), or both, stamped now. Sent again under the same `id` it is the same entry. */
export const addNotebookEntry = (notebookId: string, entry: { id?: string; text?: string; photo?: string; label?: string; value?: number; unit?: string; ms?: number; takenAt?: number; read?: boolean }) => invoke<Notebook>("add_notebook_entry", { notebookId, ...entry });
export const updateNotebookEntry = (notebookId: string, entryId: string, patch: { text?: string; label?: string; value?: number; unit?: string; ms?: number; clearMs?: boolean; confirm?: boolean; read?: boolean }) => invoke<Notebook>("update_notebook_entry", { notebookId, entryId, ...patch });
export const deleteNotebookEntry = (notebookId: string, entryId: string) => invoke<Notebook>("delete_notebook_entry", { notebookId, entryId });
export const getNotebookPhoto = (notebookId: string, entryId: string) => invoke<{ src: string }>("get_notebook_photo", { notebookId, entryId });
export const stopNotebookRecording = (notebookId: string) => invoke<Notebook>("stop_notebook_recording", { notebookId });
export const notebookRecordingLevel = (notebookId: string) => invoke<number>("notebook_recording_level", { notebookId });
export const listReminders = (opts: { notebookId?: string; pending?: boolean } = {}) => invoke<Reminder[]>("list_reminders", opts);
export const updateReminder = (reminderId: string, patch: { title?: string; body?: string; dueAt?: number; done?: boolean }) => invoke<Reminder>("update_reminder", { reminderId, ...patch });
export const deleteReminder = (reminderId: string) => invoke<void>("delete_reminder", { reminderId });
/** "Make this a schedule": a scheduled run with the to-do as its prompt (at the to-do's time unless `runAt` or a repeat says). */
export const scheduleReminder = (reminderId: string, opts: { zoneId?: string; projectId?: string; name?: string; repeat?: "once" | "interval" | "daily" | "weekly"; runAt?: number; intervalMinutes?: number; timeOfDay?: string; weekdays?: number[] } = {}) =>
  invoke<{ schedule: import("./types").ScheduledRun; reminder: Reminder }>("schedule_reminder", { reminderId, ...opts });
/** "Run an automation": fire it now with the to-do's text in its event ({{todo}}, {{body}}, {{due}}). */
export const runReminderAutomation = (reminderId: string, automationId: string) =>
  invoke<{ runId: string; reminder: Reminder }>("run_reminder_automation", { reminderId, automationId });
export function onNotebooksChanged(handler: (e: { id: string; boardId: string; status?: string; deleted?: boolean }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; boardId: string; status?: string; deleted?: boolean }>("notebooks-changed", (e) => handler(e.payload));
}
export function onRemindersChanged(handler: () => void): Promise<UnlistenFn> {
  return listen("reminders-changed", () => handler());
}
/** A reminder came due on this device. */
export function onReminderFired(handler: (e: { id: string; title: string; body: string; boardId: string | null; notebookId: string | null }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; title: string; body: string; boardId: string | null; notebookId: string | null }>("reminder-fired", (e) => handler(e.payload));
}
/** A board was made, renamed, drawn on or deleted, here or over the API. */
export function onBoardsChanged(handler: (e: { id: string; deleted: boolean; source: string | null }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; deleted: boolean; source: string | null }>("boards-changed", (e) => handler(e.payload));
}

// Knowledge (RAG) — project-scoped, sourced from the project directory.
export const setProjectKbConfig = (
  projectId: string,
  providerId: string | null,
  embeddingModel: string | null,
) =>
  invoke<Project>("set_project_kb_config", { projectId, providerId, embeddingModel });
export const indexProjectKnowledge = (projectId: string) =>
  invoke<IndexSummary>("index_project_knowledge", { projectId });
export const getKnowledgeStatus = (projectId: string) =>
  invoke<KnowledgeStatus>("get_knowledge_status", { projectId });
export const listKnowledgeDocuments = (projectId: string) =>
  invoke<KbDocument[]>("list_knowledge_documents", { projectId });
export const removeKnowledgeDocument = (documentId: string) =>
  gone("remove_knowledge_document", { documentId });
export const clearProjectKnowledge = (projectId: string) =>
  goneIsDone(invoke<void>("clear_project_knowledge", { projectId }));
export const setChatKnowledge = (chatId: string, enabled: boolean) =>
  invoke<void>("set_chat_knowledge", { chatId, enabled });
/** Per-project default for knowledge in new chats. null = inherit global. */
export const setProjectKbDefault = (projectId: string, enabled: boolean | null) =>
  invoke<Project>("set_project_kb_default", { projectId, enabled });

// Global knowledge base (app default directory) + default embedding config.
export const getGlobalKb = () => invoke<GlobalKbView>("get_global_kb");
export const setGlobalKbConfig = (
  providerId: string | null,
  embeddingModel: string | null,
) => invoke<GlobalKbView>("set_global_kb_config", { providerId, embeddingModel });
export const indexGlobalKnowledge = () =>
  invoke<IndexSummary>("index_global_knowledge");
export const listGlobalKbDocuments = () =>
  invoke<KbDocument[]>("list_global_kb_documents");
export const clearGlobalKnowledge = () => invoke<void>("clear_global_knowledge");

// Tags
export const listTags = () => invoke<Tag[]>("list_tags");
export const upsertTag = (tag: Partial<Tag> & { name: string }, readAt?: number) => {
  tag = { ...tag, updatedAt: readAt };
  return invoke<Tag>("upsert_tag", { tag });
};
export const deleteTag = (id: string) => gone("delete_tag", { id });

/**
 * Every callable tool function, flattened out of the tool groups (0.9.3). A group
 * id like `file_system` exposes several functions (`read`, `edit`, …),
 * and a description override is per function — so the zone editor reads the list
 * from Rust rather than duplicating it, keeping one source of truth for what the
 * model actually sees.
 */
export const listToolFunctions = () => invoke<ToolFunctionInfo[]>("list_tool_functions");
export const listToolPresets = () => invoke<ToolPreset[]>("list_tool_presets");
/** The request a chat or zone would send next, built and never sent (0.21.0). */
export const firstRequest = (args: { chatId?: string | null; zoneId?: string | null; draft?: unknown }) =>
  invoke<import("@/lib/promptSections").FirstRequest>("first_request", args);
export const scanClaudeCode = () => invoke<ClaudeCodeSetup>("scan_claude_code");

/** Per-zone tool call counters (0.9.3). Omit `zoneId` for every zone. */
export const getToolUsage = (zoneId?: string) =>
  invoke<ToolUsage[]>("get_tool_usage", { zoneId: zoneId ?? null });
export const resetToolUsage = (zoneId?: string) =>
  invoke<void>("reset_tool_usage", { zoneId: zoneId ?? null });

/** Every turn in this chat that changed files, newest first (0.10.1). */
// A chat deleted elsewhere has none: a tab still showing it gets an empty list, not a toast.
export const listCheckpoints = (chatId: string) =>
  goneIsDone(invoke<Checkpoint[]>("list_checkpoints", { chatId })).then((r) => r ?? []);

/** Every turn in this chat that changed files, by diff, newest first (0.22.1). */
export const listTurnChanges = (chatId: string) =>
  invoke<TurnChangeSet[]>("list_turn_changes", { chatId });

/** One changed file's diff against what it held before that turn. */
export const turnChangeDiff = (chatId: string, turnId: string, path: string) =>
  invoke<FileDiff>("turn_change_diff", { chatId, turnId, path });

/**
 * Put a checkpoint's paths back. `paths` restores a subset; `force` proceeds
 * past a file that changed after the assistant left it, which is otherwise
 * reported as a conflict and left exactly as found.
 */
export const restoreCheckpoint = (
  checkpointId: string,
  paths?: string[],
  force?: boolean,
) =>
  invoke<RestoreReport>("restore_checkpoint", {
    checkpointId,
    paths: paths ?? null,
    force: force ?? false,
  });

/**
 * The turns that changed files after this message — what rewinding to it would
 * undo. Read before offering the choice, so "branch from here" can say how many
 * turns and files are involved instead of asking in the abstract.
 */
export const checkpointsSinceMessage = (chatId: string, messageId: string) =>
  invoke<Checkpoint[]>("checkpoints_since_message", { chatId, messageId });

/**
 * Put the working tree back to how it stood at `messageId` — the file-side
 * counterpart to branching from a message. Restores newest-first; a file edited
 * outside the app is still reported as a conflict and left as found.
 */
export const restoreToMessage = (chatId: string, messageId: string, force?: boolean) =>
  invoke<RestoreReport[]>("restore_to_message", { chatId, messageId, force: force ?? false });

/**
 * Rewind the tree to how it stood at `messageId`, reversibly (1.1). Unlike
 * `restoreToMessage` it leaves a mark, so `rewindForward` can put the tree back
 * the way it was.
 */
export const rewindToMessage = (chatId: string, messageId: string, force?: boolean) =>
  invoke<RewindReport>("rewind_to_message", { chatId, messageId, force: force ?? false });

/** Walk the most recent rewind forward again. Null when there is none. */
export const rewindForward = (chatId: string, force?: boolean) =>
  invoke<RestoreReport | null>("rewind_forward", { chatId, force: force ?? false });

/** Whether this chat has a rewind that can be walked forward. */
export const rewindStatus = (chatId: string) =>
  invoke<RewindStatus>("rewind_status", { chatId });

/**
 * The last bind outcome — the same row `/api/health` reports, so the panel and
 * the API cannot tell different stories about whether the server is up.
 */
export const apiBindState = () => invoke<ApiBindState | null>("api_bind_state");

/** What the checkpoint store is holding, for Settings → Data (0.10.0). */
export const checkpointUsage = () => invoke<CheckpointUsage>("checkpoint_usage");

/**
 * Apply the configured retention limits now. The same prune that runs at
 * startup and after a turn that changed files — exposed as a button because a
 * user who has just lowered the ceiling wants the number to move now, not on
 * their next agentic turn.
 */
export const pruneCheckpoints = () => invoke<PruneOutcome>("prune_checkpoints");

/**
 * Estimated context carried by every chat in this chat's sub-agent session —
 * the session root plus every descendant subchat. Answers the same from
 * anywhere in the family, so the total doesn't depend on which pane is open.
 */
export const sessionContextUsage = (chatId: string) =>
  invoke<SessionUsage>("session_context_usage", { chatId });

/**
 * Every request this install has ever made, added up — including from chats
 * since deleted. A standing figure, shown in Settings → Data rather than beside
 * a live context meter, where it read as a fact about the current conversation.
 */
export const lifetimeTokenUsage = () => invoke<LifetimeUsage>("lifetime_token_usage");

// Skills (global, on-demand catalog)
export const listSkills = () => invoke<Skill[]>("list_skills");
export const upsertSkill = (skill: Partial<Skill> & { name: string }, readAt?: number) => {
  skill = { ...skill, updatedAt: readAt };
  return invoke<Skill>("upsert_skill", { skill });
};
export const setSkillEnabled = (id: string, enabled: boolean) =>
  invoke<void>("set_skill_enabled", { id, enabled });
export const deleteSkill = (id: string) => gone("delete_skill", { id });

// Folder-backed skills installed on disk. Read-only here — an installer owns
// the tree; the app only discovers it and remembers which ones are switched on.
export const listSkillPacks = () => invoke<SkillPack[]>("list_skill_packs");
export const skillPacksRoot = () => invoke<string>("skill_packs_root");
/** Enabled skills a prompt can invoke as `/name` (0.20.1). */
/** With a chat, its project folder's own skills are listed too. */
export const listSkillCommands = (chatId?: string | null, projectId?: string | null) =>
  invoke<{ name: string; description: string }[]>("list_skill_commands", { chatId: chatId ?? null, projectId: projectId ?? null });
/** The `load_skill` result for `name`, as a JSON string; `status: "loaded"` when it is one. */
export const invokeSkill = (name: string, chatId?: string | null) => invoke<string>("invoke_skill", { name, chatId: chatId ?? null });

// MCP (Model Context Protocol) servers + tools
export const listMcpServers = () => invoke<McpServerView[]>("list_mcp_servers");
export const upsertMcpServer = (server: {
  id?: string;
  name: string;
  transport: string;
  command?: string | null;
  url?: string | null;
  env?: string | null;
  headers?: string | null;
  catalogId?: string | null;
  enabled?: boolean;
  updatedAt?: number;
}, readAt?: number) => {
  server = { ...server, updatedAt: readAt };
  return invoke<McpServer>("upsert_mcp_server", { server });
};
export const deleteMcpServer = (id: string) => gone("delete_mcp_server", { id });
/** Agree to what a server's tools say now; `fingerprint` pins it to what was on screen. */
/** With `tool` (its own name), only that one is agreed to. */
export const keepMcpTools = (id: string, fingerprint?: string, tool?: string) => invoke<McpServerView>("keep_mcp_tools", { id, fingerprint, tool });
export const connectMcpServer = (id: string) =>
  invoke<McpServerView>("connect_mcp_server", { id });
export const approveMcpServer = (id: string, fingerprint?: string | null) =>
  invoke<McpServerView>("approve_mcp_server", { id, fingerprint: fingerprint ?? null });
/** Approve all at once: each server only for the fingerprint you were shown. */
export const approveMcpServers = (fingerprints: Record<string, string>) =>
  invoke<{ approved: string[]; skipped: { id: string; why: string }[] }>("approve_mcp_servers", { fingerprints });
export const revokeMcpServer = (id: string) => invoke<McpServerView>("revoke_mcp_server", { id });
export const disconnectMcpServer = (id: string) =>
  invoke<void>("disconnect_mcp_server", { id });
export const setMcpToolDanger = (toolId: string, dangerLevel: number) =>
  invoke<void>("set_mcp_tool_danger", { toolId, dangerLevel });
/**
 * Emitted as each enabled server settles during the launch autostart (0.14.0).
 * Servers connect in parallel and a stdio one can take several seconds of npx,
 * so Settings → MCP subscribes rather than reading status once on mount — which
 * would otherwise show every row as "Disconnected" for as long as the window
 * happened to open before the servers came up.
 */
export function onMcpStatusChanged(
  handler: (e: { serverId: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ serverId: string }>("mcp-status-changed", (e) => handler(e.payload));
}

// Connectors (0.11.2) — the catalog an MCP server is installed from, and the
// diagnosis for one that will not connect.
export const listConnectors = () => invoke<ConnectorCatalog>("list_connectors");
export const installConnector = (input: {
  entryId: string;
  values?: Record<string, string>;
  name?: string | null;
  commandSuffix?: string | null;
  replace?: boolean;
}) => invoke<McpServer>("install_connector", { input });
export const importConnectors = (input: { url?: string; json?: string }) =>
  invoke<ConnectorEntry[]>("import_connectors", { input });
export const deleteConnector = (entryId: string) =>
  gone("delete_connector", { entryId });
export const diagnoseMcpServer = (id: string) =>
  invoke<McpDiagnosis>("diagnose_mcp_server", { id });

// Memory
export const listMemories = (query?: string) => invoke<Memory[]>("list_memories", { query });
export const countMemories = (scope?: Memory["scope"]) => invoke<number>("count_memories", { scope });
export const upsertMemory = (
  memory: Partial<Memory> & { scope: Memory["scope"]; content: string },
) => invoke<Memory>("upsert_memory", { memory });
export const deleteMemory = (id: string) => gone("delete_memory", { id });
export const pinMemory = (id: string, pinned: boolean) =>
  invoke<Memory>("pin_memory", { id, pinned });
/** `parentId`: a topic in the target scope, or null/omitted for its top level. */
export const moveMemory = (id: string, scope: Memory["scope"], scopeId: string | null, parentId?: string | null) =>
  invoke<Memory>("move_memory", { id, scope, scopeId, parentId: parentId ?? null });
export const recallMemories = (chatId: string, query?: string) =>
  invoke<MemoryRecall>("recall_memories", { chatId, query });

// Zone library
export const listLibraryEntries = () => invoke<LibraryEntry[]>("list_library_entries");
export const upsertLibraryEntry = (entry: LibraryEntry) =>
  invoke<LibraryEntry>("upsert_library_entry", { entry });
export const deleteLibraryEntry = (id: string) =>
  gone("delete_library_entry", { id });
/** The text at a zone's web link; the app fetches it, which a page may not do for most sites. */
export const fetchZoneLink = (url: string) => invoke<string>("fetch_zone_link", { url });

// File presentation (0.5.2)
/** Read a saved output file as text for the inline HTML report preview. */
export const readOutputFile = (path: string) =>
  invoke<string>("read_output_file", { path });
/**
 * Read a text file the user picked in a native dialog (the fs plugin's scope
 * rejects arbitrary dialog-chosen paths). Shares the bounded reader behind
 * `readOutputFile` — same size cap, same lossy-UTF-8 handling.
 */
export const readTextFile = (path: string) =>
  invoke<string>("read_output_file", { path });
/** The files are on another computer (a phone, or another computer's browser): no app or file manager to open them in here. */
export const filesElsewhere = () => isRemote() && !isLocalBrowser();
/** So a file opens in a tab of this app. Imported when asked for: the store imports this module. */
const readHere = async (path: string) => (await import("@/store/app")).useApp.getState().openWorkspaceFile(path);
/** Open a file or URL in the OS default app / browser. A web page opens on the device in the person's hand, never on the
 *  computer it is paired with; a file is on that computer. */
export const openPath = async (path: string): Promise<void> => {
  if (!/^(https?|mailto|tel):/i.test(path)) return filesElsewhere() ? readHere(path) : invoke<void>("open_path", { path });
  if (isTauri()) return shellInvoke<void>("open_path", { path });
  window.open(path, "_blank", "noopener");
};
/**
 * Show a file in the OS file manager with the item selected, rather than
 * opening it. What a citation wants: "where did this come from" is answered by
 * the file in its folder, not by launching whatever app owns the extension.
 */
export const revealPath = (path: string) => (filesElsewhere() ? readHere(path) : invoke<void>("reveal_path", { path }));
/** Print a page that runs no scripts from a window of its own, where a page's print() is ignored (`pagePrintWorks`). On
 *  this device always, never the paired computer: a phone's print screen is where "Save as PDF" is. */
export const printHtml = (html: string, title: string) => shellInvoke<void>("print_html", { html, title });
/** The phone app: what it prints is cut into paper-sized pages by Android's print screen. */
export const printsOnPhone = () => isTauri() && /Android/.test(navigator.userAgent);
/** Whether a page's own print() opens a print dialog here: not in the Mac's window (WKWebView) or the phone app, yes in a browser. */
export const pagePrintWorks = () => !isTauri() || !/Mac|Android/.test(navigator.userAgent);
/** Not for an edit sent again: that is `replaces` on {@link sendMessage}, which keeps them if the send is refused. */
export const deleteMessagesFrom = (chatId: string, messageId: string) =>
  invoke<void>("delete_messages_from", { chatId, messageId });
export const getMessages = (chatId: string) =>
  invoke<Message[]>("get_messages", { chatId });
/** Only the newest `last` of them, oldest first. */
export const newestMessages = (chatId: string, last: number) => invoke<Message[]>("get_messages", { chatId, last });

// Chat locks (0.20). Hashing and checking happen in Rust; the window only ever
// sends a password and hears yes or no.
export const chatLockStatus = () =>
  invoke<{ appPasswordSet: boolean; unlocked: string[]; unreadable?: Record<string, number>; notEncrypted?: Record<string, boolean> }>("chat_lock_status");
/** With `password`, a per-chat lock; without, the app password. */
export const lockChat = (chatId: string, password?: string) =>
  invoke<void>("lock_chat", { chatId, password: password ?? null });
export const unlockChat = (chatId: string, password: string) =>
  invoke<boolean>("unlock_chat", { chatId, password });
export const relockChat = (chatId: string) => invoke<void>("relock_chat", { chatId });
/** Keep this screen's unlocks open (the person is here), or close them all (`idle`). */
export const chatLockActivity = (idle: boolean) => invoke<void>("chat_lock_activity", { idle });
export const removeChatLock = (chatId: string, password: string) =>
  invoke<number | null>("remove_chat_lock", { chatId, password });
/** Set (`current` null), change, or remove (`next` null) the app password. */
export const setAppLockPassword = (current: string | null, next: string | null) =>
  invoke<void>("set_app_lock_password", { current, new: next });
/** Replace a message's text content in place and flag it as user-edited. */
export const updateMessage = (chatId: string, messageId: string, text: string) =>
  invoke<Message>("update_message", { chatId, messageId, text });
/**
 * Name the chat. `wholeConversation` titles the chat as it now stands (a forced
 * regenerate); the default only reads the opening message, which is all that
 * exists when the automatic first-turn pass fires.
 */
export const generateTitle = (chatId: string, wholeConversation = false) =>
  invoke<string>("generate_title", { chatId, wholeConversation }).then(shownTitle);

/** Corrected Mermaid source from a background repair request (0.9.8). */
export interface DiagramFix {
  source: string;
  /** True when the fix was written back over the stored tool call. */
  persisted: boolean;
}
/**
 * Repair one broken Mermaid diagram out of band. The model sees only the source
 * and the parser error — nothing is added to the conversation. Rejects if the
 * model can't produce a corrected diagram, so the caller can surface the
 * original error instead of pretending nothing happened.
 */
export const fixDiagram = (args: {
  chatId: string;
  messageId?: string | null;
  toolCallId?: string | null;
  source: string;
  error: string;
}) => invoke<DiagramFix>("fix_diagram", args);

// Messages
/**
 * Send a message. `override` applies to this turn only (the chat's stored zone
 * is untouched): `zoneId` "__simple__" forces a Quick turn, any other id picks
 * a one-off zone; `model` overrides the resolved zone's model. `replaces` is
 * the message an edit is sent in place of: it and all after it go once this one is saved.
 */
export const sendMessage = (
  chatId: string,
  parts: InputPart[],
  override?: { zoneId?: string | null; model?: string | null; clientId?: string; replaces?: string },
) => {
  noteLocalSend(chatId);
  return invoke<void>("send_message", {
    chatId,
    parts,
    overrideZoneId: override?.zoneId ?? null,
    overrideModel: override?.model ?? null,
    clientId: override?.clientId,
    replaces: override?.replaces,
  });
};
export const regenerateResponse = (chatId: string) =>
  invoke<void>("regenerate_response", { chatId });
/** A chat's interrupted run, its loop-guard stops, and whether it is running (0.22.0). */
export const chatTurnState = (chatId: string) =>
  invoke<TurnState>("chat_turn_state", { chatId });
/** Runs a crash, forced quit or provider outage interrupted in the last week (0.22.0). */
export const listInterruptedRuns = () => invoke<InterruptedRun[]>("list_interrupted_runs");
/** Cancel the chat's wait for the usage limit to reset (0.23.0). */
export const cancelLimitResume = (chatId: string) => goneIsDone(invoke<void>("cancel_limit_resume", { chatId }));
/** Send the chat's continue message now instead of at the reset. */
export const listLimitResumes = () => invoke<import("@/lib/types").LimitResume[]>("list_limit_resumes");
export const runLimitResumeNow = (chatId: string) => invoke<void>("run_limit_resume_now", { chatId });
/** The latest plan usage each CLI reported (0.23.0). */
export const planUsage = () => invoke<PlanUsage>("plan_usage");
/** Plan samples and tokens per day over the last `days` (0.23.3). */
export const usageHistory = (days = 30) => invoke<UsageHistory>("usage_history", { days });
/** Plan trends per CLI, with plain-English sentences (0.23.3). */
export const usageTrends = () => invoke<UsageTrends>("usage_trends");
export const usageNudgeDismiss = (cli: string) => invoke<unknown>("usage_nudge_dismiss", { cli });
/** Start a "Usage review" chat that plans how to use the subscription; answers with its id (`POST /api/usage/review`). */
export const usageReview = (zoneId?: string) => invoke<string>("usage_review", { zoneId: zoneId ?? null });
/** The chat's snapshot of its zone, or null (0.23.3). */
export const getZoneSnapshot = (chatId: string) => invoke<ZoneSnapshot | null>("get_zone_snapshot", { chatId });
/** Re-take the chat's zone snapshot from the live zone. */
export const refreshZoneSnapshot = (chatId: string) => invoke<ZoneSnapshot>("refresh_zone_snapshot", { chatId });
/** Pick the chat's interrupted run up from its last completed step; streams like a send. */
export const resumeRun = (chatId: string) => invoke<void>("resume_run", { chatId });
/** Re-run a single participant for the latest round: null = primary, otherwise a perspective zone. */
/** `resume` (a side zone's failed answer): what it did stays and it goes on, instead of being made again. */
export const regenerateParticipant = (chatId: string, zoneId: string | null, resume = false) =>
  invoke<void>("regenerate_participant", { chatId, zoneId, resume });
/** Compact a chat's context (0.18): `smart` is free, `summary` is a model call. */
export const compactChat = (chatId: string, method: "smart" | "summary") =>
  invoke<{ method: string; messages: number; note?: string }>("compact_chat", { chatId, method });

export const cancelStream = (chatId: string) =>
  invoke<void>("cancel_stream", { chatId });
/**
 * Queue a message for a chat whose turn is already running. `steer` reaches the
 * model at its next step inside the current turn; `next` waits for the turn to
 * finish and then sends normally.
 *
 * `running: false` means the turn ended first and nothing was queued — send the
 * message the ordinary way instead.
 */
export const queueChatMessage = (
  chatId: string,
  id: string,
  text: string,
  mode: PendingMode,
  hidden: string[] = [],
  pick: MessagePick = {},
) => invoke<{ running: boolean; id: string | null }>("queue_chat_message", { chatId, id, text, hidden, mode, zoneId: pick.zoneId ?? null, model: pick.model ?? null });
/** Drop a queued message that hasn't reached the model yet. */
export const cancelPendingMessage = (chatId: string, id: string) =>
  invoke<boolean>("discard_pending_message", { chatId, pid: id });
/** The chat's queued and held messages, as every window and the phone see them. */
export const listPendingMessages = (chatId: string) =>
  invoke<({ id: string; text: string; mode: PendingMode; held: boolean } & MessagePick)[]>("list_pending_messages", { chatId });
/** Send now on a held message: the backend sends it with the hidden parts it carried. */
export const sendPendingMessage = (chatId: string, id: string) =>
  invoke<void>("send_pending_message", { chatId, pid: id });

// Workspace files (0.17.9).
export const chatWorkingDir = (chatId: string) =>
  invoke<string | null>("chat_working_dir", { chatId });
export const listDir = (path: string) => invoke<DirEntry[]>("list_dir", { path });
export const readWorkspaceFile = (path: string) =>
  invoke<FileText>("read_workspace_file", { path });
/** A picture or PDF as a data URL, for a page on another device (`previewUrl` has no link for it). */
export const readFileData = (path: string) =>
  invoke<string>("read_workspace_file", { path, as: "data" });
/** `modifiedMs`: the file's time as it was read, so one changed since is refused rather than written over. */
export const writeWorkspaceFile = (path: string, content: string, modifiedMs?: number | null) =>
  invoke<FileText>("write_workspace_file", { path, content, modifiedMs });
/** A file deleted while it was open with unsaved words, written again on the user's press. */
export const createWorkspaceFile = (path: string, content: string, encoding?: string | null) =>
  invoke<FileText>("create_workspace_file", { path, content, encoding });

// Paths handed to a chat (0.19.3) — see `src-tauri/src/grants.rs`.
export const listChatPaths = (chatId: string) =>
  invoke<ChatPath[]>("list_chat_paths", { chatId });
export const grantChatPath = (chatId: string, path: string, source: ChatPathSource) =>
  invoke<ChatPath>("grant_chat_path", { chatId, path, source });
export const revokeChatPath = (chatId: string, path: string) =>
  invoke<boolean>("revoke_chat_path", { chatId, path });
export const statPath = (path: string) => invoke<PathStat>("stat_path", { path });
export const pathContext = (path: string) => invoke<PathContext>("path_context", { path });
/** Folders handed to chats lately, newest first, that still exist. */
export const recentFolders = (limit?: number) => invoke<string[]>("recent_folders", { limit });
/** The path this window was launched on (0.19.3), taken once. Desktop only. */
export const takePendingLaunch = () => invoke<string | null>("take_pending_launch");
export const clearWindowEffects = () => invoke<void>("clear_window_effects");
/** A second launch parked a path; call `takePendingLaunch`. */
export const onOpenPath = (fn: () => void): Promise<UnlistenFn> => listen("open-path", () => fn());
export const onChatPathsChanged = (fn: (chatId: string | null) => void): Promise<UnlistenFn> =>
  listen<{ chatId?: string }>("chat-paths-changed", (e) => fn(e.payload?.chatId ?? null));
/**
 * A URL the webview can load a local file from, via the app's `mzfile` scheme
 * (0.17.9) — so an HTML report's relative `src`/`href` find the files beside
 * it: `project` is the folder of the project it is opened from, which it may
 * load from as a whole. Null on a remote window, which has no such scheme and
 * gets a `srcdoc`, and when the file can't be read.
 *
 * The backend gives the link for this file (`preview.rs`) and serves nothing
 * without one. Only the host part comes from `convertFileSrc`
 * (`http://mzfile.localhost` on Windows and Android, `mzfile://localhost`
 * elsewhere): it would percent-encode the link's slashes, and a `chart.png`
 * next to the file would resolve to the root.
 */
export async function previewUrl(path: string, project?: string | null): Promise<string | null> {
  if (filesElsewhere()) return null;
  try {
    const link = await invoke<string | null>("allow_preview", { path, project: project ?? null });
    if (!link) return null;
    // A browser tab on this machine is answered with a URL of the API's own (`/api/local/file/…`).
    return isLocalBrowser() ? `${currentSession()?.baseUrl ?? ""}${link}` : convertFileSrc("x", "mzfile").replace(/x$/, "") + link;
  } catch {
    return null;
  }
}

// The agent's browser (docs/BROWSER.md).
export interface BrowserView {
  open: boolean;
  url: string;
  title: string;
  takenOver: boolean;
  browser: string;
  profile: string;
  /** Tabs open; the pane follows the current one. */
  tabs: number;
  /** It is in a window of its own on the computer running MultiZone. */
  shown: boolean;
  /** Why the agent opened that window. */
  reason: string | null;
  /** That computer has a screen to open one on. */
  canShow: boolean;
  /** The page now, a JPEG data URL. */
  image: string | null;
}
export type BrowserInput =
  | { kind: "click"; x: number; y: number }
  | { kind: "type"; text: string }
  | { kind: "key"; key: string }
  | { kind: "scroll"; dy: number }
  | { kind: "open"; url: string }
  | { kind: "back" };
export const browserView = (chatId: string, image = true) => invoke<BrowserView>("browser_view", { chatId, image });
export const browserShot = (id: string) => invoke<string>("browser_shot", { id });
export const browserTakeOver = (chatId: string, on: boolean) => invoke<void>("browser_take_over", { chatId, on });
/** Put the browser in a real window on the computer running MultiZone, the controls yours; off: hide it and hand back. */
export const browserWindow = (chatId: string, on: boolean) => invoke<{ shown: boolean }>("browser_window", { chatId, on });
export const browserInput = (chatId: string, input: BrowserInput) => invoke<void>("browser_input", { chatId, input });
export const browserClose = (chatId: string) => invoke<{ closed: boolean; profileDeleted: boolean }>("browser_close", { chatId });
export interface KeptBrowserProfile { zoneId: string; zoneName: string | null; path: string; bytes: number; inUse: boolean }
export const browserProfiles = () => invoke<KeptBrowserProfile[]>("browser_profiles");
export const browserWipeProfile = (zoneId: string) => invoke<{ wiped: boolean }>("browser_wipe_profile", { zoneId });
export function onBrowserChanged(handler: (chatId: string) => void): Promise<UnlistenFn> {
  return listen<{ chatId: string }>("browser-changed", (e) => handler(e.payload.chatId));
}

// Terminals (0.17.9): the chat's long-lived processes, shared with the agent.
export const listTerminals = (chatId: string) =>
  invoke<TerminalInfo[]>("list_terminals", { chatId });
/** With a cursor, holds until output arrives past it (or exit, or `timeoutMs`). */
export const readTerminal = (chatId: string, terminalId: string, cursor: number | null, timeoutMs?: number) =>
  invoke<TerminalRead>("read_terminal", { chatId, terminalId, cursor, timeoutMs: timeoutMs ?? null });
export const writeTerminal = (chatId: string, terminalId: string, input: string, submit = true) =>
  invoke<void>("write_terminal", { chatId, terminalId, input, submit });
export const stopTerminal = (chatId: string, terminalId: string) =>
  goneIsDone(invoke<void>("stop_terminal", { chatId, terminalId }));
export const startTerminal = (
  chatId: string,
  opts: { command?: string | null; shell?: string | null; cwd?: string | null; name?: string | null } = {},
) =>
  invoke<TerminalInfo>("start_terminal", {
    chatId,
    command: opts.command ?? null,
    shell: opts.shell ?? null,
    cwd: opts.cwd ?? null,
    name: opts.name ?? null,
  });
/**
 * `hunks` (0.10.2) approves only part of a previewed file change: the call still
 * runs, with its arguments rewritten to exactly the content the user agreed to.
 */
export const respondToolApproval = (
  chatId: string,
  zoneId: string | null,
  approved: boolean,
  hunks?: number[],
  /** The request being answered. */
  requestedAt?: number,
) => unlessArrived(invoke<void>("respond_tool_approval", { chatId, zoneId, approved, hunks: hunks ?? null, requestedAt: requestedAt ?? null }),
  async () => (await pendingApprovals()).some((a) => a.chatId === chatId && a.zoneId === zoneId && (!requestedAt || a.requestedAt === requestedAt)));

// ─── Review queue (0.10.2) ───────────────────────────────────────────────────

/** Every change queued in this chat, each diffed against the disk right now. */
export const listStagedEdits = (chatId: string) =>
  goneIsDone(invoke<StagedEdit[]>("list_staged_edits", { chatId })).then((r) => r ?? []);

/** The chats that have changes queued; `listStagedEdits` reads each. */
export const chatsWithStagedEdits = () => invoke<string[]>("chats_with_staged_edits");

/** Write one queued change to disk; `hunks` applies only part of it. */
export const applyStagedEdit = (id: string, hunks?: number[], force?: boolean) =>
  settledIsDone(invoke<ApplyOutcome>("apply_staged_edit", { id, hunks: hunks ?? null, force: force ?? false }));

export const discardStagedEdit = (id: string) =>
  goneIsDone(settledIsDone(invoke<void>("discard_staged_edit", { id })));

/** Apply the whole batch, in the order the changes were proposed. */
export const applyAllStagedEdits = (chatId: string, force?: boolean) =>
  invoke<ApplyOutcome[]>("apply_all_staged_edits", { chatId, force: force ?? false });

export const discardAllStagedEdits = (chatId: string) =>
  goneIsDone(invoke<void>("discard_all_staged_edits", { chatId }));

// PDF reads for the `read` tool (1.0). Rasterizing is PDF.js's job, so the
// backend asks the window to do it and waits for `resolve_pdf_read`.
export interface PdfReadRequest {
  id: string;
  path: string;
  /** Page spec as the model wrote it: "3", "1-4,9", "all". */
  spec: string;
  mode: "images" | "text";
  maxPages: number;
  /** The PDF itself, base64-encoded. */
  data: string;
}
export const resolvePdfRead = (
  id: string,
  result: { pageCount: number; pages: PdfReadPage[]; truncated: boolean } | null,
  error: string | null,
) => invoke<void>("resolve_pdf_read", { id, result, error });
export function onPdfReadRequest(
  handler: (req: PdfReadRequest) => void,
): Promise<UnlistenFn> {
  return listen<PdfReadRequest>("pdf-read-request", (e) => handler(e.payload));
}

/** The backend asks this window to draw a board as a PNG (`board_read` with `view`, POST /api/boards/:id/snapshot). */
export interface BoardSnapshotRequest { id: string; boardId: string; page: number; rect: [number, number, number, number] | null; maxPx: number }
export const resolveBoardSnapshot = (id: string, image: string | null, error: string | null) => invoke<void>("resolve_board_snapshot", { id, image, error });
export const onBoardSnapshotRequest = (handler: (req: BoardSnapshotRequest) => void): Promise<UnlistenFn> =>
  listen<BoardSnapshotRequest>("board-snapshot-request", (e) => handler(e.payload));

// The speed report (lib/speed.ts).
export const speedReport = (check: boolean) => invoke<string>("speed_report", { check });
/** Windows: which graphics switch this start used, why the last start fell back (or null), and the chips Windows lists. */
export interface GraphicsStatus { supported: boolean; startedWith: string; failure: string | null; chips: string[] }
export const graphicsStatus = () => invoke<GraphicsStatus>("graphics_status");
/** This page has a change it is about to save, or no longer: quitting waits a moment for it. A phone's or another computer's page is not waited for. */
export const changesWaiting = async (waiting: boolean) => {
  if (!isRemote() || isLocalBrowser()) await invoke<void>("changes_waiting", { page: THIS_WINDOW, waiting });
};
export const speedLaunch = (at: Record<string, number>) => invoke<void>("speed_launch", { at });
export const appUsage = () => invoke<ProcessUse[]>("app_usage");
/** Windows only: another window came to lie over all of this one, or went. */
export const onWindowCovered = (handler: (covered: boolean) => void): Promise<UnlistenFn> => listen<boolean>("window-covered", (e) => handler(e.payload));
export const resolveSpeedReport = (id: string, text: string) => invoke<void>("resolve_speed_report", { id, text });
export const onSpeedReportRequest = (handler: (req: { id: string; check: boolean }) => void): Promise<UnlistenFn> =>
  listen<{ id: string; check: boolean }>("speed-report-request", (e) => handler(e.payload));

// Settings
const rows = ownWrites();
export const getSetting = (key: string) => rows.read(key, () => invoke<string | null>("get_setting", { key }));
export const setSetting = (key: string, value: string) => rows.write(key, invoke<void>("set_setting", { key, value }));
/** Merge fields into a JSON settings row (top level), returning the row as stored. */
export const patchSetting = <T extends object>(key: string, patch: Partial<T>) =>
  rows.write(key, invoke<T>("patch_setting", { key, patch }));
/**
 * Emitted after any settings row is written — including by the HTTP API or the
 * `app_control` tool, which is the case this exists for. Without it a model
 * asked to switch to dark mode changes the database and nothing else, and the
 * window overwrites the change the next time the user touches a preference.
 */
export function onSettingsUpdated(
  handler: (e: { key: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ key: string }>("settings-updated", (e) => handler(e.payload));
}
/**
 * Emitted after any write through the HTTP API or the `app_control` tool, with
 * the route that did it. The window reads the path to decide what to re-fetch,
 * so a zone a model creates appears in the sidebar the moment it exists.
 */
export function onAppDataChanged(
  handler: (e: { method: string; path: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ method: string; path: string; from?: string }>("app-data-changed", (e) => { if (e.payload.from !== THIS_WINDOW) handler(e.payload); });
}
/** Phone sync (phase B): when it last synced with the paired computer, or why not. */
export interface SyncStatus {
  lastOk: number | null;
  lastAttempt: number | null;
  lastError: string | null;
  pulled: number;
  pushed: number;
  branched: number;
  running: boolean;
  blocked: string | null;
  /** What only this phone still has after the computer went back to an earlier copy of its data. */
  held: { chats: number; boards: number; other: number; names: string[] };
  /** The user has not said yet whether to give it back; or they said yes and it is still to be sent. */
  ask: boolean;
  give: boolean;
  /** Titles of the boards on this phone, and on the computer, that are too big to sync. */
  tooBig: { here: string[]; there: string[] };
}
export const syncStatus = () => invoke<SyncStatus>("sync_status");
/** Give the computer back what only this phone still has, or keep it only here; then syncs. */
export const syncGiveBack = (give: boolean) => invoke<SyncStatus>("sync_give_back", { give });
/** Fires after every sync; read {@link syncStatus} again. */
export const onSyncStatus = (handler: () => void): Promise<UnlistenFn> => listen("sync-status", handler);
/** Sync now (waits for it); returns the status. */
export const syncNow = () => invoke<SyncStatus>("sync_now");
export const getDbStats = () => invoke<DbStats>("get_db_stats");
/** VACUUM + PRAGMA optimize; refused while any chat is running. */
export const vacuumDatabase = () => invoke<VacuumResult>("vacuum_database");
export const countOldResults = () => invoke<OldResults>("count_old_results");
/** `files`: the number that was counted; another number now deletes nothing. */
export const deleteOldResults = (files: number) => invoke<number>("delete_old_results", { files });
// Settings export / import, built in Rust so the window and the API share it.
export const exportSettings = (selection: import("./settingsBundle").ExportSelection) =>
  invoke<import("./settingsBundle").SettingsBundle>("export_settings", { selection });
export const planSettingsImport = (bundle: import("./settingsBundle").SettingsBundle) =>
  invoke<import("./settingsBundle").ImportPlan>("plan_settings_import", { bundle });
export const importSettings = (bundle: import("./settingsBundle").SettingsBundle) =>
  invoke<import("./settingsBundle").ImportResult>("import_settings", { bundle });
// Packs (docs/PACKS.md): share zones, skills, MCP servers, saved runs and boards as one file.
export const getLibrarySource = () => invoke<string>("get_library_source");
export const setLibrarySource = (url: string) => invoke<string>("set_library_source", { url });
export const libraryPacks = () => invoke<import("./packs").LibraryView>("library_packs");
export const libraryPreview = (packId: string) => invoke<import("./packs").PackPreview>("library_preview", { packId });
/** `hash`: the preview's, so what goes in is what was shown. */
export const libraryInstall = (packId: string, hash?: string) => invoke<import("./packs").PackInstallResult>("library_install", { packId, hash });
export const libraryUpdatePreview = (packId: string) => invoke<import("./packs").UpdatePreview>("library_update_preview", { packId });
export const libraryUpdate = (packId: string, choices: Record<string, string>, seen: string) => invoke<import("./packs").UpdateResult>("library_update", { packId, choices, seen });
export const exportPack = (selection: import("./packs").PackSelection) => invoke<import("./packs").Pack>("export_pack", { selection });
export const previewPack = (pack: import("./packs").Pack) => invoke<import("./packs").PackPreview>("preview_pack", { pack });
export const openInstallLink = (link: string) => invoke<{ url: string; preview: import("./packs").PackPreview; pack: import("./packs").Pack }>("open_install_link", { link });
/** An install link was opened (docs/PACKS.md): the fetched pack, to show its preview. Never installed without it. */
export function onPackLink(handler: (e: { url: string; pack: import("./packs").Pack }) => void): Promise<UnlistenFn> {
  return listen<{ url: string; pack: import("./packs").Pack }>("pack-link", (e) => handler(e.payload));
}
export function onPackLinkError(handler: (e: { error: string }) => void): Promise<UnlistenFn> {
  return listen<{ error: string }>("pack-link-error", (e) => handler(e.payload));
}
export const installPack = (pack: import("./packs").Pack) => invoke<import("./packs").PackInstallResult>("install_pack", { pack });
export const resetDatabase = () => invoke<void>("reset_database");
/** Re-write every chat's markdown mirror (used after enabling it / changing the dir). Returns the count. */
export const mirrorAllChats = () => invoke<number>("mirror_all_chats");
/** Your own versions of a chat's file, kept in the mirror folder, that a lock or a delete takes along. */
export const keptEdits = (chatId: string, branches: boolean) => invoke<number>("kept_edits", { chatId, branches });
export const oldMirrorCopies = (dir: string) => invoke<number>("old_mirror_copies", { dir });
export const deleteOldMirrorCopies = (dir: string) => invoke<number>("delete_old_mirror_copies", { dir });
/** What an import of conversations from another app found and did (`POST /api/import/chats`). */
export interface ChatImportReport { found: number; imported: number; updated: number; added: number; skipped: number; locked: number; /** Not told by an older computer. */ deleted?: number; source: string | null; chatIds: string[] }
/** Bring in a ChatGPT or Claude.ai export (.zip or conversations.json) or a Claude Code / Codex session (.jsonl) as chats. */
export const importChats = (path: string, opts: { zoneId?: string | null; projectId?: string | null; dryRun?: boolean } = {}) =>
  invoke<ChatImportReport>("import_chats", { path, zoneId: opts.zoneId ?? null, projectId: opts.projectId ?? null, dryRun: opts.dryRun ?? false });
/** The same for a file this device holds (a phone's picker): its bytes go along, base64. */
export const importChatsUpload = (name: string, data: string, opts: { zoneId?: string | null; projectId?: string | null; dryRun?: boolean } = {}) =>
  invoke<ChatImportReport>("import_chats_upload", { name, data, zoneId: opts.zoneId ?? null, projectId: opts.projectId ?? null, dryRun: opts.dryRun ?? false });
/** Read a mirrored `.md` file back into the DB as a new chat. */
export const importChatFromMarkdown = (path: string) =>
  invoke<Chat>("import_chat_from_markdown", { path });

// API server
/**
 * Push the API config and (re)start the server.
 *
 * `lan`, `bindAddress` and `discovery` (0.17.0) are part of this call rather
 * than a separate one because every one of them changes which socket is open —
 * a panel that could change the bind without restarting would be describing a
 * server that does not exist.
 */
export const applyApiSettings = (
  enabled: boolean,
  port: number,
  token: string,
  lan?: boolean,
  bindAddress?: string,
  discovery?: boolean,
) =>
  invoke<void>("apply_api_settings", {
    enabled,
    port,
    token,
    lan: lan ?? false,
    bindAddress: bindAddress ?? "",
    discovery: discovery ?? true,
  });
export const generateApiToken = () => invoke<string>("generate_api_token");

// Remote access (0.17.0) — a phone as a second window onto this desktop.
/** Whether the app is reachable from the network, on which address, and
 *  whether it is being advertised. */
export const remoteStatus = () => invoke<RemoteStatus>("remote_status");
/** The addresses this machine could bind. */
export const listNetworkInterfaces = () =>
  invoke<NetworkInterface[]>("list_network_interfaces");
export const listPairedDevices = () => invoke<PairedDevice[]>("list_paired_devices");
/** Revoke one device. Its token stops working on its next request; nothing
 *  else notices — which is the whole point of per-device tokens. */
export const revokePairedDevice = (id: string) =>
  invoke<PairedDevice>("revoke_paired_device", { id });
/** Drop a revoked device from the list. Refuses one that is still live. */
export const forgetPairedDevice = (id: string) =>
  goneIsDone(invoke<void>("forget_paired_device", { id }));
export const renamePairedDevice = (id: string, name: string) =>
  invoke<PairedDevice>("rename_paired_device", { id, name });
/** The code on screen, its QR link, and recent attempts. */
export const pairingStatus = () => invoke<PairingView>("pairing_status");
/**
 * Wait for a device to ask for a code (0.17.4) — the normal path.
 *
 * The code then appears *because* a phone asked, with that phone's name beside
 * it, instead of the user fetching six digits and walking to a device that has
 * no idea any of it happened.
 */
export const armPairing = () => invoke<PairingView>("arm_pairing");
/** Show a code immediately, without waiting to be asked. The path for a client
 *  that cannot ask: a browser driven by hand, or a build older than 0.17.4. */
export const openPairing = () => invoke<PairingView>("open_pairing");
export const closePairing = () => invoke<PairingView>("close_pairing");
/** A one-time sign-in link to this app in a browser tab (0.21); opened unless `open` is false. */
export const browserLoginUrl = (open = true) => invoke<string>("browser_login_url", { open });

/**
 * Every tool call waiting on a human.
 *
 * Answering is still `respondToolApproval`; what was missing was any way to
 * find out something was waiting. From a phone that is the difference between
 * a run you left alone and a run that quietly denied itself five minutes after
 * you walked away.
 */
export const pendingApprovals = () => invoke<PendingApproval[]>("pending_approvals");
export const appCallWords = (args: string, chatId: string) => invoke<{ title: string; whole: boolean }>("app_call_words", { arguments: args, chatId });

/** Questions a running turn is paused on (`ask_user`), all chats or one. */
export const pendingQuestions = (chatId?: string) =>
  invoke<PendingQuestion[]>("pending_questions", { chatId: chatId ?? null });

/** Answer one: an entry per question (a string, or strings for a multi-select), or `skip` = decide yourself. */
export const answerQuestion = (questionId: string, answers: (string | string[])[], skip = false) =>
  unlessArrived(invoke<void>("answer_question", { id: questionId, answers, skip }), async () => (await pendingQuestions()).some((q) => q.id === questionId));

/** Emitted when a device asks a waiting desktop for a code (0.17.4), so the
 *  panel that armed it shows the digits without anyone pressing refresh. */
export function onPairingRequested(
  handler: (e: { address: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ address: string }>("pairing-requested", (e) => handler(e.payload));
}

/** Emitted when a device pairs, so an open pairing dialog can say so. */
export function onDevicesChanged(
  handler: (e: { deviceId: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ deviceId: string }>("devices-changed", (e) => handler(e.payload));
}

// Attachments
export const uploadAttachment = (chatId: string, filePath: string) =>
  invoke<Attachment>("upload_attachment", { chatId, filePath });
export const savePdfAttachment = (chatId: string, fileName: string, pagesB64: string[]) =>
  invoke<Attachment>("save_pdf_attachment", { chatId, fileName, pagesB64 });
export const getAttachmentImages = (attachmentId: string) =>
  invoke<string[]>("get_attachment_images", { attachmentId });

// Events
/**
 * Deep research (0.22.x): arm a run for the chat's next message. The window
 * sends the question itself, so `send` is false here; the API's default starts
 * the turn.
 */
export const startResearch = (chatId: string, question: string, budget: { searches?: number; fetches?: number; team?: boolean } = {}) =>
  invoke<ResearchRun>("start_research", { chatId, question, ...budget, send: false });
export const listResearch = (chatId: string) => invoke<ResearchRun[]>("list_research", { chatId });
/**
 * Compete mode (0.23.3). `startCompete` arms a run for the next message, which
 * the window then sends (the API's default starts the turn itself).
 */
export const startCompete = (chatId: string, task: string) => invoke<CompeteRun>("start_compete", { chatId, task, send: false });
export const listCompete = (chatId: string) => invoke<CompeteRun[]>("list_compete", { chatId });
export const competeDiff = (id: string, k: number) => invoke<string>("compete_diff", { id, k });
export const stopCompete = (id: string) => invoke<CompeteRun>("stop_compete", { id });
/** Apply a ranked run's candidate, or swap an applied run's winner for it. */
export const pickCompete = (id: string, candidate: number, reason?: string) => invoke<CompeteRun>("pick_compete", { id, candidate, reason });
/** The reviewer's reviews of a chat's responses (0.24). */
export const listReviews = (chatId: string) => invoke<Review[]>("list_reviews", { chatId });
export const dismissReview = (id: string) => invoke<Review>("dismiss_review", { id });
export const stopResearch = (id: string) => invoke<ResearchRun>("stop_research", { id });
/** The quick assistant (0.22.2): settings, whether its shortcut is held, and its window. */
export const quickStatus = () => invoke<QuickStatus>("quick_status");
export const quickWindow = (action: "show" | "hide" | "toggle") => invoke<QuickStatus>("quick_window", { action });
/** The chat the quick window types into: an empty Quick chat, or a new one on the base zone. */
export const quickChat = () => invoke<Chat>("quick_chat");
/** Continue a quick chat in the main window, and put the quick one away. */
export const quickOpenInMain = (chatId: string) => invoke<void>("quick_open_in_main", { chatId });
/** The quick window was shown — its page puts the caret back in the composer. */
export function onQuickShown(handler: () => void): Promise<UnlistenFn> {
  return listen("quick-shown", () => handler());
}
export function onStream(handler: (env: StreamEnvelope) => void): Promise<UnlistenFn> {
  return listen<StreamEnvelope>("stream", (e) => handler(e.payload));
}
export function onChatTitleUpdated(
  handler: (e: { chatId: string; title: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ chatId: string; title: string }>("chat-title-updated", (e) =>
    handler({ ...e.payload, title: shownTitle(e.payload.title) }),
  );
}
export function onChatTagsUpdated(
  handler: (e: { chatId: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ chatId: string }>("chat-tags-updated", (e) => handler(e.payload));
}
export function onMemoryUpdated(
  handler: (e: { chatId: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ chatId: string }>("memory-updated", (e) => handler(e.payload));
}
export function onChatZoneUpdated(
  handler: (e: { chatId: string; zoneId: string }) => void,
): Promise<UnlistenFn> {
  return listen<{ chatId: string; zoneId: string }>("chat-zone-updated", (e) =>
    handler(e.payload),
  );
}
/** A study deck or quiz was made, reviewed, answered or deleted. */
export function onStudyChanged(handler: () => void): Promise<UnlistenFn> {
  return listen("study-changed", () => handler());
}
/** A chat's turn state changed: a usage-limit wait started or ended (0.23.0), a stopped turn finished unwinding (0.23.3), or a turn's end settled its plan. */
export function onLimitResumeChanged(handler: (e: { chatId: string }) => void): Promise<UnlistenFn> {
  return listen<{ chatId: string }>("turn-state-changed", (e) => handler(e.payload));
}
/** A scheduled run was added, changed, or fired (0.18). */
export function onSchedulesChanged(handler: () => void): Promise<UnlistenFn> {
  return listen("schedules-changed", () => handler());
}
/** Emitted when the chat list changes server-side (e.g. a subchat was spawned). `synced`: a phone's sync wrote it, messages and tags too. `deleted`: chats deleted with Undo on offer for `undoSeconds`. */
export type ChatsChanged = { synced?: boolean; deleted?: string[]; undoSeconds?: number };
export function onChatsChanged(handler: (e: ChatsChanged) => void): Promise<UnlistenFn> {
  return listen<ChatsChanged>("chats-changed", (e) => handler(e.payload ?? {}));
}
/**
 * Which window this page is (docs/MULTI_WINDOW.md): `main`, or an extra
 * window's label (`w-…`), from the native window or, in a browser, `?window=`.
 */
export const WINDOW: string = (() => {
  if (typeof window === "undefined") return "main";
  const q = new URLSearchParams(window.location.search).get("window");
  try {
    return q ?? (window as any).__TAURI_INTERNALS__?.metadata?.currentWindow?.label ?? "main";
  } catch {
    return q ?? "main";
  }
})();
/** An event for one window; one that names none is the main window's. */
const forMe = (w?: string) => (w ?? "main") === WINDOW;
export type ShowTab = { tab: string; show: "tab" | "beside" | "window" | "close" | "maximize" | "restore" | "reopen" | "leave"; fromChatId?: string; source?: string; window?: string };
/**
 * Open, float or close a tab (0.21.0): asked for over the API, or by a model
 * for a sub-agent it started (`fromChatId` is then the chat that started it).
 */
export function onShowTab(handler: (e: ShowTab) => void): Promise<UnlistenFn> {
  return listen<ShowTab>("show-tab", (e) => forMe(e.payload.window) && handler(e.payload));
}
/** A whole layout sent over the API (0.21.0); the window checks its shape. */
export function onLayoutSet(handler: (layout: unknown) => void): Promise<UnlistenFn> {
  return listen<{ layout: unknown; window?: string }>("layout-set", (e) => forMe(e.payload.window) && handler(e.payload.layout));
}
export function reportLayout(layout: unknown, folded: string[]): Promise<void> {
  return invoke("report_layout", { layout, folded, window: WINDOW });
}
/** A window's layout as the backend last had it (an extra window starts from this). */
export function getLayout(window: string = WINDOW): Promise<{ layout: unknown }> {
  return invoke("get_layout", { window });
}
/** A new native window holding these tabs, taken from wherever they were; answers its label. */
export function openWindow(tabs: string[]): Promise<string> {
  return invoke("open_window", { tabs });
}
/** Close an extra window; its tabs go back to the main window. */
export function closeWindow(window: string): Promise<void> {
  return invoke("close_window", { window });
}
/** Move a tab to `main`, another window's label, or `new`. */
export function moveTab(tab: string, window: string): Promise<string> {
  return invoke("move_tab", { tab, window });
}
/** Emitted after an external edit to a mirrored `.md` was synced into the DB (0.7.2). `notAllOfIt`: some of it couldn't be. */
export function onChatFileSynced(
  handler: (e: { chatId: string; notAllOfIt?: boolean }) => void,
): Promise<UnlistenFn> {
  return listen<{ chatId: string; notAllOfIt?: boolean }>("chat-file-synced", (e) => handler(e.payload));
}
/** Emitted after the watcher auto re-indexes a knowledge scope. */
export function onKnowledgeUpdated(
  handler: (e: { scope: string; global: boolean; indexed: number; removed: number }) => void,
): Promise<UnlistenFn> {
  return listen<{ scope: string; global: boolean; indexed: number; removed: number }>(
    "knowledge-updated",
    (e) => handler(e.payload),
  );
}

// Voice / dictation (0.8.0)
export const listVoiceInputDevices = () =>
  invoke<VoiceInputDevice[]>("list_voice_input_devices");
export const startDictation = (deviceName: string | null) =>
  invoke<string>("start_dictation", { deviceName });
export const stopDictation = (sessionId: string) =>
  invoke<string>("stop_dictation", { sessionId });
/** Transcribes again the last recording that failed to transcribe. */
export const retryDictation = () => invoke<string>("retry_dictation");
export const cancelDictation = (sessionId: string) =>
  invoke<void>("cancel_dictation", { sessionId });
/** Live input peak (0–1) for a recording session, polled to drive the meter. */
export const dictationLevel = (sessionId: string) =>
  invoke<number>("dictation_level", { sessionId });
/**
 * Provisional transcript of what has been recorded so far, without stopping the
 * recording (0.11.5). Each call transcribes the whole utterance from the start,
 * so the answer replaces the previous partial rather than extending it. Empty
 * while there is too little audio, or once the session has ended.
 */
export const dictationPartial = (sessionId: string) =>
  invoke<string>("dictation_partial", { sessionId });

// Text-to-speech (0.8.1)
/** Synthesized audio: base64 payload plus its MIME type (e.g. audio/mpeg, audio/wav). Long text that isn't MP3 has an empty `audio` and is played from `parts`, in order. */
export interface SynthesizedAudio { audio: string; mime: string; parts?: SynthesizedAudio[] }
/** Synthesize `text` to speech. `voice` overrides the global default. */
export const synthesizeSpeech = (text: string, voice: string | null) =>
  invoke<SynthesizedAudio>("synthesize_speech", { text, voice });
/** Condense a long response into a short spoken summary via the chat's model. */
export const summarizeForSpeech = (chatId: string, text: string) =>
  invoke<string>("summarize_for_speech", { chatId, text });
/** List voices offered by the configured speech provider (empty if unsupported). */
export const listTtsVoices = () => invoke<string[]>("list_tts_voices");
/** A cloned voice stored in-app: its name and reference transcript. */
export interface ClonedVoice { name: string; refText: string }
/** The in-app cloned voices catalog. */
export const listClonedVoices = () => invoke<ClonedVoice[]>("list_cloned_voices");
/** Register a cloned voice from a reference audio file + optional transcript (stored in-app). */
export const createClonedVoice = (name: string, audioPath: string, refText: string) =>
  invoke<{ name: string; note: string | null }>("create_cloned_voice", { name, audioPath, refText });
/** Edit a cloned voice's reference text. */
export const setClonedVoiceText = (name: string, refText: string) =>
  invoke<void>("set_cloned_voice_text", { name, refText });
/** Delete a cloned voice and its stored reference clip. */
export const deleteClonedVoice = (name: string) =>
  gone("delete_cloned_voice", { name });
/** Transcribe an audio file via the STT provider (auto-fill a clone's transcript). */
export const transcribeAudioFile = (audioPath: string) =>
  invoke<string>("transcribe_audio_file", { audioPath });

// Audio upload → auto-transcribe (0.12.0)
/** One timed span of a transcript. `noSpeechProb` is whisper's confidence that
 *  the span is *not* speech — the endpoint's only per-segment confidence signal. */
export interface TranscriptSegment {
  start: number;
  end: number;
  text: string;
  noSpeechProb: number | null;
}
/** A finished transcription. Everything past `text` needs `withMetadata` *and* a
 *  provider that implements `verbose_json`, so treat it all as optional. */
export interface Transcription {
  text: string;
  language: string | null;
  durationSecs: number | null;
  segments: TranscriptSegment[];
}
/**
 * Transcribe an uploaded audio file through the configured STT provider.
 *
 * The bytes go as base64 because the webview holds a `File` (dropped, picked or
 * pasted) and not necessarily a path on disk. `language` overrides the global
 * Settings → Dictation language for this one upload; null auto-detects.
 */
// Local dictation (0.18)
export const localSttStatus = () => invoke<import("./types").LocalSttStatus>("local_stt_status");
export const installLocalStt = (model: string, gpu: boolean) =>
  invoke<void>("install_local_stt", { model, gpu });
export const cancelLocalSttInstall = () => invoke<void>("cancel_local_stt_install");
export const removeLocalSttModel = (model: string) => invoke<void>("remove_local_stt_model", { model });
export const removeLocalSttGpuEngine = () => invoke<void>("remove_local_stt_gpu_engine");
export function onLocalSttProgress(
  handler: (p: import("./types").LocalSttProgress) => void,
): Promise<UnlistenFn> {
  return listen<import("./types").LocalSttProgress>("local-stt-progress", (e) => handler(e.payload));
}

export const transcribeAudioUpload = (
  fileName: string,
  audioB64: string,
  withMetadata: boolean,
  language: string | null,
) => invoke<Transcription>("transcribe_audio_upload", { fileName, audioB64, withMetadata, language });

/** Watch a Files panel's root (or stop, with `null`); `id` is the panel's own. Ask again while it is open. */
export const watchDir = (id: string, root: string | null) => invoke<void>("watch_dir", { id, root });
/** Folders under the watched root whose listing changed, deduped. */
export function onFilesChanged(handler: (dirs: string[]) => void): Promise<UnlistenFn> {
  return listen<{ dirs: string[] }>("files-changed", (e) => handler(e.payload.dirs));
}
