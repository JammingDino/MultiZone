import { useEffect } from "react";
import { leaveSleepOut, readList, refreshChatsSoon, useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { openPacks } from "@/lib/packs";
import { loadUiRow } from "@/lib/uiState";
import { coalesce } from "@/lib/coalesce";
import { createResumeGate } from "@/lib/resumeGate";
import { planIntake, withShared, type ShareIntake } from "@/lib/shareIntake";
import { setUi } from "@/lib/uiState";
import { stagedOf } from "@/lib/stagedFiles";
import { browserRemoteOrigin, isLocalBrowser } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import { newBoard } from "@/components/Sidebar/BoardList";
import { openAutomation } from "@/lib/openAutomation";
import { phoneNow } from "@/lib/mobileLayout";
import { chatNoteId, clearChatNotices, notifyWaiting, onNoticeTap } from "@/lib/notify";
import { afterPaint } from "@/lib/afterPaint";
import { readAskedBefore } from "@/lib/askedBefore";
import { whenSeen } from "@/lib/appActivity";

let primed = false;
const tagsSoon = whenSeen(coalesce(() => readList("tags", () => useApp.getState().refreshTags())));
/** A settings row to what reads it again; a burst of writes (a slider) is read once or twice. */
const ROWS = new Map(Object.entries({
  theme: coalesce(() => readList("theme", () => useApp.getState().loadThemeFromBackend())),
  app_settings: coalesce(() => readList("app_settings", () => useApp.getState().loadAppSettings())),
  default_zone_id: coalesce(() => readList("default_zone_id", () => useApp.getState().loadDefaultZone())),
  ui: coalesce(() => readList("ui", () => loadUiRow(api))),
}));

/** `main.tsx` asks before the app is mounted, so the first mount doesn't. Every later one does: pairing with another computer mounts it again. */
export function primeAppData(): Promise<unknown> {
  primed = true;
  return loadAppData();
}

/** Asks for everything the first screen draws; settles when it is all in or has failed. */
function loadAppData(): Promise<unknown> {
  const s = useApp.getState();
  // Runs a crash or an outage interrupted, marked in the list (0.22.0).
  void readList("interrupted", s.loadInterruptedRuns);
  // A chat that waits for an answer is marked in the lists, though it asked before this window was there.
  void readList("questions", readAskedBefore);
  void readList("skills", s.refreshSkills);
  // Tool calls and the context panel name MCP servers, so the list is needed
  // from the start rather than only once Settings → MCP has been opened.
  void readList("mcp", s.refreshMcpServers);
  return Promise.allSettled([
    readList("providers", s.refreshProviders), readList("zones", s.refreshZones), readList("chats", s.refreshChats), readList("projects", s.refreshProjects), readList("tags", s.refreshTags),
    readList("theme", s.loadThemeFromBackend), readList("default_zone_id", s.loadDefaultZone), readList("app_settings", s.loadAppSettings), readList("ui", () => loadUiRow(api)),
    s.activeChatId ? s.loadMessages(s.activeChatId) : null,
  ]);
}

/**
 * Loads the app's lists and settings once, and keeps them current. It lives in
 * the shell, not the sidebar: a hidden sidebar is unmounted on a wide window,
 * and starting with it hidden left every zone chat unable to send.
 */
export function useAppData() {
  useEffect(() => {
    if (primed) primed = false;
    else void loadAppData();
  }, []);

  // Catch up when the screen comes back: events that fell in the gap are gone, so a finished answer must be read
  // rather than waited for. (The backend keeps the process alive meanwhile: keep_alive.rs.)
  useEffect(() => {
    const gate = createResumeGate();
    const resume = () => {
      if (document.visibilityState === "hidden") { gate.hidden(); return; }
      if (gate.visible()) void gate.run(() => useApp.getState().resyncAfterReconnect());
    };
    document.addEventListener("visibilitychange", resume);
    // The Android notification's Stop (MainActivity.onNewIntent) stops every run.
    (window as unknown as { __mzStopAll?: () => void }).__mzStopAll = () => {
      for (const id of Object.keys(useApp.getState().streamingByChat)) void useApp.getState().stopChat(id);
    };
    return () => document.removeEventListener("visibilitychange", resume);
  }, []);

  // The computer slept. On another device only that device did: the computer worked on.
  useEffect(() => {
    let ticked = Date.now();
    const timer = window.setInterval(() => {
      const gap = Date.now() - ticked;
      ticked += gap;
      if (gap > 5 * 60_000 && !api.filesElsewhere()) leaveSleepOut(gap);
    }, 10_000); // what a time is wrong by at most
    return () => window.clearInterval(timer);
  }, []);

  // A share from another app or a launcher shortcut (Android: ShareIntakePlugin): taken at start and whenever
  // MainActivity says a new one came in. The backend answers empty everywhere else.
  useEffect(() => {
    onNoticeTap((note) => void openNoticed(note));
    const run = (p: ShareIntake | null) => {
      const plan = planIntake(p);
      const s = useApp.getState();
      if (plan.kind === "notice") void openNoticed(plan.note);
      else if (plan.kind === "chat" || plan.kind === "share") {
        if (plan.kind === "share") {
          setUi("home.start", "chat"); // a picture alone landed under Board or Goal, which don't take it
          // Added to a message half written there, never in its place.
          s.triggerNewChat(null, { draft: withShared(s.homeScreenDraft, plan.text), attachments: stagedOf("home") });
          useApp.setState((now) => ({ researchArmed: false, incomingFiles: [...now.incomingFiles, ...plan.files] }));
          if (plan.note) reportError("Share to MultiZone")(new Error(plan.note));
        } else s.triggerNewChat(null);
        void s.setActiveChat(null);
      } else if (plan.kind === "install") void api.openInstallLink(plan.link).then((r) => openPacks({ install: r.pack })).catch(reportError("Couldn't open the pack link"));
      else if (plan.kind === "board") void newBoard().catch(reportError("Couldn't make the board"));
    };
    const take = () => void import("@tauri-apps/api/core").then((m) => m.invoke<ShareIntake>("take_share_intake")).then(run).catch(reportError("Couldn't open what was shared"));
    const w = window as unknown as { __mzShareIntake?: () => void; __mzShareIntakeWith?: (p: ShareIntake) => void };
    w.__mzShareIntakeWith = run; // the same path, for a browser to simulate a share
    // A browser tab has a stand-in shell with no such command: asking would only toast an error at every start.
    if (!("__TAURI_INTERNALS__" in window) || isLocalBrowser() || browserRemoteOrigin()) return;
    w.__mzShareIntake = take;
    take();
  }, []);

  // An install link (multizone://install?url=https://…) opened the app: show the pack's install preview, install nothing.
  useEffect(() => {
    const a = api.onPackLink(({ pack }) => openPacks({ install: pack }));
    const b = api.onPackLinkError(({ error }) => reportError("Couldn't open the pack link")(new Error(error)));
    return () => { void a.then((f) => f()); void b.then((f) => f()); };
  }, []);

  useChangesElsewhere();

  // Opening a chat (or coming back to the app showing it) takes its notices out of the shade.
  useEffect(() => {
    const clear = () => { const id = useApp.getState().activeChatId; if (id && !document.hidden) void clearChatNotices(id); };
    // After the frame that shows it: the calls out to the system were part of every switch.
    const off = useApp.subscribe((s, p) => { if (s.activeChatId !== p.activeChatId) afterPaint(clear); });
    document.addEventListener("visibilitychange", clear);
    window.addEventListener("focus", clear);
    clear();
    return () => { off(); document.removeEventListener("visibilitychange", clear); window.removeEventListener("focus", clear); };
  }, []);

  // A goal that needs the user, or checked in, says so (docs/GOALS.md): on the desktop and on a paired phone.
  useEffect(() => {
    const unlisten = api.onGoalsChanged(({ notify }) => {
      if (!notify) return;
      const { notifyWhenWaiting, notifyPreview, notifyFlashTaskbar } = useApp.getState().appSettings;
      if (notifyWhenWaiting) void notifyWaiting(notify.title, notifyPreview ? notify.body : "", notifyFlashTaskbar, notify.chatId);
    });
    return () => { unlisten.then((fn) => fn()); };
  }, []);
}

/** What a tapped notice is about, in front of whatever was open: a chat, or an automation. A notice about neither, or one deleted since, only opens the app. */
async function openNoticed(note: number) {
  const find = () => useApp.getState().chats.find((c) => chatNoteId(c.id) === note);
  if (!find()) await useApp.getState().refreshChats(); // still starting, or a chat made while the page was asleep
  const chat = find(), s = useApp.getState();
  if (!chat) {
    const automation = (await api.listTriggers(true).catch(() => [])).find((t) => chatNoteId(t.id) === note);
    if (automation) openAutomation(automation.id);
    return;
  }
  if (s.settingsOpen) s.closeSettings();
  if (phoneNow()) useApp.setState({ sidebarOpen: false, workspaceOpen: false });
  await s.setActiveChat(chat.id);
}

/** Settings and lists changed outside this window (the other one, the HTTP API, a model) are read again. The quick window uses it too. */
export function useChangesElsewhere() {
  // A preference can now be changed from outside this window — over the HTTP
  // API, or by a model calling `app_control`. Re-read the key that changed so
  // "switch to dark mode" is a thing that happens rather than a row in the
  // database the window learns about on its next restart.
  useEffect(() => {
    const unlisten = api.onSettingsUpdated(({ key }) => void ROWS.get(key)?.());
    return () => { unlisten.then((fn) => fn()); };
  }, []);

  // Same idea, one level up: any write through the API or `app_control` says
  // which route made it, and the lists that route could have changed re-fetch.
  // Settings rows are handled above, by key.
  useEffect(() => {
    const unlisten = api.onAppDataChanged(({ path }) => {
      const s = useApp.getState();
      if (path.startsWith("/api/zones") || path.startsWith("/api/zone-library")) void readList("zones", s.refreshZones);
      else if (path.startsWith("/api/providers")) void readList("providers", s.refreshProviders);
      else if (path.startsWith("/api/projects")) void readList("projects", s.refreshProjects);
      else if (path.startsWith("/api/tags")) void readList("tags", s.refreshTags);
      else if (path.startsWith("/api/skills")) void readList("skills", s.refreshSkills);
      else if (path.startsWith("/api/mcp")) void readList("mcp", s.refreshMcpServers);
      else if (path.startsWith("/api/runs") && !path.endsWith("/render")) s.refreshSavedRuns().catch(() => {});
      // A chat route can move a chat between projects or retag it, so the chat
      // list and its tag links both have to come back.
      // A generated title arrives as `chat-title-updated`, which puts it in the list without reading it.
      else if (path.startsWith("/api/chats") && !path.endsWith("/generate-title")) {
        void refreshChatsSoon();
        tagsSoon();
        // Zones that answer side by side added, removed or promoted to primary; models bring zones of their own.
        const zones = /^\/api\/chats\/([^/]+)\/(perspectives|zone|models)$/.exec(path);
        if (zones) void s.loadChatZones(zones[1]);
        if (zones?.[2] === "models") void s.refreshZones();
        // An answer edited, or messages taken out; tags put on or off the chat that is open. Only where they are held.
        const of = /^\/api\/chats\/([^/]+)\/(messages\/|participant-messages|tags)/.exec(path);
        if (of?.[2] === "tags") { if (s.tagsByChat[of[1]]) void s.loadChatTags(of[1]).catch(() => {}); }
        else if (of && s.messagesByChat[of[1]] && !s.streamingByChat[of[1]]) void s.loadMessages(of[1]).catch(() => {});
        const rewound = /^\/api\/chats\/([^/]+)\/(restore-to|rewind)/.exec(path);
        if (rewound) void s.loadCheckpoints(rewound[1]).catch(() => {});
      }
      // A turn's files put back: the route names the checkpoint, not its chat.
      else if (path.startsWith("/api/checkpoints/")) Object.keys(s.checkpointsByChat).forEach((id) => void s.loadCheckpoints(id).catch(() => {}));
      // A plan approved, changed or declined elsewhere: the route names the plan, not its chat.
      else if (path.startsWith("/api/plans/")) {
        void refreshChatsSoon(); // approving leaves plan mode
        Object.keys(s.messagesByChat).forEach((id) => { void s.loadPendingPlan(id); void s.loadPlanTree(id); });
      }
      // The stream fell behind and dropped some: whatever they were about is read again.
      else if (path === "/api/events") void s.resyncAfterReconnect();
      // A settings import writes every kind at once.
      else if (path === "/api/settings/import") { s.refreshZones(); s.refreshProviders(); s.refreshSkills(); s.refreshSavedRuns().catch(() => {}); s.refreshMcpServers().catch(() => {}); }
    });
    return () => { unlisten.then((fn) => fn()); };
  }, []);
}
