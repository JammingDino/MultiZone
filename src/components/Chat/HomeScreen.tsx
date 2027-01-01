import { pastedPictures } from "@/lib/stagedFiles";
import { isolated, titled } from "@/lib/scripts";
import { liveProjects } from "@/lib/archive";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Send, ChevronDown, Zap, Check, Layers, Settings as SettingsIcon, Loader2, Brain, Paperclip, Tag, X, SplitSquareHorizontal, Crown, Users, Upload, ScanText, Folder, FolderPlus, GraduationCap, PenTool } from "lucide-react";
import { useApp } from "@/store/app";
import { sendsMessage } from "@/lib/keyboard";
import { reportError } from "@/lib/reportError";
import { watchDraft } from "@/lib/drafts";
import * as api from "@/lib/tauri";
import { getZoneIcon, ZONE_COLOR_PRESETS, ZONE_ICONS } from "@/lib/zoneIcons";
import { CHROME_ACTIVE, CHROME_OUTLINED, CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import type { InputPart, Zone } from "@/lib/types";
import { Popover } from "@/components/common/Popover";
import { attachmentToParts } from "@/lib/attachFiles";
import {
  appendTranscript,
  AttachError,
  AttachmentRow,
  AudioModeRow,
  useAttachments,
} from "@/components/Chat/Attachments";
import { canReadDropPaths, splitDrop } from "@/lib/dropPaths";
import {
  AddFolderButton,
  FilesNeedZone,
  PathOffers,
  PendingPaths,
  addPending,
  contextsFor,
  grantAll,
  missedFoldersNotice,
  usePasteOffers,
  type PendingPath,
} from "./GrantChip";
import { baseName } from "@/lib/folderOf";
import { useDictation, MicButton, DictationMeter } from "@/components/Chat/useDictation";
import { resolveMediaCapable } from "@/lib/media";
import { resolveVisionCapable } from "@/lib/vision";
import { useVisionDetected } from "@/lib/useVisionDetected";
import { resolveBaseModel, resolveBaseZone } from "@/lib/baseZone";
import { claimSettingsDrop } from "@/lib/importSettings";
import { newBoard, newNotebook } from "@/components/Sidebar/BoardList";
import { DaySoFar, HomeList, useHomeFeed } from "@/components/Home/HomeList";
import { OnlyOneModel, SideFields, useSideModels } from "@/components/Home/SideBySide";
import { GoalFields, MakeFields, StartTabs, useStart } from "@/components/Home/StartBox";
import { pickRows, rowsFor, tryRows, type TryKind } from "@/lib/homeFeed";
import { useZoneModel } from "@/lib/useZoneModel";
import { SlashMenu } from "./SlashMenu";
import { SkillQueue } from "./SkillRuns";
import { PromptHighlight, insertAtCaret, skillParts, usePromptTokens } from "./PromptHighlight";
import { commandsIn } from "@/lib/promptTokens";
import { besides } from "@/lib/shareIntake";

/** The app's own command the new-chat screen knows; the backend acts on it (`research::arm`). */
const RESEARCH = new Set(["research"]);

/**
 * What the landing view says hello with, by hour.
 *
 * Four fixed greetings meant the same four strings for the life of the install,
 * which is a lot of mornings to be told "Good morning" by software. Each bucket
 * now holds a dozen or so that notice *when* you are here: the small hours read
 * differently from mid-afternoon, and an app that says so is better company than
 * one that doesn't.
 *
 * Two rules for anything added here. Every line has to earn its place, so the
 * one-word stubs are gone ("Morning" is not a greeting, it is a timestamp) and
 * one canonical form per bucket is enough. And no em dashes: the greeting is set
 * large and centred, where a dash reads as a missing second half.
 */
const GREETINGS: [until: number, phrases: string[]][] = [
  // The small hours.
  [5, [
    "Late night tinkering again",
    "Still up?",
    "The small hours",
    "Working late",
    "Nobody else is awake",
    "Burning the midnight oil",
    "One more thing before bed?",
    "The quiet part of the night",
    "Sleep is for tomorrow",
    "Just you and the machine",
  ]],
  // Before the day has properly started.
  [8, [
    "Early start",
    "Up before the rest",
    "First light",
    "Beat the sunrise",
    "An early one today",
    "The whole day ahead",
    "Quiet start",
    "Up with the birds",
    "Nice and early",
  ]],
  [12, [
    "Good morning",
    "Fresh start",
    "What's first today?",
    "Morning shift",
    "Ready when you are",
    "A clear morning ahead",
    "Let's make a start",
    "Plenty of morning left",
    "Straight to it then",
  ]],
  [17, [
    "Good afternoon",
    "Back at it",
    "Halfway through",
    "Afternoon stretch",
    "Post-lunch push",
    "The long stretch",
    "Still plenty of day left",
    "Picking up where you left off",
    "Afternoon then",
  ]],
  [21, [
    "Good evening",
    "Winding down?",
    "Evening shift",
    "Clocking off soon?",
    "The last stretch of the day",
    "Just getting started?",
    "Tidying up for the day?",
    "Evening then",
    "Time for one more?",
  ]],
  // Late, but not yet unreasonable.
  [24, [
    "Still going",
    "Late one tonight",
    "Night owl hours",
    "Good evening",
    "Wrapping up?",
    "One last push?",
    "The house is quiet",
    "Late shift",
    "Winning against the clock?",
  ]],
];

/** A greeting for the hour `now` falls in. Exported shape kept trivial so the
 *  buckets can be edited without touching the component. */
function pickGreeting(now: Date): string {
  const h = now.getHours();
  const phrases = GREETINGS.find(([until]) => h < until)?.[1] ?? GREETINGS[2][1];
  return phrases[Math.floor(Math.random() * phrases.length)];
}

/** The two ways to start in a project that does not exist yet. */
const NEW_PROJECT_KINDS = [
  {
    kind: "general",
    label: "New project",
    Icon: FolderPlus,
    hint: "Named, given an icon and a folder from your message",
  },
  {
    kind: "study",
    label: "New study project",
    Icon: GraduationCap,
    hint: "The same, set up for studying: answers from its sources, flashcards, quizzes",
  },
] as const;

const PLACEHOLDER = {
  chat: "Send a message…",
  side: "Ask two models the same thing…",
  research: "Ask a question to research…",
  goal: "What should be true when it's done?",
  board: "Name the board, or leave it empty",
  meeting: "Name the meeting, or leave it empty",
} as const;

type Mode =
  | { type: "quick" }
  | { type: "smart" }
  | { type: "multizone" }
  | { type: "zone"; id: string };

/**
 * The landing view shown when no chat is open. A greeting + a single composer
 * that starts a new chat on send. By default it runs a "Quick chat" (no zone —
 * fast, approximate answers from the default model); an optional dropdown lets
 * the user pick a specific zone instead.
 */
export function HomeScreen() {
  const zoneModel = useZoneModel();
  const zones = useApp((s) => s.zones);
  const providers = useApp((s) => s.providers);
  const projects = useApp((s) => s.projects);
  const tags = useApp((s) => s.tags);
  const refreshProjects = useApp((s) => s.refreshProjects);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const sendKey = useApp((s) => s.appSettings.sendKey);
  const refreshChats = useApp((s) => s.refreshChats);
  const refreshZones = useApp((s) => s.refreshZones);
  const setActiveChat = useApp((s) => s.setActiveChat);
  const setChatSmart = useApp((s) => s.setChatSmart);
  const addChatTag = useApp((s) => s.addChatTag);
  const openSettings = useApp((s) => s.openSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const stageImport = useApp((s) => s.stageImport);
  const globalPerspectiveMode = useApp((s) => s.appSettings.perspectiveMode);
  const openZoneEditor = useApp((s) => s.openZoneEditor);
  const newChatProjectId = useApp((s) => s.newChatProjectId);
  const newChatZoneId = useApp((s) => s.newChatZoneId);
  const newChatTimestamp = useApp((s) => s.newChatTimestamp);
  const homeScreenDraft = useApp((s) => s.homeScreenDraft);
  const setHomeScreenDraft = useApp((s) => s.setHomeScreenDraft);
  const setComposerDraft = useApp((s) => s.setComposerDraft);

  // The base zone for Quick Chat (if configured), else the first provider's
  // default model with no prompt or tools.
  const baseZone = resolveBaseZone(zones, baseZoneId);
  const quickModel = resolveBaseModel(providers, zones, baseZoneId) || null;
  const quickAvailable = !!quickModel;

  // Plan first (0.12.0). Orthogonal to which zone answers rather than an
  // alternative to it — a plan is still planned *by* somebody — so it rides in
  // the mode menu as its own switch instead of a fifth exclusive entry.

  const [mode, setMode] = useState<Mode>(() => {
    // Mount path for "new chat" started from a project: honour its default zone.
    const proj = newChatProjectId ? projects.find((p) => p.id === newChatProjectId) : null;
    const projZone = newChatZoneId ?? proj?.defaultZoneId;
    if (projZone && zones.some((z) => z.id === projZone)) return { type: "zone", id: projZone };
    if (quickAvailable) return { type: "quick" };
    if (zones[0]) return { type: "zone", id: zones[0].id };
    return { type: "quick" };
  });
  const [text, setText] = useState(homeScreenDraft);
  // Starting a chat from a voice note: the transcript becomes the opening
  // message, same as it does in the in-chat composer (0.12.0).
  // Filled in below, once the answering model is known; the tray reads it when
  // a file is dropped, not when it is created.
  const mediaCaps = useRef({ audio: false, video: false }).current;
  const tray = useAttachments({
    box: "home",
    onTranscript: (t) => appendTranscript(setText, t),
    media: mediaCaps,
  });
  const pending = tray.pending;
  const [menuOpen, setMenuOpen] = useState(false);
  const [projectMenuOpen, setProjectMenuOpen] = useState(false);
  const [tagMenuOpen, setTagMenuOpen] = useState(false);
  const menuBtnRef = useRef<HTMLButtonElement>(null);
  const projectMenuBtnRef = useRef<HTMLButtonElement>(null);
  const tagMenuBtnRef = useRef<HTMLButtonElement>(null);
  const [sending, setSending] = useState(false);
  // The box still holds the message that is leaving: "New chat" empties it, once.
  const leaving = useRef(false);
  // Initialize project from any pending new-chat context set by the sidebar.
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(newChatProjectId);
  // Start in a project that does not exist yet: the model names it, picks its
  // icon and colour, and gives it a folder under the save directory, from the
  // message being sent. "study" also makes it a study project. Optionally the
  // model draws the icon instead of picking one.
  const [newProjectKind, setNewProjectKind] = useState<null | "general" | "study">(null);
  const [drawIcon, setDrawIcon] = useState(false);
  const [selectedTagIds, setSelectedTagIds] = useState<Set<string>>(new Set());
  // Extra zones to answer alongside the primary (mode) zone as perspectives.
  const [selectedPerspectiveIds, setSelectedPerspectiveIds] = useState<Set<string>>(new Set());
  const [perspMenuOpen, setPerspMenuOpen] = useState(false);
  // Multizone: sub-agent roster the leader may delegate to (used when the
  // primary is a Response Leader — either picked directly or via Multizone mode).
  const [selectedSubagentIds, setSelectedSubagentIds] = useState<Set<string>>(new Set());
  const [subagentMenuOpen, setSubagentMenuOpen] = useState(false);
  // Multizone mode: which leader zone orchestrates (null = use the default,
  // i.e. the first available Response Leader zone).
  const [multizoneLeaderId, setMultizoneLeaderId] = useState<string | null>(null);
  const [leaderMenuOpen, setLeaderMenuOpen] = useState(false);
  const taRef = useRef<HTMLTextAreaElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  // Dictation (0.8.0) for the new-chat composer — same mic behavior as the
  // in-chat InputBar. Splices the transcript into the draft text.
  const dictation = useDictation({ taRef, setText });
  // Focus-the-composer shortcut (Ctrl/Cmd+K).
  const focusComposerNonce = useApp((s) => s.focusComposerNonce);
  useEffect(() => {
    // Not from beside a chat: that chat's box is the one asked for.
    if (focusComposerNonce > 0 && !useApp.getState().activeChatId) taRef.current?.focus();
  }, [focusComposerNonce]);
  // Grow with the prompt up to the CSS max-height, then scroll — as InputBar does.
  useLayoutEffect(() => {
    const el = taRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);
  const isFirstNewChatTick = useRef(true);
  const visionOverrides = useApp((s) => s.appSettings.visionOverrides);
  const visionDetected = useVisionDetected();
  const audioOverrides = useApp((s) => s.appSettings.audioOverrides);
  const videoOverrides = useApp((s) => s.appSettings.videoOverrides);
  const dragDepth = useRef(0);
  const [isDragOver, setIsDragOver] = useState(false);
  // Paths for the chat about to be created (0.19.3). Nothing is stored until
  // it exists; they are granted, or turned into its project, right after
  // `createChat` and before the first message goes, so the first turn has them.
  const [pendingPaths, setPendingPaths] = useState<PendingPath[]>([]);
  const [dropNotice, setDropNotice] = useState<string | null>(null);
  const pasteOffers = usePasteOffers();
  // A known project's folder starts the chat in that project by default —
  // mirrored into the project picker, and taken back out if the user says
  // "Just this folder".
  const pendingProjectId = pendingPaths.find((p) => p.mode === "project")?.ctx.project?.projectId ?? null;
  const appliedPendingProject = useRef<string | null>(null);
  useEffect(() => {
    if (pendingProjectId && pendingProjectId !== appliedPendingProject.current) {
      setSelectedProjectId(pendingProjectId);
      setNewProjectKind(null);
    } else if (!pendingProjectId && appliedPendingProject.current) {
      setSelectedProjectId((cur) => (cur === appliedPendingProject.current ? null : cur));
    }
    appliedPendingProject.current = pendingProjectId;
  }, [pendingProjectId]);
  const canChooseProject =
    !newProjectKind && (selectedProjectId === null || selectedProjectId === pendingProjectId);
  function addPendingPaths(paths: string[]) {
    void contextsFor(paths).then((ctxs) => {
      if (!ctxs.length) return;
      setPendingPaths((cur) => addPending(cur, ctxs, !canChooseProject));
      // The folder goes into the words too (0.20.1), where it glows.
      setText((cur) => {
        const add = ctxs.map((c) => c.path).filter((p) => !cur.includes(p));
        return add.length ? insertAtCaret(cur, taRef.current, add.join(" ")) : cur;
      });
    });
  }
  // Commands and folders as words, the same as in a chat's composer (0.20.1).
  const tokens = usePromptTokens(text, setText, taRef, pendingPaths.map((p) => p.ctx.path), ["research"], selectedProjectId);
  // What the box starts (docs/designs/home-screen.md): a chat, research, a goal, a board or a meeting.
  const [startKind, setStart] = useStart();
  const researchArmed = startKind === "research";
  const setResearchArmed = (on: boolean) => setStart(on ? "research" : "chat");
  const chatLike = startKind === "chat" || startKind === "research" || startKind === "side";
  // Side by side: the models that answer stand in for the zone.
  // A zone deleted while picked here would still be counted, and sent to.
  useEffect(() => {
    const keep = (s: Set<string>) => {
      const left = [...s].filter((id) => zones.some((z) => z.id === id));
      return left.length === s.size ? s : new Set(left);
    };
    setSelectedPerspectiveIds(keep);
    setSelectedSubagentIds(keep);
  }, [zones]);
  const sideOn = startKind === "side";
  const side = useSideModels(sideOn);
  // The list under the box: what needs you, then your latest work.
  const showWork = useApp((s) => s.appSettings.homeWork) !== false;
  const rowSetting = useApp((s) => s.appSettings.homeRows) ?? 0;
  const providersLoaded = useApp((s) => s.providersLoaded);
  const noModel = providersLoaded && providers.length === 0;
  const feed = useHomeFeed(showWork);
  const rootRef = useRef<HTMLDivElement>(null);
  const [paneHeight, setPaneHeight] = useState(800);
  useLayoutEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    // The pane's whole height (padding in): what the list may fill under the box.
    const ro = new ResizeObserver(() => setPaneHeight(el.clientHeight));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const limit = rowsFor(paneHeight, rowSetting);
  const rows = useMemo(() => pickRows(feed.all, limit), [feed.all, limit]);
  const hadSide = useMemo(() => useApp.getState().chats.some((c) => c.zoneLayout === "columns"), [feed.all]);
  const tries = feed.ready ? tryRows(rows, feed.goals.length > 0, limit - rows.length - (noModel ? 1 : 0), hadSide) : [];
  function onTry(k: TryKind) {
    if (k === "file") fileRef.current?.click();
    else { setStart(k); taRef.current?.focus(); }
  }
  // Down from an empty box goes into the list; a key typed there comes back.
  function intoList() {
    rootRef.current?.querySelector<HTMLElement>("[data-home-row]")?.focus();
  }
  function backToBox(key: string | null) {
    if (key) setText((t) => t + key);
    taRef.current?.focus();
  }
  // A goal, a board or a notebook made from the box: the words are spent, back to Chat.
  function made() {
    setText("");
    setHomeScreenDraft("");
    setStart("chat");
  }
  const planRef = useRef<() => void>(() => {});
  async function make() {
    if (startKind !== "board" && startKind !== "meeting") return;
    setSending(true);
    try {
      const title = text.trim().split("\n")[0].slice(0, 120);
      if (startKind === "board") await newBoard(title || "Untitled board", selectedProjectId ?? undefined);
      else await newNotebook(selectedProjectId ?? undefined, title || undefined);
      made();
    } catch (e) {
      reportError(startKind === "board" ? "Couldn't make the board" : "Couldn't start the notebook")(e);
    } finally {
      setSending(false);
    }
  }

  // Persist draft text across navigations; the files staged with it stay by themselves (`stagedFiles`).
  useEffect(() => { setHomeScreenDraft(text); }, [text, setHomeScreenDraft]);
  useEffect(() => watchDraft("home", (was, now) => setText((cur) => (cur === was ? now : cur))), []);

  // React to new-chat triggers (handles "new chat button while already on HomeScreen").
  // Skip the first tick (that's just the initial mount value).
  useEffect(() => {
    if (isFirstNewChatTick.current) { isFirstNewChatTick.current = false; return; }
    setSelectedProjectId(newChatProjectId);
    setNewProjectKind(null);
    // A project's own default zone wins over the global Quick Chat default when
    // the new chat was started from that project.
    const proj = newChatProjectId ? projects.find((p) => p.id === newChatProjectId) : null;
    // A run's zone wins over the project's.
    const projZone = newChatZoneId ?? proj?.defaultZoneId;
    // The store's draft is this box's own text unless a run just staged its prompt there.
    // While a send is still leaving, the draft and the files are that message's: the new chat starts with what was staged since.
    const staged = useApp.getState().homeScreenDraft, own = leaving.current ? besides(staged, text) : staged;
    setText(own);
    if (leaving.current) {
      setHomeScreenDraft(own); // now, not after the next draw: if the send fails, its words go beside these
      tray.clear();
      setResearchArmed(false);
      leaving.current = false;
    }
    setMode(projZone && zones.some((z) => z.id === projZone)
      ? { type: "zone", id: projZone }
      : quickAvailable ? { type: "quick" } : zones[0] ? { type: "zone", id: zones[0].id } : { type: "quick" });
    setSelectedTagIds(new Set());
    setPendingPaths([]);
    setDropNotice(null);
    pasteOffers.clear();
    setSelectedPerspectiveIds(new Set());
    setSelectedSubagentIds(new Set());
    setMultizoneLeaderId(null);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [newChatTimestamp]);

  // Files shared in from another app: staged like picked ones, after the reset above.
  const incomingFiles = useApp((s) => s.incomingFiles);
  useEffect(() => {
    if (!incomingFiles.length) return;
    useApp.setState({ incomingFiles: [] });
    tray.addFiles(incomingFiles);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [incomingFiles]);

  const selectedZone =
    mode.type === "zone" ? zones.find((z) => z.id === mode.id) ?? null : null;
  const selectedProject = projects.find((p) => p.id === selectedProjectId) ?? null;
  const SelectedProjectIcon = selectedProject ? getZoneIcon(selectedProject.icon) : Folder;
  // Zones that can orchestrate a multizone session.
  const leaderZones = useMemo(() => zones.filter((z) => z.isLeader), [zones]);
  const multizoneAvailable = leaderZones.length > 0;
  // The leader driving the session. In Multizone mode it's the chosen (or
  // default) leader zone; otherwise it's the primary zone when that zone is
  // itself a Response Leader. Either way the leader drives the chosen sub-agents
  // instead of perspective zones.
  const effectiveLeaderZone =
    sideOn ? null : mode.type === "multizone"
      ? leaderZones.find((z) => z.id === multizoneLeaderId) ?? leaderZones[0] ?? null
      : selectedZone?.isLeader
      ? selectedZone
      : null;
  const leaderSelected = !!effectiveLeaderZone;

  const quickSelectedButUnavailable =
    (mode.type === "quick" || mode.type === "smart") && !quickAvailable;
  const zoneGone = mode.type === "zone" && !selectedZone; // deleted since it was picked: its chip says "Choose a zone"
  const multizoneSelectedButUnavailable = mode.type === "multizone" && !multizoneAvailable;
  const smartWithNoZones = mode.type === "smart" && zones.length === 0 && quickAvailable;
  // No model at all: Send opens setup, with the words kept, rather than doing nothing.
  const sendConnects = noModel && !sideOn && text.trim().length > 0;
  const canSend =
    // Nothing typed is still something to send while the mic is live — the
    // words are in the air, not in the box yet.
    (text.trim().length > 0 || pending.length > 0 || dictation.voiceRecording) &&
    !sending &&
    // An audio chip or a PDF carries no content until it has been read, so
    // sending before that would quietly drop it.
    !tray.reading &&
    (sideOn ? side.models.length > 1 : !quickSelectedButUnavailable && !zoneGone && !multizoneSelectedButUnavailable);

  // Model that will answer the first message, mirroring the send-time zone
  // resolution above. Null when it can't be predicted (Smart routing). Drives
  // the OCR-fallback hint so the user learns pre-send that this model can't
  // see images — the exact confusion 0.7.4 fixes for quick chats.
  const effectiveModel =
    sideOn ? side.models[0]?.model ?? null : mode.type === "smart"
      ? null
      : mode.type === "quick"
      ? quickModel
      : mode.type === "multizone"
      ? effectiveLeaderZone?.model ?? null
      : selectedZone?.model ?? null;
  const ocrFallback =
    effectiveModel != null && !resolveVisionCapable(effectiveModel, visionOverrides, visionDetected);
  mediaCaps.audio = resolveMediaCapable(effectiveModel, "audio", audioOverrides);
  mediaCaps.video = resolveMediaCapable(effectiveModel, "video", videoOverrides);
  const hasVisualAttachment = pending.some((a) => a.fileType === "image" || a.fileType === "pdf" || a.fileType === "board");

  // One of the phrases for this hour, chosen per mount — so it changes when you
  // come back to the landing view, not while you sit reading it.
  const hourly = useMemo(() => pickGreeting(new Date()), []);
  // "Back at it" is nothing to say to someone who has never been here.
  const greeting = feed.ready && !feed.all.needs.length && !feed.all.rest.length ? "Welcome to MultiZone" : hourly;

  // Drag-and-drop onto the new-chat composer, mirroring ChatPanel's in-chat
  // handling. ChatPanel's own handlers bail when no chat is open, so these are
  // the only live handlers on this screen (events are consumed here first).
  function hasFiles(e: React.DragEvent) {
    return Array.from(e.dataTransfer?.types ?? []).includes("Files");
  }
  function onDragEnter(e: React.DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current += 1;
    setIsDragOver(true);
  }
  function onDragOver(e: React.DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  }
  function onDragLeave(e: React.DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setIsDragOver(false);
  }
  function onDrop(e: React.DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = 0;
    setIsDragOver(false);
    // Copied out before awaiting — `dataTransfer` is cleared on return.
    // Folders are split off (0.19.3) and held for the chat about to exist.
    const { files, paths } = splitDrop(e.dataTransfer);
    void paths.then((drop) => {
      const folders = drop.paths.filter((p) => p.isDir).map((p) => p.path);
      setDropNotice(missedFoldersNotice(drop));
      if (folders.length) addPendingPaths(folders);
    });
    if (files.length === 0) return;
    // A dropped settings export is an import, not an attachment.
    void claimSettingsDrop(files, stageImport).then((claimed) => {
      if (!claimed) tray.addFiles(files);
    });
  }

  function onPaste(e: React.ClipboardEvent<HTMLTextAreaElement>) {
    const pastedText = e.clipboardData?.getData("text/plain");
    if (pastedText) pasteOffers.fromText(pastedText);
    const pictures = pastedPictures(e.clipboardData);
    if (pictures.length === 0) return;
    e.preventDefault();
    void tray.addFiles(pictures);
  }

  const startingRef = useRef(false);
  async function start() {
    if (sendConnects) return void setAppSettings({ onboardingSkipped: false });
    if (!canSend || startingRef.current) return;
    startingRef.current = true; // the mic is waited for before `sending` shows
    // Send pressed mid-dictation means "send what I am saying": stop the mic
    // and wait for the transcript, rather than sending the partial and letting
    // the final land back in a composer this is about to empty.
    const dictated = await dictation.finishForSend();
    startingRef.current = false;
    if (dictated === false) return;
    if (!(dictated ?? text).trim() && pending.length === 0) return; // nothing was said: not worth a chat
    setSending(true);
    leaving.current = true;
    // "New chat" pressed before this one has left: that box is the user's, so nothing below opens or empties it.
    const askedAt = useApp.getState().newChatTimestamp;
    const movedOn = () => useApp.getState().newChatTimestamp !== askedAt;

    // Build parts before any *further* awaits. This is the safest point: the
    // component is still mounted and all state is current. (The dictation stop
    // above is the one exception, and it deliberately leaves the composer
    // alone — its transcript arrives as `dictated` instead.)
    // Armed research goes as `/research`, which the backend arms on send (`research::arm`).
    const typed = dictated ?? text;
    const currentText = researchArmed && typed.trim() && commandsIn(typed, RESEARCH).length === 0 ? `/research ${typed.trim()}` : typed;
    const skillNames = tokens.skillNames;
    const currentPending = pending;
    const currentMode = mode;

    const parts: InputPart[] = [];
    const visibleTextParts: string[] = [];
    if (currentText.trim()) visibleTextParts.push(currentText.trim());
    const joined = visibleTextParts.join("\n\n");
    if (joined) parts.push({ type: "text", text: joined });

    // Rendered PDF pages are stored as attachments too, but only once the chat
    // they belong to exists — so they are collected here and saved below.
    const pdfSaves: { fileName: string; pages: string[] }[] = [];
    for (const att of currentPending) {
      parts.push(...attachmentToParts(att));
      if (att.fileType === "pdf" && Array.isArray(att.payload)) {
        pdfSaves.push({ fileName: att.fileName, pages: att.payload });
      }
    }

    let currentProjectId = selectedProjectId;
    const currentNewProject = newProjectKind;
    const currentPendingPaths = pendingPaths;
    const currentDrawIcon = drawIcon;
    const currentTagIds = new Set(selectedTagIds);
    const currentPerspectiveIds = new Set(selectedPerspectiveIds);
    const currentSubagentIds = new Set(selectedSubagentIds);
    const currentLeaderSelected = leaderSelected;
    const currentSide = sideOn ? side.models : null;

    // Quick mode uses the base zone if one is configured, otherwise null (legacy provider path).
    // Multizone mode uses the chosen leader zone as the chat's primary zone.
    const zoneId =
      currentSide ? null : currentMode.type === "zone"
        ? currentMode.id
        : currentMode.type === "quick"
        ? (baseZoneId ?? null)
        : currentMode.type === "multizone"
        ? (effectiveLeaderZone?.id ?? null)
        : null;
    /** Made on the way to a chat that then wasn't: trying again would make them again. */
    const made: (() => Promise<unknown>)[] = [];
    try {
      // A new project is made first, under a placeholder name, so the chat can
      // be created inside it; the model names it below, before the first turn
      // runs, so that turn already works in the project's own folder.
      if (currentNewProject) {
        const project = await api.upsertProject({
          name: currentNewProject === "study" ? "New study project" : "New project",
          studyMode: currentNewProject === "study",
        });
        made.unshift(() => api.deleteProject(project.id, false));
        currentProjectId = project.id;
      }
      // A folder the user chose to make a project of (0.19.3): the project is
      // made on that folder and the chat starts in it.
      const asProject = currentPendingPaths.find((p) => p.mode === "newProject");
      let madeProjectFrom: string | null = null;
      if (asProject && !currentProjectId) {
        madeProjectFrom = asProject.ctx.path;
        const project = await api.upsertProject({
          name: baseName(asProject.ctx.path),
          directory: asProject.ctx.path,
        });
        made.unshift(() => api.deleteProject(project.id, false));
        currentProjectId = project.id;
        await refreshProjects();
      }
      const chat = await api.createChat(zoneId, currentProjectId);
      made.unshift(() => api.deleteChat(chat.id));
      // Everything else is granted before the first turn runs. A path inside
      // the project the chat is now in needs no grant — the project covers it.
      const toGrant = currentPendingPaths
        .filter((p) => p.ctx.path !== madeProjectFrom)
        .filter((p) => !(p.ctx.project && p.ctx.project.projectId === currentProjectId))
        .map((p) => p.ctx.path);
      if (toGrant.length) await grantAll(chat.id, toGrant, "drop");
      if (currentNewProject && currentProjectId) {
        const projectId = currentProjectId;
        try {
          await api.setupNewProject(
            projectId,
            chat.id,
            currentText,
            ZONE_ICONS.map((i) => i.id),
            ZONE_COLOR_PRESETS,
          );
        } catch (e) {
          // The project still works under its placeholder name; say so rather
          // than holding the message hostage to a naming call.
          reportError("Couldn't name the new project")(e);
        }
        await refreshProjects();
        if (currentDrawIcon) {
          // Slower than naming, and nothing waits on it: the icon appears in
          // the sidebar when it is drawn.
          api
            .drawProjectIcon(projectId, chat.id)
            .then(() => refreshProjects())
            .catch(reportError("Couldn't draw the project icon"));
        }
      }
      if (currentSide) {
        await api.setChatModels(chat.id, currentSide);
        await refreshZones(); // the answers are named by these
      } else if (currentMode.type === "smart") {
        await setChatSmart(chat.id, true);
      }
      // Multizone session: a leader primary delegates to a sub-agent roster
      // rather than running perspective zones. Set the roster before sending so
      // the leader's first turn already knows which zones it can spawn.
      if (currentLeaderSelected) {
        const ids = [...currentSubagentIds].filter((id) => id !== zoneId);
        if (ids.length > 0) {
          await api.setChatSubagents(chat.id, ids).catch(reportError("Couldn't give the lead zone its sub-agents"));
        }
      } else {
        // Add the zones that answer beside it BEFORE sending so the first turn
        // already runs them. Skip any that match the primary zone. Run mode
        // inherits the global default (no per-chat override).
        for (const zid of currentPerspectiveIds) {
          if (currentSide || zid === zoneId) continue;
          try {
            await api.addPerspectiveZone(chat.id, zid);
          } catch (e) {
            reportError("Couldn't add a zone")(e);
          }
        }
      }
      // A tag's context goes into the first request, so the tags are on before it leaves.
      await Promise.all([...currentTagIds].map((tagId) => addChatTag(chat.id, tagId).catch(reportError("Couldn't tag the chat"))));
      // Each `/skill` hands the model its instructions, unseen (0.20.1).
      parts.push(...(await skillParts(commandsIn(currentText, skillNames), chat.id)));
      // From here the message is going: nothing below takes the chat back.
      made.length = 0;

      for (const { fileName, pages } of pdfSaves) {
        api.savePdfAttachment(chat.id, fileName, pages).catch(console.error);
      }

      // A failed turn shows its reason in the new chat's error card; the text and files go into that chat's
      // composer so it can be sent again, rather than vanishing with the page.
      const sentText = currentText;
      api.sendMessage(chat.id, parts).catch((e) => {
        console.error("first message failed:", e);
        if (sentText.trim() || currentPending.length) setComposerDraft(sentText, "append", chat.id, currentPending);
      });

      // Opening the chat (the whole list, then its reads) runs beside the request rather than ahead of it.
      try {
        await refreshChats();
        if (!movedOn()) await setActiveChat(chat.id);
      } catch (e) {
        reportError("Couldn't open the chat")(e);
      }

      if (!movedOn()) {
        setText("");
        setHomeScreenDraft("");
        setResearchArmed(false);
        tray.clear();
        setPendingPaths([]);
        pasteOffers.clear();
      }
    } catch (e) {
      reportError("Couldn't start the chat")(e);
      for (const undo of made) await undo().catch(console.error);
      if (made.length) void Promise.all([refreshProjects(), refreshChats()]).catch(console.error);
      if (movedOn()) {
        // The box was emptied for the new chat: what didn't leave comes back, beside what is there now.
        const words = [typed, useApp.getState().homeScreenDraft].filter((t) => t.trim()).join("\n\n");
        setText(words);
        setHomeScreenDraft(words); // also when the box is not on screen now
        tray.setPending((now) => [...currentPending, ...now]);
        setPendingPaths((now) => [...currentPendingPaths, ...now.filter((p) => !currentPendingPaths.some((c) => c.ctx.path === p.ctx.path))]);
      } else if (dictated !== null) setText(dictated);
    } finally {
      // Also when it was sent and the chat could not be opened: then this page is still the one shown.
      if (!movedOn()) leaving.current = false;
      setSending(false);
    }
  }

  function onKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    // The slash menu took this key (a pick), so it is not a send.
    if (e.defaultPrevented) return;
    if (sendsMessage(e, sendKey)) {
      e.preventDefault();
      if (startKind === "goal") planRef.current();
      else if (startKind === "board" || startKind === "meeting") void make();
      else start();
    } else if (e.key === "ArrowDown" && !text && showWork) {
      e.preventDefault();
      intoList();
    }
  }

  return (
    /* Balance (0.14.6). Two things were off. The block was centred *geometrically*
       in a tall window, which reads as low — the eye puts the centre of a page
       above its middle, which is why every poster and title slide sits its
       subject high. The asymmetric padding here is the correction: content
       centres in what is left after 9vh is taken off the bottom, so it lands
       where it looks centred rather than where it measures centred.

       And the column was narrower than the one it turns into. This composer was
       `max-w-2xl` and the in-chat composer is `max-w-3xl`, so sending the first
       message made the box you had just typed into jump 96px wider. Same width
       either side of that transition now, and the landing view stops looking
       like a small thing adrift in a large window.

       `overflow-y-auto` with real padding is what keeps that honest on a short
       window: centring plus a nudge has to degrade to scrolling, not clipping.
       Centred with `my-auto` on the column rather than `justify-center`, which
       pushes the top out of reach once a long prompt outgrows the window. */
    /* Since the home list (docs/designs/home-screen.md) the column hangs from a
       fixed height instead of centring: the box stays where it is however long
       the list under it is, and the list arriving moves nothing. One left edge
       for the greeting, the box and the rows. The column follows the pane, not
       the window: 768 px, 980 px with larger text in a big pane (4K). */
    <div
      ref={rootRef}
      className="@container relative flex flex-1 flex-col items-center overflow-y-auto px-4 pb-10 pt-[max(2rem,11vh)] short:pt-6 narrow:pt-8"
      onDragEnter={onDragEnter}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      {isDragOver && (
        <div className="pointer-events-none absolute inset-0 z-30 flex items-center justify-center bg-[var(--color-bg)]/70 backdrop-blur-sm">
          <div className="flex flex-col items-center gap-3 rounded-xl border-2 border-dashed border-[var(--color-accent)] bg-[var(--color-panel)]/80 px-10 py-8 text-sm text-[var(--color-text)]">
            <Upload size={28} className="text-[var(--color-accent)]" />
            <div>{canReadDropPaths() ? "Drop files to attach · folders to give access" : "Drop files to attach"}</div>
            <div className="text-xs text-[var(--color-text-muted)]">
              Images, PDFs, and text files supported
            </div>
          </div>
        </div>
      )}
      <div data-mz-column className="w-full max-w-3xl @[87rem]:max-w-[61.25rem]">
        {/* Greeting only. The line under it ("Ask anything to start, or pick a
            zone…") was onboarding text on a screen the user sees every day, and
            everything it pointed at — the composer, the zone chip — is directly
            below it and labelled. */}
        <div className="mb-6 px-1 @[87rem]:mb-8">
          <h1 className="text-[1.6875rem] font-semibold leading-tight tracking-tight text-[var(--color-text)] narrow:text-2xl @[87rem]:text-[2rem]">
            {startKind === "goal" ? "What should it get done?" : greeting}
          </h1>
        </div>

        {/* Composer */}
        <div className="rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-2 shadow-sm focus-within:border-[var(--color-accent)]">
          <StartTabs value={startKind} onChange={(k) => { setStart(k); taRef.current?.focus(); }} />
          <AttachError tray={tray} />
          <AudioModeRow tray={tray} />
          <AttachmentRow tray={tray} />
          <PendingPaths items={pendingPaths} onChange={setPendingPaths} canChooseProject={canChooseProject} />
          {chatLike && pendingPaths.length === 0 && <RecentFolders onPick={(p) => addPendingPaths([p])} />}
          <PathOffers
            offers={pasteOffers.offers}
            actions={() => [{
              label: "Give access",
              primary: true,
              title: "Hand it to the chat this message starts",
              run: (o) => {
                setPendingPaths((cur) => addPending(cur, [o], !canChooseProject));
                pasteOffers.dismiss(o.path);
              },
            }]}
            onDismiss={pasteOffers.dismiss}
          />
          {dropNotice && (
            <div className="mb-2 flex w-fit items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-1 text-xs text-amber-600 dark:text-amber-400">
              <span>{dropNotice}</span>
              <button onClick={() => setDropNotice(null)} className="hover:text-[var(--color-text)]" title="Dismiss">
                <X size={11} />
              </button>
            </div>
          )}
          {ocrFallback && hasVisualAttachment && (
            <div
              className="mb-2 flex w-fit items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-1 text-xs text-amber-600 dark:text-amber-400"
              title={`${effectiveModel} can't see pictures, so the text in attached pictures and PDFs is read out and sent instead. You can change this for each model in its zone or provider.`}
            >
              <ScanText size={11} />
              <span>Pictures are sent as text</span>
            </div>
          )}
          <DictationMeter dictation={dictation} />
          <SkillQueue names={commandsIn(text, tokens.skillNames)} off={commandsIn(text, tokens.offNames)} loading={sending} />
          <div className="relative">
          {tokens.slash !== null && (
            <SlashMenu
              query={tokens.slash}
              onPick={tokens.pick}
              onClose={tokens.dismiss}
              home={selectedProjectId}
              builtins={[{ name: "research", description: "Research the web, with sources" }]}
            />
          )}
          {tokens.highlighted && (
            <PromptHighlight
              ref={tokens.overlayRef}
              text={text}
              commands={tokens.names}
              caret={tokens.caret}
              paths={pendingPaths.map((p) => p.ctx.path)}
              className="px-2 py-1.5 text-sm leading-relaxed"
            />
          )}
          <textarea
            ref={taRef}
            data-composer=""
            aria-label="Message"
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              tokens.changed(e.target.value, e.target.selectionStart ?? e.target.value.length);
            }}
            {...tokens.textareaProps}
            onKeyDown={onKeyDown}
            onPaste={onPaste}
            rows={2}
            autoFocus
            placeholder={PLACEHOLDER[startKind]}
            className={`relative block max-h-[40vh] min-h-[3.25rem] w-full resize-none overflow-y-auto bg-transparent px-2 py-1.5 text-sm leading-relaxed outline-none ${tokens.textClass}`}
            style={{ scrollbarGutter: "stable" }}
          />
          </div>
          {/* Wraps on a phone (0.21) and in a narrow pane: the row is wider than a handset, and
              unwrapped its chips ran under the project and tag buttons. */}
          {startKind === "goal" && <GoalFields text={text} project={selectedProject} onLeaveProject={() => setSelectedProjectId(null)} onStarted={made} planRef={planRef} />}
          {(startKind === "board" || startKind === "meeting") && <MakeFields start={startKind} project={selectedProject} onLeaveProject={() => setSelectedProjectId(null)} busy={sending} onMake={() => void make()} />}
          <div className={`flex items-center gap-2 px-1 pt-1 narrow:flex-wrap @max-[36rem]:flex-wrap ${chatLike ? "" : "hidden"}`}>
            {/* Attach */}
            <button
              onClick={() => fileRef.current?.click()}
              className={`shrink-0 rounded-full p-1.5 ${CHROME_QUIET}`}
              title="Attach file"
            >
              <Paperclip size={15} />
            </button>
            <AddFolderButton onPick={addPendingPaths} className="shrink-0 rounded-full p-1.5" size={15} />
            <input
              ref={fileRef}
              type="file"
              multiple
              className="hidden"
              onChange={(e) => { tray.addFiles(e.target.files); e.target.value = ""; }}
            />

            {/* Dictation */}
            <MicButton dictation={dictation} />

            {/* What the chat will be — mode, and who else answers — reading
                left to right from the attach and mic buttons it follows. */}
            {/* On a phone the chips take a row of their own, under the buttons (polish round 1): squeezed
                between them they broke onto two lines in the middle of the box, or lay under the folder button. */}
            <div className="flex min-w-0 flex-1 items-center gap-2 narrow:order-last narrow:basis-full @max-[36rem]:order-last @max-[36rem]:basis-full">

            {sideOn && <SideFields side={side} />}
            {/* Mode */}
            {!sideOn && <div className="shrink-0">
              <button
                ref={menuBtnRef}
                onClick={() => setMenuOpen((v) => !v)}
                onKeyDown={(e) => { if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !menuOpen) { e.preventDefault(); setMenuOpen(true); } }}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                className={`flex items-center gap-1.5 rounded-full px-2.5 py-1 text-xs ${
                  menuOpen ? CHROME_ACTIVE : CHROME_OUTLINED
                }`}
              >
                  {mode.type === "quick" ? (
                    <>
                      <Zap size={12} className="text-[var(--color-accent)]" />
                      {baseZone ? `Quick · ${baseZone.name}` : "Quick"}
                    </>
                  ) : mode.type === "smart" ? (
                    <>
                      <Brain size={12} className="text-[var(--color-accent)]" />
                      Smart
                    </>
                  ) : mode.type === "multizone" ? (
                    <>
                      <Users size={12} className="text-[var(--color-accent)]" />
                      {effectiveLeaderZone ? `Multizone · ${effectiveLeaderZone.name}` : "Multizone"}
                    </>
                  ) : selectedZone ? (
                    <>
                      <span
                        className="flex h-3.5 w-3.5 items-center justify-center rounded"
                        style={{ background: selectedZone.accentColor ?? "var(--color-accent)" }}
                      >
                        {(() => {
                          const Icon = getZoneIcon(selectedZone.icon);
                          return <Icon size={9} color="white" />;
                        })()}
                      </span>
                      {selectedZone.name}
                    </>
                  ) : (
                    <>
                      <Layers size={12} /> Choose a zone
                    </>
                  )}
                  <ChevronDown size={12} className="ml-auto shrink-0" />
                </button>

                <Popover
                  open={menuOpen}
                  onClose={() => setMenuOpen(false)}
                  anchorRef={menuBtnRef}
                  side="top"
                  align="start"
                  zIndex={30}
                  className="max-h-72 min-w-[16.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
                >
                  <div role="menu" aria-label="Mode">
                      <button
                        onClick={() => { setMode({ type: "quick" }); setMenuOpen(false); }}
                        role="menuitemradio"
                        aria-checked={mode.type === "quick"}
                        className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                        title="Every message goes to your base zone (Settings → Chat)"
                      >
                        <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--color-panel-hover)]"><Zap size={11} className="text-[var(--color-accent)]" /></span>
                        <div className="flex-1">
                          <div>Quick</div>
                          <div className="text-xs text-[var(--color-text-muted)]">
                            {baseZone
                              ? `Base zone · ${baseZone.name}`
                              : quickModel
                              ? `No base zone · ${quickModel}`
                              : "No base zone set"}
                          </div>
                        </div>
                        {mode.type === "quick" && <Check size={12} className="text-[var(--color-accent)]" />}
                      </button>
                      <button
                        onClick={() => { setMode({ type: "smart" }); setMenuOpen(false); }}
                        role="menuitemradio"
                        aria-checked={mode.type === "smart"}
                        className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                        title="A small model picks the best zone for each message"
                      >
                        <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--color-panel-hover)]"><Brain size={11} className="text-[var(--color-accent)]" /></span>
                        <div className="flex-1">
                          <div>Smart</div>
                          <div className="text-xs text-[var(--color-text-muted)]">
                            The best zone is picked for each message
                          </div>
                        </div>
                        {mode.type === "smart" && <Check size={12} className="text-[var(--color-accent)]" />}
                      </button>
                      <button
                        onClick={() => { setMode({ type: "multizone" }); setMenuOpen(false); }}
                        role="menuitemradio"
                        aria-checked={mode.type === "multizone"}
                        className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                        disabled={!multizoneAvailable}
                        title={
                          multizoneAvailable
                            ? "A lead zone asks several others, then writes one answer from theirs"
                            : "Make a lead zone to use Multizone"
                        }
                      >
                        <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--color-panel-hover)]"><Users size={11} className="text-[var(--color-accent)]" /></span>
                        <div className="flex-1">
                          <div>Multizone</div>
                          <div className="text-xs text-[var(--color-text-muted)]">
                            {multizoneAvailable
                              ? "A lead zone asks several others, then writes one answer"
                              : "Needs a lead zone"}
                          </div>
                        </div>
                        {mode.type === "multizone" && <Check size={12} className="text-[var(--color-accent)]" />}
                      </button>

                      {zones.length > 0 && <div className="my-1 border-t border-[var(--color-border)]" />}
                      {zones.map((z) => {
                        const ZoneIcon = getZoneIcon(z.icon);
                        const active = mode.type === "zone" && mode.id === z.id;
                        return (
                          <button
                            key={z.id}
                            onClick={() => { setMode({ type: "zone", id: z.id }); setMenuOpen(false); }}
                            role="menuitemradio"
                            aria-checked={active}
                            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                            title={`Use the "${z.name}" zone for every message in this chat`}
                          >
                            <span
                              className="flex h-5 w-5 shrink-0 items-center justify-center rounded"
                              style={{ background: z.accentColor ?? "var(--color-accent)" }}
                            >
                              <ZoneIcon size={11} color="white" />
                            </span>
                            <div className="flex-1">
                              <div>{z.name}</div>
                              <div className="text-xs text-[var(--color-text-muted)]">{zoneModel(z)}</div>
                            </div>
                            {active && <Check size={12} className="text-[var(--color-accent)]" />}
                          </button>
                        );
                      })}

                      <div className="my-1 border-t border-[var(--color-border)]" />
                      <button
                        onClick={() => { setMenuOpen(false); openZoneEditor(null); }}
                        className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                      >
                        <span className="flex h-5 w-5 shrink-0 items-center justify-center"><Layers size={12} /></span> New zone…
                      </button>
                  </div>
                </Popover>
              </div>}

            {/* Multizone leader picker — choose which Response Leader orchestrates
                (only when picking the dedicated Multizone mode with >1 leader). */}
            {!sideOn && mode.type === "multizone" && leaderZones.length > 1 && (
              <LeaderPicker
                leaderZones={leaderZones}
                selectedId={effectiveLeaderZone?.id ?? null}
                open={leaderMenuOpen}
                setOpen={setLeaderMenuOpen}
                onSelect={(id) => { setMultizoneLeaderId(id); setLeaderMenuOpen(false); }}
              />
            )}

            {/* Multizone sub-agents (leader primary) OR zones side by side (any other
                primary) — the two are mutually exclusive per chat. */}
            {zones.length > 0 && leaderSelected && (
              <SubagentPicker
                zones={zones}
                leaderZoneId={effectiveLeaderZone?.id ?? null}
                selected={selectedSubagentIds}
                open={subagentMenuOpen}
                setOpen={setSubagentMenuOpen}
                onToggle={(id) =>
                  setSelectedSubagentIds((s) => {
                    const n = new Set(s);
                    if (n.has(id)) n.delete(id);
                    else n.add(id);
                    return n;
                  })
                }
              />
            )}
            {zones.length > 0 && !sideOn && !leaderSelected && mode.type !== "multizone" && (
              <PerspectivePicker
                zones={zones}
                primaryZoneId={mode.type === "zone" ? mode.id : null}
                selected={selectedPerspectiveIds}
                open={perspMenuOpen}
                setOpen={setPerspMenuOpen}
                globalMode={globalPerspectiveMode}
                onToggle={(id) =>
                  setSelectedPerspectiveIds((s) => {
                    const n = new Set(s);
                    if (n.has(id)) n.delete(id);
                    else n.add(id);
                    return n;
                  })
                }
              />
            )}

            </div>{/* end left group */}

            {/* Filing and send, gathered at the right edge. Project and tag say
                where this chat goes rather than what it is, so they belong with
                the button that sends it, not spread across the bar — and at a
                tighter gap than the rest of the row, to read as one cluster. */}
            <div className="flex shrink-0 items-center gap-1 narrow:ml-auto @max-[36rem]:ml-auto">

            {/* Project — custom dropdown. Always shown: "New project" and "New
                study project" live in it, and they are how a first project
                gets made without a trip to settings. */}
            {(
              <div className="shrink-0">
                {/* Icon only, and the same folder glyph the active chat's header
                    uses for the same thing — this is the one control that named
                    its own empty state ("No project"), which is the least
                    interesting thing the composer could be saying. A chosen
                    project shows its own icon, colour and name: the first chat
                    of a new project has nothing else to say where it goes. */}
                <button
                  ref={projectMenuBtnRef}
                  aria-haspopup="dialog" aria-expanded={projectMenuOpen} onClick={() => setProjectMenuOpen((v) => !v)}
                  title={
                    newProjectKind
                      ? `A new ${newProjectKind === "study" ? "study " : ""}project, named from your message — click to change`
                      : selectedProject
                      ? `Project: ${selectedProject.name} — click to change`
                      : "No project — click to file this chat under one, or start a new one"
                  }
                  aria-label={
                    newProjectKind
                      ? newProjectKind === "study" ? "New study project" : "New project"
                      : selectedProject ? `Project: ${selectedProject.name}` : "No project"
                  }
                  className={`flex items-center gap-1 rounded-full ${newProjectKind || selectedProject ? "px-2 py-1" : "p-1.5"} ${
                    projectMenuOpen || newProjectKind ? CHROME_ACTIVE : CHROME_QUIET
                  }`}
                >
                  {newProjectKind ? (
                    <>
                      {newProjectKind === "study" ? <GraduationCap size={14} /> : <FolderPlus size={14} />}
                      <span className="text-xs">
                        {newProjectKind === "study" ? "New study project" : "New project"}
                      </span>
                      {drawIcon && <PenTool size={11} className="opacity-70" />}
                    </>
                  ) : selectedProject ? (
                    <>
                      <span
                        className="flex h-[0.9375rem] w-[0.9375rem] shrink-0 items-center justify-center rounded"
                        style={{ background: selectedProject.accentColor ?? "var(--color-accent)" }}
                      >
                        <SelectedProjectIcon size={10} color="white" />
                      </span>
                      <span className="max-w-32 truncate text-xs">{selectedProject.name}</span>
                    </>
                  ) : (
                    <Folder size={15} />
                  )}
                </button>
                <Popover
                  open={projectMenuOpen}
                  onClose={() => setProjectMenuOpen(false)}
                  anchorRef={projectMenuBtnRef}
                  side="top"
                  align="center"
                  zIndex={30}
                  className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
                >
                  <div>
                      <button
                        onClick={() => { setSelectedProjectId(null); setNewProjectKind(null); setProjectMenuOpen(false); }}
                        className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                      >
                        <span className="text-[var(--color-text-muted)]">No project</span>
                        {!selectedProjectId && !newProjectKind && <Check size={12} className="ml-auto text-[var(--color-accent)]" />}
                      </button>
                      {NEW_PROJECT_KINDS.map(({ kind, label, Icon, hint }) => (
                        <button
                          key={kind}
                          onClick={() => { setNewProjectKind(kind); setSelectedProjectId(null); setProjectMenuOpen(false); }}
                          title={hint}
                          className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                        >
                          <Icon size={13} className="text-[var(--color-text-muted)]" />
                          {label}
                          {newProjectKind === kind && <Check size={12} className="ml-auto text-[var(--color-accent)]" />}
                        </button>
                      ))}
                      {newProjectKind && (
                        <button
                          onClick={() => setDrawIcon((v) => !v)}
                          aria-pressed={drawIcon}
                          title="The model draws an icon for the project. You can pick it again later, under Generated."
                          className="flex w-full items-center gap-2 px-3 py-1.5 pl-8 text-left text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                        >
                          <PenTool size={12} />
                          Draw an icon
                          <span
                            className={`relative ml-auto h-3.5 w-6 shrink-0 rounded-full transition-colors ${drawIcon ? "bg-[var(--color-accent)]" : "bg-[var(--color-border)]"}`}
                          >
                            <span className={`absolute left-0.5 top-0.5 h-2.5 w-2.5 rounded-full bg-white transition-transform ${drawIcon ? "translate-x-2.5" : ""}`} />
                          </span>
                        </button>
                      )}
                      {projects.length > 0 && <div className="my-1 border-t border-[var(--color-border)]" />}
                      {liveProjects(projects).map((p) => {
                        // Same swatch the in-chat project picker uses, so a
                        // project is recognisable by its colour in both menus.
                        const Icon = getZoneIcon(p.icon);
                        return (
                          <button
                            key={p.id}
                            onClick={() => { setSelectedProjectId(p.id); setNewProjectKind(null); setProjectMenuOpen(false); }}
                            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                          >
                            <span
                              className="flex h-4 w-4 shrink-0 items-center justify-center rounded"
                              style={{ background: p.accentColor ?? "var(--color-accent)" }}
                            >
                              <Icon size={10} color="white" />
                            </span>
                            {p.name}
                            {selectedProjectId === p.id && !newProjectKind && <Check size={12} className="ml-auto text-[var(--color-accent)]" />}
                          </button>
                        );
                      })}
                  </div>
                </Popover>
              </div>
            )}

            {/* Tags */}
            {tags.length > 0 && (
              <div className="relative flex shrink-0 items-center gap-1">
                {Array.from(selectedTagIds).map((tid) => {
                  const t = tags.find((tg) => tg.id === tid);
                  if (!t) return null;
                  return (
                    <span
                      key={tid}
                      className="flex shrink-0 items-center gap-0.5 rounded-full px-1.5 py-0.5 text-xs text-white"
                      style={{ background: t.color ?? "var(--color-accent)" }}
                    >
                      {t.name}
                      <button type="button" aria-label="Remove this tag filter" title="Remove this tag filter" onClick={() => setSelectedTagIds((s) => { const n = new Set(s); n.delete(tid); return n; })} className="opacity-70 hover:opacity-100">
                        <X size={9} />
                      </button>
                    </span>
                  );
                })}
                <button
                  ref={tagMenuBtnRef}
                  aria-haspopup="dialog" aria-expanded={tagMenuOpen} onClick={() => setTagMenuOpen((v) => !v)}
                  title="Tag this chat"
                  aria-label="Tag this chat"
                  className={`flex items-center rounded-full p-1.5 ${
                    tagMenuOpen ? CHROME_ACTIVE : CHROME_QUIET
                  }`}
                >
                  <Tag size={15} />
                </button>
                <Popover
                  open={tagMenuOpen}
                  onClose={() => setTagMenuOpen(false)}
                  anchorRef={tagMenuBtnRef}
                  side="top"
                  align="end"
                  zIndex={30}
                  className="min-w-[10rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
                >
                  <div>
                      {tags.map((t) => {
                        const active = selectedTagIds.has(t.id);
                        return (
                          <button
                            key={t.id}
                            onClick={() => { setSelectedTagIds((s) => { const n = new Set(s); if (active) n.delete(t.id); else n.add(t.id); return n; }); }}
                            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                          >
                            <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: t.color ?? "var(--color-accent)" }} />
                            {t.name}
                            {active && <Check size={12} className="ml-auto text-[var(--color-accent)]" />}
                          </button>
                        );
                      })}
                  </div>
                </Popover>
              </div>
            )}

            {/* Icon only, like the two beside it. The paper plane is the most
                recognisable glyph in the row and the Enter key sends anyway;
                the accent fill is what marks this as the one action here. */}
            <button
              onClick={start}
              disabled={!canSend && !sendConnects}
              className={`flex shrink-0 items-center justify-center rounded-full p-2 ${PRIMARY_ACTION}`}
              title={sideOn && side.models.length < 2 ? "Connect a second model first" : quickSelectedButUnavailable && !sideOn ? (noModel ? "Connect a model first" : "Set a default model first") : zoneGone && !sideOn ? "Choose a zone first" : "Send"}
              aria-label="Send"
            >
              {sending ? <Loader2 size={15} className="animate-spin" /> : <Send size={15} />}
            </button>

            </div>{/* end right cluster */}
          </div>
        </div>

        {sideOn && <OnlyOneModel side={side} />}
        {quickSelectedButUnavailable && !noModel && chatLike && !sideOn && (
          <div className="mt-2 flex items-center justify-center gap-1 text-xs text-[var(--color-text-muted)]">
            {mode.type === "smart" ? "Smart chat" : "Quick chat"} needs a default model.
            <button onClick={openSettings} className="inline-flex items-center gap-1 text-[var(--color-accent)] hover:underline coarse:min-h-10 coarse:px-2">
              <SettingsIcon size={11} /> Open settings
            </button>
          </div>
        )}
        {mode.type === "quick" && chatLike && !sideOn && !quickSelectedButUnavailable && ((selectedProject?.directory && !selectedProject.studyMode) || pendingPaths.length > 0) && (
          <FilesNeedZone quick={baseZone} project={selectedProject} onUse={(id) => setMode({ type: "zone", id })} />
        )}
        {smartWithNoZones && !sideOn && (
          <div className="mt-2 flex items-center justify-center gap-1 text-xs text-[var(--color-text-muted)]">
            No zones yet. Smart chat works like Quick chat until you
            <button onClick={() => openZoneEditor(null)} className="inline-flex items-center gap-1 text-[var(--color-accent)] hover:underline">
              create one
            </button>
          </div>
        )}
        {multizoneSelectedButUnavailable && !sideOn && (
          <div className="mt-2 flex items-center justify-center gap-1 text-xs text-[var(--color-text-muted)]">
            Multizone needs a lead zone.
            <button onClick={() => openZoneEditor(null)} className="inline-flex items-center gap-1 text-[var(--color-accent)] hover:underline">
              Create one
            </button>
          </div>
        )}
        {!leaderSelected && !sideOn && selectedPerspectiveIds.size > 0 && (
          <p className="mt-2 text-center text-xs text-[var(--color-text-muted)]">
            {selectedPerspectiveIds.size + 1} zones will answer side by side,{" "}
            {globalPerspectiveMode === "sequential" ? "one at a time" : "all at once"} (change in Settings → Runs).
          </p>
        )}
        {leaderSelected && (
          <p className="mt-2 flex items-center justify-center gap-1 text-center text-xs text-[var(--color-text-muted)]">
            <Crown size={11} className="text-amber-500" />
            {effectiveLeaderZone?.name} will coordinate{" "}
            {selectedSubagentIds.size > 0
              ? `${selectedSubagentIds.size} sub-agent${selectedSubagentIds.size > 1 ? "s" : ""}`
              : "sub-agents you choose"}
            , present opposing views to each, and synthesize one answer.
          </p>
        )}
        {showWork && startKind === "goal" && <DaySoFar all={feed.all} goals={feed.goals} />}
        {showWork && startKind !== "goal" && (feed.ready || noModel) && (
          <HomeList rows={rows} tries={tries} noModel={noModel} typing={chatLike && text.trim().length > 0} onTry={onTry} onLeave={backToBox} />
        )}
      </div>
    </div>
  );
}

/** New-chat composer control for adding zones that answer side by side with the
 * primary (mode) zone. Mirrors the in-chat header picker. */
function PerspectivePicker({
  zones,
  primaryZoneId,
  selected,
  open,
  setOpen,
  globalMode,
  onToggle,
}: {
  zones: Zone[];
  primaryZoneId: string | null;
  selected: Set<string>;
  open: boolean;
  setOpen: (v: boolean | ((p: boolean) => boolean)) => void;
  globalMode: "sequential" | "parallel";
  onToggle: (zoneId: string) => void;
}) {
  const zoneModel = useZoneModel();
  // The primary zone can't also be a perspective of itself.
  const addable = zones.filter((z) => z.id !== primaryZoneId);
  const count = addable.filter((z) => selected.has(z.id)).length;

  const openBtnRef = useRef<HTMLButtonElement>(null);

  return (
    <div className="shrink-0">
      <button
        ref={openBtnRef}
        aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen((v) => !v)}
        title="Side by side: more zones answer in the same chat, and can ask each other"
        className={`flex items-center gap-1.5 rounded-full px-2.5 py-1 text-xs ${
          count > 0 || open ? CHROME_ACTIVE : CHROME_OUTLINED
        }`}
      >
        <SplitSquareHorizontal size={12} />
        {count > 0 ? `+${count} zone${count > 1 ? "s" : ""}` : "Add zones"}
      </button>
      <Popover
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={openBtnRef}
        side="top"
        align="center"
        zIndex={30}
        className="max-h-72 min-w-[15rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div>
            <div className="px-3 py-1.5 text-2xs font-medium text-[var(--color-text-muted)]">
              Answer side by side with the zone you picked
            </div>
            {addable.length === 0 && (
              <div className="px-3 py-2 text-xs text-[var(--color-text-muted)]">
                No other zones to add.
              </div>
            )}
            {addable.map((z) => {
              const ZoneIcon = getZoneIcon(z.icon);
              const active = selected.has(z.id);
              return (
                <button
                  key={z.id}
                  onClick={() => onToggle(z.id)}
                  className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                >
                  <span
                    className="flex h-5 w-5 shrink-0 items-center justify-center rounded"
                    style={{ background: z.accentColor ?? "var(--color-accent)" }}
                  >
                    <ZoneIcon size={11} color="white" />
                  </span>
                  <div className="flex-1 min-w-0">
                    <div className="truncate">{z.name}</div>
                    <div className="truncate text-xs text-[var(--color-text-muted)]">{zoneModel(z)}</div>
                  </div>
                  {active && <Check size={12} className="shrink-0 text-[var(--color-accent)]" />}
                </button>
              );
            })}
            <div className="my-1 border-t border-[var(--color-border)]" />
            <div className="px-3 py-1.5 text-2xs text-[var(--color-text-muted)]">
              They answer {globalMode === "sequential" ? "one at a time" : "all at once"} (Settings → Runs).
            </div>
        </div>
      </Popover>
    </div>
  );
}

/** New-chat composer control for choosing which Response Leader orchestrates a
 * Multizone session. Shown only in the dedicated Multizone mode when more than
 * one leader zone exists; otherwise the single leader is used implicitly. */
function LeaderPicker({
  leaderZones,
  selectedId,
  open,
  setOpen,
  onSelect,
}: {
  leaderZones: Zone[];
  selectedId: string | null;
  open: boolean;
  setOpen: (v: boolean | ((p: boolean) => boolean)) => void;
  onSelect: (zoneId: string) => void;
}) {
  const zoneModel = useZoneModel();
  const openBtnRef = useRef<HTMLButtonElement>(null);

  return (
    <div className="shrink-0">
      <button
        ref={openBtnRef}
        onClick={() => setOpen((v) => !v)}
        title="The lead zone: it asks the others and writes the answer"
        className="flex items-center gap-1.5 rounded-full border border-amber-500 px-2.5 py-1 text-xs text-amber-500 transition hover:opacity-90"
      >
        <Crown size={12} />
        Lead zone
        <ChevronDown size={12} />
      </button>
      <Popover
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={openBtnRef}
        side="top"
        align="center"
        zIndex={30}
        className="max-h-72 min-w-[15rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div>
            <div className="px-3 py-1.5 text-2xs font-medium text-[var(--color-text-muted)]">
              Lead zone for this chat
            </div>
            {leaderZones.map((z) => {
              const ZoneIcon = getZoneIcon(z.icon);
              const active = z.id === selectedId;
              return (
                <button
                  key={z.id}
                  onClick={() => onSelect(z.id)}
                  className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                >
                  <span
                    className="flex h-5 w-5 shrink-0 items-center justify-center rounded"
                    style={{ background: z.accentColor ?? "var(--color-accent)" }}
                  >
                    <ZoneIcon size={11} color="white" />
                  </span>
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-1 truncate">
                      <span className="truncate">{z.name}</span>
                      <Crown size={10} className="shrink-0 text-amber-500" />
                    </div>
                    <div className="truncate text-xs text-[var(--color-text-muted)]">{zoneModel(z)}</div>
                  </div>
                  {active && <Check size={12} className="shrink-0 text-[var(--color-accent)]" />}
                </button>
              );
            })}
        </div>
      </Popover>
    </div>
  );
}

/** New-chat composer control for picking the sub-agent roster of a multizone
 * session. Shown only when the primary zone is a Response Leader; the leader
 * delegates to the chosen zones via the subchat tools. */
function SubagentPicker({
  zones,
  leaderZoneId,
  selected,
  open,
  setOpen,
  onToggle,
}: {
  zones: Zone[];
  leaderZoneId: string | null;
  selected: Set<string>;
  open: boolean;
  setOpen: (v: boolean | ((p: boolean) => boolean)) => void;
  onToggle: (zoneId: string) => void;
}) {
  const zoneModel = useZoneModel();
  // The leader can't also be its own sub-agent.
  const addable = zones.filter((z) => z.id !== leaderZoneId);
  const count = addable.filter((z) => selected.has(z.id)).length;

  const openBtnRef = useRef<HTMLButtonElement>(null);

  return (
    <div className="shrink-0">
      <button
        ref={openBtnRef}
        onClick={() => setOpen((v) => !v)}
        title="The zones the lead can ask"
        className={`flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs transition ${
          count > 0
            ? "border-amber-500 text-amber-500"
            : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-text)]"
        }`}
      >
        <Users size={12} />
        {count > 0 ? `${count} sub-agent${count > 1 ? "s" : ""}` : "Sub-agents"}
      </button>
      <Popover
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={openBtnRef}
        side="top"
        align="center"
        zIndex={30}
        className="max-h-72 min-w-[15rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div>
            <div className="px-3 py-1.5 text-2xs font-medium text-[var(--color-text-muted)]">
              Zones the lead can ask
            </div>
            {addable.length === 0 && (
              <div className="px-3 py-2 text-xs text-[var(--color-text-muted)]">
                No other zones to add.
              </div>
            )}
            {addable.map((z) => {
              const ZoneIcon = getZoneIcon(z.icon);
              const active = selected.has(z.id);
              return (
                <button
                  key={z.id}
                  onClick={() => onToggle(z.id)}
                  className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
                >
                  <span
                    className="flex h-5 w-5 shrink-0 items-center justify-center rounded"
                    style={{ background: z.accentColor ?? "var(--color-accent)" }}
                  >
                    <ZoneIcon size={11} color="white" />
                  </span>
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-1 truncate">
                      <span className="truncate">{z.name}</span>
                      {z.isLeader && <Crown size={10} className="shrink-0 text-amber-500" />}
                    </div>
                    <div className="truncate text-xs text-[var(--color-text-muted)]">{zoneModel(z)}</div>
                  </div>
                  {active && <Check size={12} className="shrink-0 text-[var(--color-accent)]" />}
                </button>
              );
            })}
            <div className="my-1 border-t border-[var(--color-border)]" />
            <div className="px-3 py-1.5 text-2xs text-[var(--color-text-muted)]">
              The lead asks these, then writes one answer from theirs.
            </div>
        </div>
      </Popover>
    </div>
  );
}

/**
 * Folders handed to chats lately (0.19.3 backlog), one click from being handed
 * to the chat this message starts. Hidden once a folder is chosen, and when
 * there are none.
 */
function RecentFolders({ onPick }: { onPick: (path: string) => void }) {
  const [folders, setFolders] = useState<string[]>([]);
  useEffect(() => { api.recentFolders(4).then(setFolders).catch(() => setFolders([])); }, []);
  if (folders.length === 0) return null;
  return (
    <div className="flex flex-wrap items-center gap-1 px-1 pb-1 text-2xs text-[var(--color-text-muted)]">
      <span className="mr-0.5">Recent folders</span>
      {folders.map((f) => (
        <button key={f} type="button" title={`Give this chat ${f}`} onClick={() => onPick(f)}
          className="flex items-center gap-1 rounded-full border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)] hover:text-[var(--color-text)]">
          <Folder size={11} className="shrink-0" />
          <span className="max-w-[10rem] truncate">{titled(isolated(baseName(f), true))}</span>
        </button>
      ))}
    </div>
  );
}
