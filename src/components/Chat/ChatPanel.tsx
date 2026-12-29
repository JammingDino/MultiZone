import { memo, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { ArchivedLine } from "@/components/common/ArchivedLine";
import { bringBack } from "@/lib/archiveActions";
import { goneChats } from "@/lib/archive";
import { holdDeleted } from "@/lib/deletedChats";
import { focusBack } from "@/lib/keyboard";
import { serverOfTool, withMcpToolRule } from "@/lib/mcpToolRule";
import { closeFind, openFind } from "@/lib/chatFind";
import { useRevealBrowser } from "@/components/Workspace/BrowserPanel";
import { batchUpdates } from "@/lib/batchStore";
import { usePoll } from "@/lib/usePoll";
import { streamDrain } from "@/lib/streamDrain";
import { Upload, ShieldAlert, Eye } from "lucide-react";
import { APPROVAL_ATTR, chatsInBar, onChatsInBar } from "@/lib/approvalHere";
import { useDeadline, useJustShown, waitText } from "@/lib/approvalClock";
import { isRead, openMessages, readList, refreshChatsSoon, useApp } from "@/store/app";
import { byId } from "@/lib/byId";
import type { PendingApproval } from "@/store/app";
import { useShallow } from "zustand/react/shallow";
import { forgetUnsaved } from "@/lib/boardUnsaved";
import { dropAhead } from "@/lib/boardAhead";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { notifyWaiting } from "@/lib/notify";
import { MessageThread } from "./MessageThread";
import { LockGate, refreshLockStatus, watchIdle } from "./LockGate";
import "@danfessler/trellis/style.css"; // here, before styles.css, so ours still win though the tiles load later
import { maximizeTab } from "@/lib/tilesBridge";
import { afterPaint } from "@/lib/afterPaint";
import { MobileTiles } from "./MobileTiles";
import { widthsAsked } from "@/lib/sideWidths";
import { chatOf, chatTab, closeTab, closeWhere, deskLayout, floatTab, focusGroup, isFileTab, isShowing, isStudyTab, keptOutputOf, navigate, parseLayout, planOf, boardOf, goalOf, revealSection, sectionOf, SIDEBAR_TAB } from "@/lib/tabLayout";
import { part } from "@/lib/part";
import { FromAnswer, PaneChat } from "@/lib/paneChat";
import { InputBar, type InputBarHandle } from "./InputBar";
import { PlanStrip } from "./PlanStrip";
import { ResearchStrip } from "./ResearchStrip";
import { CompeteStrip } from "./CompeteStrip";
import { FallbackNotice } from "./FallbackNotice";
import { ZoneSnapshotNotice } from "./ZoneSnapshotNotice";
import { ZonePicker } from "./ZonePicker";
import { WorkspaceToggle } from "@/components/Workspace/WorkspaceToggle";
import { ConversationIndicator } from "./ConversationIndicator";
import { ContextMeter } from "./ContextMeter";
import { DiffView } from "@/components/common/DiffView";
import {
  IntentVisual,
  editPathOf,
  pathRulePrefixes,
  rulePrefixes,
  shellCommandOf,
} from "@/components/Message/visuals/IntentVisual";
import { ToolChanged } from "./ToolChanged";
import { askedOf, askTitle, variablesOf } from "@/components/Message/visuals/families";
import { PlainWords } from "@/components/Message/visuals/PlainWords";
import { ScrollBox } from "@/components/Message/visuals/WholeText";
import { HomeScreen } from "./HomeScreen";
import { getZoneIcon } from "@/lib/zoneIcons";
import { AskUserCard } from "@/components/Message/StepBlock";
import { useToolName } from "@/lib/useToolName";
import { ShareButton, ShareDialogHost } from "@/components/Chat/ShareChat";
import { BoardOptionsHost, useBoardOptions } from "@/components/Sidebar/BoardOptions";
import { resolveBaseModel } from "@/lib/baseZone";
import { PRIMARY_ACTION } from "@/lib/chrome";
import type { FileDiff, Message } from "@/lib/types";
import { canReadDropPaths, splitDrop } from "@/lib/dropPaths";
import { grantAll, grantDroppedFolders, missedFoldersNotice } from "./GrantChip";
import { INLINE_LIMIT_BYTES, placeLarge, referenceNote } from "@/lib/largeDrop";
import { attachmentKind } from "@/lib/attachFiles";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { foldedPanels, phoneNow } from "@/lib/mobileLayout";
import { SectionBody } from "@/components/Workspace/WorkspacePanel";
import { windowOf } from "@/lib/windowOf";

/** Not loaded by a phone before it has drawn: main.tsx waits for it in a wide window. */
export const Tiles = part("The main view", () => import("./Tiles").then((m) => m.Tiles));
const SettingsModal = part("Settings", () => import("@/components/Settings/SettingsModal").then((m) => m.SettingsModal), () => useApp.getState().closeSettings(), () => useApp.getState().openSettings());
const BoardTab = part("The board", () => import("@/components/Board/BoardTab").then((m) => m.BoardTab));
const FileViewer = part("The file", () => import("@/components/Workspace/FileViewer").then((m) => m.FileViewer));
const GoalTab = part("The goal", () => import("@/components/Goals/GoalTab").then((m) => m.GoalTab));
const StudyTab = part("The study set", () => import("@/components/Study/StudyTab").then((m) => m.StudyTab));
const AutomationsTab = part("Automations", () => import("@/components/Settings/tabs/AutomationsTab").then((m) => m.AutomationsTab));
const EverythingView = part("Everything", () => import("@/components/Everything/EverythingView").then((m) => m.default));
const PlanTab = part("The plan", () => import("./PlanTab").then((m) => m.PlanTab));
const ProjectsPanel = part("Projects", () => import("@/components/Projects/ProjectsPanel").then((m) => m.ProjectsPanel), () => useApp.getState().closeProjectsPanel(), () => useApp.getState().openProjectsPanel());
const ReplayView = part("Replay", () => import("@/components/Chat/ReplayView").then((m) => m.ReplayView), () => useApp.getState().closeReplay(), (id) => useApp.getState().openReplay(id), () => useApp.getState().replayChatId);


// One empty list each, so a pane with nothing of the kind isn't handed a new one on every store change.
const NO_APPROVALS: PendingApproval[] = [];
const NO_MESSAGES: Message[] = [];

/** Draws nothing: on its own so that a change to the layout (every chat switch) does not draw the whole column again. */
function LayoutReport({ narrow }: { narrow: boolean }) {
  // The backend keeps the last layout for GET /api/layout (0.21.0), and which of
  // its panels are folded behind their toggles at phone width. Here, not in
  // Tiles: at phone width Tiles is not mounted.
  const tabLayout = useApp((s) => s.tabLayout);
  const sidebarOut = useApp((s) => s.sidebarOpen);
  const workspaceOut = useApp((s) => s.workspaceOpen);
  // An extra window (docs/MULTI_WINDOW.md) takes its layout from the backend
  // first, and reports nothing until then, so its empty start can't replace it.
  const [loaded, setLoaded] = useState(api.WINDOW === "main");
  useEffect(() => {
    if (loaded) return;
    void api.getLayout().then((r) => {
      const l = parseLayout(r.layout);
      if (l) useApp.getState().updateTabLayout(() => l);
    }).catch(() => {}).finally(() => setLoaded(true));
  }, [loaded]);
  useEffect(() => {
    if (!loaded) return;
    const folded = foldedPanels(tabLayout, narrow, { sidebarOpen: sidebarOut, workspaceOpen: workspaceOut });
    const t = window.setTimeout(() => void api.reportLayout(tabLayout, folded).catch(() => {}), 300);
    return () => window.clearTimeout(t);
  }, [tabLayout, narrow, sidebarOut, workspaceOut, loaded]);
  return null;
}

// Outside the component: the tiles draw every open tab again when either of these changes.
const renderBar = (tab: string) => {
  const id = chatOf(tab);
  return id ? <ChatBar chatId={id} /> : null;
};
const renderTab = (tab: string) => {
  const id = chatOf(tab);
  // A locked chat's pane is its unlock screen until it is opened (0.20).
  if (id) return <LockGate chatId={id}><ChatPane chatId={id} /></LockGate>;
  if (isStudyTab(tab)) return <StudyTab tab={tab} />;
  // A chat's plan is the chat's: behind the same unlock screen.
  if (planOf(tab)) return <LockGate chatId={planOf(tab)!}><PlanTab tab={tab} /></LockGate>;
  if (boardOf(tab)) return <BoardTab key={tab} boardId={boardOf(tab)!} />;
  if (goalOf(tab)) return <GoalTab key={tab} tab={tab} />;
  // So is the output kept for a chat (`tools/outputs.rs`).
  const keptFor = keptOutputOf(tab);
  if (keptFor) return <LockGate chatId={keptFor}><FileViewer key={tab} path={tab} /></LockGate>;
  if (isFileTab(tab) && tab) return <FileViewer key={tab} path={tab} />;
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <HomeScreen />
    </div>
  );
};

export function ChatPanel() {
  const narrow = useIsNarrow();
  const Columns = narrow ? MobileTiles : Tiles;
  const {
    settingsOpen,
    projectsPanelOpen,
    applyStreamEvent,
    setChatTitle,
    loadMessages,
    refreshTags,
    loadChatTags,
  } = useApp(
    useShallow((s) => ({
      settingsOpen: s.settingsOpen,
      projectsPanelOpen: s.projectsPanelOpen,
      applyStreamEvent: s.applyStreamEvent,
      setChatTitle: s.setChatTitle,
      loadMessages: s.loadMessages,
      refreshTags: s.refreshTags,
      loadChatTags: s.loadChatTags,
    })),
  );
  // Replay lives in the store because the sidebar's right-click menu can open
  // it for a chat that isn't the one on screen (#13).
  const replayChatId = useApp((s) => s.replayChatId);
  const closeReplay = useApp((s) => s.closeReplay);

  // Mirror the latest store actions in refs so the listener-setup effect below
  // can run exactly once (empty deps) without ever tearing down and
  // re-attaching the "stream" listener mid-session — a re-attach would open a
  // window between the old unlisten() and the new listen() resolving where any
  // in-flight token would be silently dropped.
  const actionsRef = useRef({
    applyStreamEvent, setChatTitle, refreshTags, loadChatTags, loadMessages,
  });
  actionsRef.current = {
    applyStreamEvent, setChatTitle, refreshTags, loadChatTags, loadMessages,
  };

  useEffect(() => {
    let cancelled = false;
    let unlistenStream: (() => void) | undefined;
    let unlistenTitle: (() => void) | undefined;
    let unlistenTags: (() => void) | undefined;
    let unlistenZone: (() => void) | undefined;
    let unlistenLimit: (() => void) | undefined;
    let unlistenChats: (() => void) | undefined;
    let unlistenTriggers: (() => void) | undefined;
    let unlistenFileSync: (() => void) | undefined;
    let unlistenShow: (() => void) | undefined;
    let unlistenCard: (() => void) | undefined;
    let unlistenBoards: (() => void) | undefined;
    let unlistenLayout: (() => void) | undefined;
    // Held and applied in bursts, by who is looking (lib/streamDrain), each burst with one notification per subscriber.
    const drain = streamDrain((batch) => batchUpdates(() => {
      for (const env of batch) actionsRef.current.applyStreamEvent(env.chatId, env.event, env.perspectiveZoneId);
    }));
    api.onStream(drain.push).then((u) => {
      if (cancelled) u();
      else unlistenStream = u;
    });
    api.onChatTitleUpdated(({ chatId, title }) => {
      actionsRef.current.setChatTitle(chatId, title);
      // The title is all that changed. Only a chat the list doesn't have yet needs the list read.
      if (!useApp.getState().chats.some((c) => c.id === chatId)) refreshChatsSoon();
    }).then((u) => {
      if (cancelled) u();
      else unlistenTitle = u;
    });
    api.onChatTagsUpdated(({ chatId }) => {
      // The model created/assigned a tag — refresh the global tag list and
      // this chat's tag chips so the strip updates live.
      actionsRef.current.refreshTags();
      actionsRef.current.loadChatTags(chatId);
    }).then((u) => {
      if (cancelled) u();
      else unlistenTags = u;
    });
    api.onChatZoneUpdated(() => {
      // The model switched the chat's primary zone mid-turn — re-pull chats so
      // the zone picker reflects the new zone live.
      refreshChatsSoon();
    }).then((u) => {
      if (cancelled) u();
      else unlistenZone = u;
    });
    void useApp.getState().loadLimitResumes();
    // A chat started or stopped waiting out a usage limit (0.23.0), or a turn's end settled its plan.
    api.onLimitResumeChanged(({ chatId }) => {
      void useApp.getState().refreshTurnState(chatId);
      void useApp.getState().loadPlanTree(chatId);
    }).then((u) => {
      if (cancelled) u();
      else unlistenLimit = u;
    });
    void useApp.getState().loadBoards().then((ok) => {
      // A board deleted while no window was open leaves its tab behind.
      const s = useApp.getState();
      if (ok) s.updateTabLayout((l) => closeWhere(l, (t) => !!boardOf(t) && !s.boards.some((b) => b.id === boardOf(t))));
    });
    api.onBoardsChanged(({ id, deleted }) => {
      dropAhead(id);
      void readList("boards", useApp.getState().loadBoards);
      if (!deleted) return;
      forgetUnsaved(id);
      useApp.getState().updateTabLayout((l) => closeTab(l, `board:${id}`));
    }).then((u) => {
      if (cancelled) u();
      else unlistenBoards = u;
    });
    void useApp.getState().refreshPlanUsage();
    refreshLockStatus();
    watchIdle();
    api.onChatsChanged(({ synced, deleted, undoSeconds }) => {
      if (deleted) holdDeleted(deleted, undoSeconds ?? 0);
      // A subchat was spawned (or the chat list otherwise changed) — refresh so
      // the sidebar shows it nested under its parent live.
      refreshChatsSoon();
      // Or a chat was locked over the API, which closes it here too.
      refreshLockStatus();
      // A sync brought what the other device wrote: the chats held here are read again, not one an answer is streaming into.
      if (synced) {
        const s = useApp.getState();
        void s.refreshTags().catch(() => {});
        for (const id of Object.keys(s.messagesByChat)) if (!s.streamingByChat[id]) void s.loadMessages(id).catch(() => {});
      }
    }).then((u) => {
      if (cancelled) u();
      else unlistenChats = u;
    });
    // An automation stopped at an approval step (docs/TRIGGERS.md): tell the
    // user, as a tool approval does. A paired phone hears this over /api/events.
    // Before a run has a chat, the notice is about the automation, and opens that.
    api.onTriggersChanged(({ id, approval }) => {
      const st = useApp.getState().appSettings;
      if (approval && st.notifyWhenWaiting) void notifyWaiting(approval.title, st.notifyPreview ? approval.message : "", st.notifyFlashTaskbar, approval.chatId ?? id);
    }).then((u) => {
      if (cancelled) u();
      else unlistenTriggers = u;
    });
    // POST /api/boards/:id/cards/open: the board may only now be coming to the front, so its tab picks this up when it is there.
    // One that never got there is let go of, or it would open by itself whenever that board is next looked at.
    api.onBoardCard((card) => {
      useBoardOptions.setState({ card });
      setTimeout(() => { if (useBoardOptions.getState().card === card) useBoardOptions.setState({ card: null }); }, 30_000);
    }).then((u) => {
      if (cancelled) u();
      else unlistenCard = u;
    });
    api.onShowTab(({ tab, show, fromChatId, source }) => {
      // Over the API, or a sub-agent the model wants watched (0.21.0). A
      // sub-agent opens beside only next to the chat that started it, if that
      // is on screen, and the user's own chat keeps the composer and the
      // workspace panel.
      const s = useApp.getState();
      if (show === "reopen") return void s.reopenTab();
      // Overlays, not tabs: the session replay, the projects panel, and Settings on a page.
      const [kind, arg] = [tab.split(":")[0], tab.slice(tab.indexOf(":") + 1)];
      const open = show !== "close" && show !== "leave";
      if (kind === "@replay") return open ? s.openReplay(arg) : s.closeReplay();
      // `@find:<chat id>[:words]`: the chat's find bar, on those words.
      if (kind === "@find") {
        if (!open) return closeFind();
        const [chat, ...words] = arg.split(":");
        return openFind(chat, words.length ? words.join(":") : undefined);
      }
      if (kind === "@projects") return open ? s.openProjectsPanel(tab.includes(":") ? arg : undefined) : s.closeProjectsPanel();
      if (kind === "@settings" && tab.includes(":")) {
        if (!open) return s.closeSettings();
        s.setSettingsTab(arg);
        return s.openSettings();
      }
      const keep = s.tabLayout.focused;
      if (show === "restore") return maximizeTab(tab, false);
      if (fromChatId && show === "beside" && !isShowing(s.tabLayout, chatTab(fromChatId))) return;
      const section = sectionOf(tab);
      // At phone width the panels are drawers: showing one of their tabs pulls the drawer out.
      if (open && phoneNow() && !fromChatId) {
        if (section) return s.focusWorkspace(section);
        if (tab === SIDEBAR_TAB) return s.setSidebarOpen(true);
      }
      s.updateTabLayout((l) => {
        const next =
          show === "close" || show === "leave" ? closeTab(l, tab)
          // POST /api/boards/:id/desk: the source with its board beside it.
          : source && boardOf(tab) ? deskLayout(l, source, tab)
          : show === "window" ? floatTab(l, tab)
          // A workspace tab goes back among the others, not into the chat's pane.
          : section && show !== "beside" ? revealSection(l, section)
          : navigate(l, tab, show === "beside" ? "right" : "tab");
        return fromChatId ? focusGroup(next, keep) : next;
      });
      // It is open in another window now, not closed: nothing to bring back here.
      if (show === "leave") useApp.setState((st) => ({ closedTabs: st.closedTabs.filter((c) => c.tabs.join() !== tab) }));
      if (show === "maximize") afterPaint(() => maximizeTab(tab, true));
    }).then((u) => {
      if (cancelled) u();
      else unlistenShow = u;
    });
    api.onLayoutSet((raw) => {
      const next = parseLayout(raw);
      if (next) useApp.getState().updateTabLayout((l) => ({ ...next, full: next.full ?? "", sides: phoneNow() ? next.sides ?? l.sides // it draws no side columns: a share of its width is nobody's
        : widthsAsked(next, l, window.innerWidth, useApp.getState().uiPx) }));
    }).then((u) => {
      if (cancelled) u();
      else unlistenLayout = u;
    });
    api.onChatFileSynced(({ chatId, notAllOfIt }) => {
      // An external edit to a mirrored `.md` was synced into the DB (0.7.2) —
      // refresh the sidebar (title) and reload this chat's messages.
      refreshChatsSoon();
      if (notAllOfIt) {
        const title = byId(useApp.getState().chats, chatId)?.title || "Untitled chat";
        reportError(`Not all of your edit to the file of “${title}” is in the chat`)("Only a new title and changed words go in, not a message added, removed or moved. When the chat goes on, your version is kept beside the file.");
      }
      if (useApp.getState().messagesByChat[chatId]) actionsRef.current.loadMessages(chatId); // one that isn't held is read when it is opened
    }).then((u) => {
      if (cancelled) u();
      else unlistenFileSync = u;
    });
    return () => {
      cancelled = true;
      // Apply anything still queued — the store outlives this component, and a
      // dropped batch would strand a chat mid-stream.
      drain.stop();
      unlistenStream?.();
      unlistenTitle?.();
      unlistenTags?.();
      unlistenZone?.();
      unlistenLimit?.();
      unlistenChats?.();
      unlistenTriggers?.();
      unlistenFileSync?.();
      unlistenShow?.();
      unlistenCard?.();
      unlistenBoards?.();
      unlistenLayout?.();
    };
    // Deliberately empty — see actionsRef comment above.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <main className="relative flex h-full min-w-0 flex-1 flex-col">
      <LayoutReport narrow={narrow} />
      {/* Chats, files, study sets and the new-chat screen, as tabs that tile the column
          (0.18.3) — as many as you like, side by side or stacked. On a phone,
          the same tabs one at a time (0.21). */}
      <Columns
        renderBar={renderBar}
        renderTab={renderTab}
      />
      {replayChatId && (
        <ReplayView chatId={replayChatId} onClose={closeReplay} />
      )}
      {settingsOpen && <SettingsModal />}
      {projectsPanelOpen && <ProjectsPanel />}
      <ShareDialogHost />
      <BoardOptionsHost />
    </main>
  );
}

/**
 * What the chat's own header held besides its name, at the end of its pane's
 * tab bar (0.21.0): the things read every message, one click away, without a
 * second row under the tabs. The rest is in the pane's ⋯ menu.
 */
const ChatBar = memo(function ChatBar({ chatId }: { chatId: string }) {
  const chat = useApp((s) => byId(s.chats, chatId));
  const routing = useApp((s) => s.routingByChat[chatId] ?? null);
  const noZones = useApp((s) => s.zones.length === 0);
  // A phone has no workspace pane to reach for, only the drawer.
  const narrow = useIsNarrow();
  if (!chat) return null;
  return (
    <>
      <ConversationIndicator chatId={chatId} />
      <ContextMeter chatId={chatId} />
      <ShareButton chatId={chatId} />
      <ZonePicker
        chatId={chatId}
        currentZoneId={chat.zoneId}
        smartRouting={chat.smartRouting ?? false}
        routingState={routing}
      />
      {chat.smartRouting && noZones && (
        <span className="text-xs text-[var(--color-text-muted)]" title="Add a zone, so there is one to pick">
          No zones
        </span>
      )}
      {narrow && <WorkspaceToggle />}
    </>
  );
});

/** The real chat, inside a card on a board (The Grid, step 2): the same pane a tab shows, behind the same lock. */
export function ChatInCard({ chatId }: { chatId: string }) {
  return <FromAnswer.Provider value><LockGate chatId={chatId}><ChatPane chatId={chatId} inCard /></LockGate></FromAnswer.Provider>;
}

/**
 * A tab of the app, inside a window card on a board (The Grid, step 7): what its pane shows. A workspace section shows chat
 * `chat`'s (its terminals, browser, files…), behind that chat's lock, as a chat's plan is; the Automations list stands alone.
 */
export function WindowInCard({ tab, chat }: { tab: string; chat: string }) {
  const w = windowOf(tab);
  if (!w) return null;
  if (w.section) return chat ? <LockGate chatId={chat}><div className="flex min-h-0 flex-1 flex-col bg-[var(--color-panel)]"><SectionBody chatId={chat} section={w.section as Parameters<typeof SectionBody>[0]["section"]} /></div></LockGate> : null;
  if (w.kind === "automations") return <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-3 text-sm"><AutomationsTab /></div>;
  if (w.kind === "everything") return <EverythingView />;
  return renderTab(tab);
}

/**
 * One chat, as a tab in the main column's tiles (0.18.3): its
 * transcript, and whatever is waiting on the user — approvals, a question, the
 * composer. Everything here is about `chatId`, not "the active chat", so two
 * of these side by side each run their own conversation.
 */
function ChatPane({ chatId, inCard = false }: { chatId: string; inCard?: boolean }) {
  const { zones, loadChatTags, loadChatZones } = useApp(
    useShallow((s) => ({
      zones: s.zones,
      loadChatTags: s.loadChatTags,
      loadChatZones: s.loadChatZones,
    })),
  );
  useRevealBrowser(chatId);
  const providers = useApp((s) => s.providers);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);

  const setActiveChat = useApp((s) => s.setActiveChat);
  const stageImport = useApp((s) => s.stageImport);
  const pendingApprovals = useApp((s) => s.pendingApprovalByChat[chatId]) ?? NO_APPROVALS;

  const activeChat = useApp((s) => byId(s.chats, chatId)) ?? null;

  // A pane restored from last session, or opened beside another, may show a
  // chat nothing has loaded yet — `setActiveChat` only loads the one it opens.
  const tagsLoaded = useApp((s) => !!s.tagsByChat[chatId]);
  useEffect(() => {
    if (!isRead(chatId)) void openMessages(chatId);
    // Refused for a locked chat drawn before the chat list says it is locked; unlocking draws this anew.
    if (!tagsLoaded) loadChatTags(chatId).catch(() => {});
    loadChatZones(chatId).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId]);
  const zoneOf = useZoneById();
  const activeZone = activeChat ? zoneOf(activeChat.zoneId) ?? null : null;

  // A subchat is a conversation another zone started. It used to be read-only
  // on the theory that it belongs to its owner, but that made the sub-agent's
  // work a dead end: the interesting finding is often *in* the subchat, and the
  // only way to follow it up was to go back to the leader and ask it to relay.
  // It is an ordinary chat bound to the answering zone, so it now takes messages
  // like any other — the banner names who else is driving it.
  const isSubchat = !!activeChat?.initiatedByZoneId;
  const subchatZone =
    isSubchat && activeChat
      ? zoneOf(activeChat.initiatedByZoneId) ?? null
      : null;

  // Approvals waiting in a chat the user is *not* looking at — almost always a
  // background sub-agent (0.9.10 let a leader fan out to a whole panel at once).
  // The store already holds them: the stream listener routes every event by its
  // own chat id, so a subchat's approval lands correctly whether or not it is on
  // screen. Nothing surfaced it, though, so the request sat until the ~5-minute
  // approval timeout auto-denied it and the sub-agent stalled with no visible
  // cause. Surfacing it here — in the leader's chat, where the user is actually
  // sitting while the panel works — is what closes that loop.
  //
  // Read only in the active pane, and only while something waits: every pane following the whole chat list, layout and
  // approvals redrew every open tab on each change to any of them.
  const waiting = useApp((s) => s.activeChatId === chatId && Object.values(s.pendingApprovalByChat).some((l) => l?.length));
  const pendingApprovalByChat = useApp((s) => (waiting ? s.pendingApprovalByChat : null));
  const tabLayout = useApp((s) => (waiting ? s.tabLayout : null));
  const chats = useApp((s) => (waiting ? s.chats : null));
  const inBar = useSyncExternalStore(onChatsInBar, chatsInBar);
  const elsewhereApprovals = useMemo(() => {
    const out: { chatId: string; title: string; count: number; sub: boolean }[] = [];
    if (!pendingApprovalByChat || !tabLayout || !chats) return out;
    for (const [cid, list] of Object.entries(pendingApprovalByChat)) {
      // Not one that is on screen already, in this pane or another.
      // Nor one the bar at the top of the window already says.
      if (!list?.length || inBar.includes(cid) || isShowing(tabLayout, chatTab(cid))) continue;
      const chat = byId(chats, cid);
      if (!chat) continue;
      out.push({ chatId: cid, title: chat.title || "Untitled chat", count: list.length, sub: !!chat.parentChatId });
    }
    return out;
  }, [pendingApprovalByChat, tabLayout, chats, inBar]);

  // A chat with no zone (Quick) or smart routing enabled runs the base zone, or
  // the first provider's default model. Zone chats need their zone configured.
  const quickAvailable = !!resolveBaseModel(providers, zones, baseZoneId);
  const isSmartChat = !!activeChat?.smartRouting;
  const isSimpleChat = !!activeChat && activeChat.zoneId == null && !isSmartChat;
  const inputDisabled = isSmartChat || isSimpleChat ? !quickAvailable : !activeZone;
  const messages = useApp((s) => s.messagesByChat[chatId]) ?? NO_MESSAGES;

  // A turn paused on `ask_user` (the question arrives as a stream event, or is read back here
  // for a window or phone that joined after it was asked).
  const liveQuestion = useApp((s) => (chatId ? s.questionsByChat[chatId]?.[0] : undefined)) ?? null;
  const turnLive = useApp((s) => (chatId ? Boolean(s.streamingByChat[chatId]) : false));
  const readQuestions = useCallback(() => {
    if (chatId) void api.pendingQuestions(chatId).then((list) => {
        const cur = useApp.getState().questionsByChat;
        if ((cur[chatId]?.map((q) => q.id).join() ?? "") !== list.map((q) => q.id).join())
          useApp.setState({ questionsByChat: { ...cur, [chatId]: list } });
      }).catch(() => {});
  }, [chatId]);
  useEffect(() => { if (turnLive) readQuestions(); }, [turnLive, readQuestions]);
  // One answered elsewhere says nothing here; with none waiting this only covers an event that was missed.
  usePoll(readQuestions, liveQuestion ? 3000 : 15_000, turnLive);

  // Detect a pending ask_user that hasn't been answered yet.
  // Walk the tail of the message list: if the most recent non-user messages
  // include a tool result with rendered === "ask_user" before hitting a user
  // message, the question is still waiting.
  const pendingAskUser = useMemo(() => {
    if (!chatId) return null;
    // Only the primary conversation surfaces an ask_user widget; perspective
    // tool messages (zone_id set) are ignored so they don't trip the scan.
    const msgs = messages.filter((m) => !m.zoneId);
    for (let i = msgs.length - 1; i >= 0; i--) {
      const m = msgs[i];
      if (m.role === "user") return null;
      if (m.role === "tool") {
        try {
          const parts = JSON.parse(m.content) as Array<{ type: string; text?: string }>;
          const textPart = parts.find((p) => p.type === "text");
          if (!textPart?.text) continue;
          const parsed = JSON.parse(textPart.text);
          if (parsed?.rendered === "ask_user" && parsed?.status === "waiting_for_user") {
            return { chatId: chatId, parsed };
          }
        } catch {}
      }
    }
    return null;
  }, [chatId, messages]);

  // The plain composer floats over the bottom of the thread (0.18.1): the
  // transcript runs to the window's edge and shows either side of the box,
  // instead of stopping at a line above it. The thread is padded by the
  // composer's measured height so its last message can still scroll clear.
  // Anything else in that slot — an approval, a question, a banner — keeps
  // the old stacked layout, where nothing sits on top of it. So does a card on
  // a board: it is too low for words to go behind the box and be read again above it.
  // The bar reads its list a moment after a call asks, and lets go of an answered one a moment before: no flash of this between.
  const [barHadTime, setBarHadTime] = useState(false);
  const anyElsewhere = elsewhereApprovals.length > 0;
  useEffect(() => {
    if (!anyElsewhere) return setBarHadTime(false);
    const t = setTimeout(() => setBarHadTime(true), 1500);
    return () => clearTimeout(t);
  }, [anyElsewhere]);
  const showElsewhere = anyElsewhere && barHadTime;
  const floatComposer =
    !inCard && !showElsewhere && pendingApprovals.length === 0 && !pendingAskUser && !liveQuestion;
  const cardIn = useRef<string | null>(null);
  cardIn.current = pendingApprovals.length > 0 || pendingAskUser || liveQuestion ? chatId : null;
  const [composerEl, setComposerEl] = useState<HTMLDivElement | null>(null);
  const [composerHeight, setComposerHeight] = useState(0);
  useEffect(() => {
    if (!composerEl || !floatComposer) {
      setComposerHeight(0);
      return;
    }
    const apply = () => setComposerHeight(composerEl.offsetHeight);
    apply();
    const obs = new ResizeObserver(apply);
    obs.observe(composerEl);
    return () => obs.disconnect();
  }, [composerEl, floatComposer]);

  // The plan waiting on the user in this chat (0.12.0). Read from the store
  // rather than scanned out of the transcript like `ask_user` above: a plan
  // outlives the turn that filed it — close the chat, come back tomorrow, it is
  // still the thing standing between you and the work happening.
  const pendingPlan = useApp((s) => (chatId ? s.pendingPlanByChat[chatId] : null));
  const loadPendingPlan = useApp((s) => s.loadPendingPlan);

  useEffect(() => {
    if (chatId) void loadPendingPlan(chatId);
  }, [chatId, loadPendingPlan]);

  // A turn that files a plan ends on that tool result, so the arrival of one in
  // the transcript is the signal to go and fetch the row it wrote.
  const planFiledMarker = useMemo(() => {
    if (!chatId) return null;
    const msgs = messages.filter((m) => !m.zoneId);
    for (let i = msgs.length - 1; i >= 0; i--) {
      const m = msgs[i];
      if (m.role === "user") return null;
      if (m.role !== "tool") continue;
      try {
        const parts = JSON.parse(m.content) as Array<{ type: string; text?: string }>;
        const text = parts.find((p) => p.type === "text")?.text;
        if (!text) continue;
        const parsed = JSON.parse(text);
        if (parsed?.rendered === "plan_proposal" && parsed?.planId) return String(parsed.planId);
      } catch {}
    }
    return null;
  }, [chatId, messages]);

  useEffect(() => {
    if (chatId && planFiledMarker && pendingPlan?.id !== planFiledMarker) {
      void loadPendingPlan(chatId);
    }
  }, [chatId, planFiledMarker, pendingPlan?.id, loadPendingPlan]);

  // A reply to a waiting plan may have approved it (0.22.1: "looks good, go
  // ahead" — decided by the backend as the message is saved). Re-read the
  // plan, its tree and the chat's plan mode once the reply lands.
  const lastUserId = useMemo(() => {
    if (!chatId) return null;
    const msgs = messages;
    for (let i = msgs.length - 1; i >= 0; i--) if (msgs[i].role === "user") return msgs[i].id;
    return null;
  }, [chatId, messages]);
  const refreshChats = useApp((s) => s.refreshChats);
  const hadPendingPlan = useRef(false);
  hadPendingPlan.current = !!pendingPlan;
  useEffect(() => {
    if (!chatId || !lastUserId || !hadPendingPlan.current) return;
    void loadPendingPlan(chatId);
    void loadPlanTree(chatId);
    void refreshChats();
  }, [chatId, lastUserId]); // eslint-disable-line react-hooks/exhaustive-deps

  // Live task state (0.12.1). The plan tree is reloaded when the transcript
  // grows a tool result, which is exactly when a step can have changed status —
  // cheaper and more truthful than polling, since `update_plan` writing the row
  // is the only thing that moves it.
  const loadPlanTree = useApp((s) => s.loadPlanTree);
  const isStreaming = useApp(
    (s) =>
      !!chatId &&
      (Boolean(s.streamingByChat[chatId]) ||
        Object.keys(s.perspectiveStreamsByChat[chatId] ?? {}).length > 0),
  );
  const toolResultCount = useMemo(() => {
    if (!chatId) return 0;
    return messages.filter((m) => m.role === "tool").length;
  }, [chatId, messages]);

  useEffect(() => {
    if (chatId) void loadPlanTree(chatId);
  }, [chatId, toolResultCount, loadPlanTree]);

  const inputRef = useRef<InputBarHandle | null>(null);
  // Files dropped while an approval or a question has the box's place wait for the box: they used to vanish.
  const lateRef = useRef<{ chatId: string; give: (box: InputBarHandle) => void }[]>([]);
  const setInput = useCallback((box: InputBarHandle | null) => {
    inputRef.current = box;
    if (box) lateRef.current.splice(0).forEach((l) => l.chatId === chatId && l.give(box));
  }, [chatId]);
  const toBox = (give: (box: InputBarHandle) => void) =>
    inputRef.current ? give(inputRef.current) : void lateRef.current.push({ chatId, give });
  const dragDepth = useRef(0);
  const [isDragOver, setIsDragOver] = useState(false);

  // Rendered inside whichever composer-row is showing (input, approval, or
  // ask-user) rather than as a strip of its own above them — see SubchatBanner.
  // Out of the lists by itself, by its project or by the chat it hangs under.
  const archived = useApp((s) => !!chatId && goneChats(s.chats, s.projects).has(chatId));
  const subchatNotice = archived || isSubchat ? (
    <>
      {archived && <ArchivedLine onBack={() => void bringBack(chatId!).catch(reportError("Couldn't bring it back"))} />}
      {isSubchat && <SubchatBanner zone={subchatZone} />}
    </>
  ) : null;

  function hasFiles(e: React.DragEvent) {
    return Array.from(e.dataTransfer?.types ?? []).includes("Files");
  }

  function onDragEnter(e: React.DragEvent) {
    if (!activeChat || !hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current += 1;
    setIsDragOver(true);
  }
  function onDragOver(e: React.DragEvent) {
    if (!activeChat || !hasFiles(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  }
  function onDragLeave(e: React.DragEvent) {
    if (!activeChat || !hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setIsDragOver(false);
  }
  function onDrop(e: React.DragEvent) {
    if (!activeChat || !hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = 0;
    setIsDragOver(false);
    // Copy out of the event before awaiting — `dataTransfer` is cleared once
    // the handler returns. Folders are split off here (0.19.3): they carry no
    // content to attach, only a location to grant.
    const { files: all, paths } = splitDrop(e.dataTransfer);
    const chatId = activeChat.id;
    const projectId = activeChat.projectId ?? null;
    // Large text waits for the paths: with one, it goes by reference.
    const big = all.filter((f) => f.size > INLINE_LIMIT_BYTES && attachmentKind(f) === "text" && !isSettingsFileName(f.name));
    const files = all.filter((f) => !big.includes(f));
    void paths.then(async (drop) => {
      if (big.length > 0) {
        const { referenced, inline } = await placeLarge(big, drop.paths, async (p) => (await grantAll(chatId, [p], "drop")).length > 0);
        for (const { file, path } of referenced) {
          toBox((box) => void box.addFiles([new File([referenceNote(path, file.size)], file.name, { type: "text/plain" })]));
        }
        if (inline.length > 0) toBox((box) => void box.addFiles(inline));
      }
      const folders = drop.paths.filter((p) => p.isDir).map((p) => p.path);
      if (folders.length === 0 && drop.folderCount === 0) return;
      const out = await grantDroppedFolders(chatId, projectId, folders);
      toBox((box) => box.showDropOutcome(missedFoldersNotice(drop) ?? out.notice, out.moveOffers));
    });
    if (files.length === 0) return;
    // A dropped settings export is an import, not an attachment.
    void claimSettingsDrop(files, stageImport).then((claimed) => {
      if (!claimed) toBox((box) => void box.addFiles(files));
    });
  }


  if (!activeChat) return null;

  return (
    <PaneChat.Provider value={chatId}>
    <div
      /* `min-w-0` is what keeps a narrow pane usable (0.17.9). A flex item
         defaults to min-width:auto — its content's width — so a run of
         controls that cannot shrink used to make the whole panel wider than
         the window. Zero lets the pane be its tile's width. */
      className="relative flex min-h-0 min-w-0 flex-1 flex-col"
      onDragEnter={onDragEnter}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      {/* No header of its own (0.21.0): the tab names the chat, and what
          the header held besides sits in the tab bar — see ChatBar. */}
      {/* Keyed by chat id so switching chats remounts the thread instead of
          reusing the previous chat's component instances. Turns and text
          blocks inside are keyed by index (a turn has no stable id until it
          persists), so without this a reused instance could carry the old
          chat's view state — collapsed rails, edit drafts, scroll position,
          and (before the `useThrottledStreaming` fix) the old answer text. */}
      <FallbackNotice zoneId={activeChat.zoneId} />
      <ZoneSnapshotNotice chatId={activeChat.id} zoneId={activeChat.zoneId} />
      <MessageThread key={activeChat.id} chatId={activeChat.id} bottomInset={composerHeight} inCard={inCard} />
      {showElsewhere && (
        <div className="border-t border-amber-500/40 bg-amber-500/10 px-4 py-2">
          <div className="mx-auto flex max-w-3xl flex-col gap-1.5">
            {elsewhereApprovals.map((e) => (
              <div key={e.chatId} className="flex items-center gap-2 text-xs">
                <ShieldAlert size={14} className="shrink-0 text-amber-500" />
                <span className="text-[var(--color-text)]">
                  {e.count === 1
                    ? e.sub ? "A sub-agent is waiting for approval in" : "An approval is waiting in"
                    : `${e.count} approvals are waiting in`}{" "}
                  <span className="font-medium">{e.title}</span>
                </span>
                <button
                  onClick={() => void setActiveChat(e.chatId)}
                  className="mz-hit ml-auto shrink-0 rounded border border-amber-500/50 px-2 py-0.5 font-medium text-amber-600 transition-colors hover:bg-amber-500/20 dark:text-amber-400"
                >
                  Review
                </button>
              </div>
            ))}
          </div>
        </div>
      )}
      {/* The plan, task list, terminals and review queue that used to
          stack here live in the workspace panel on the right (0.17.9);
          only what blocks the turn — approvals, ask_user — stays with
          the composer. */}
      {pendingApprovals.length > 0 ? (
        // In a low pane, or a card on a board, it scrolls: its buttons stay at the foot.
        <div className="min-h-0 shrink overflow-y-auto border-t border-[var(--color-border)] bg-[var(--color-bg)] px-4 py-3 narrow:px-2 narrow:py-2">
          <div className="mx-auto flex max-w-3xl flex-col gap-2">
            {subchatNotice}
            <ChatApprovals chatId={chatId} inChat />
          </div>
        </div>
      ) : liveQuestion ? (
        <div className="min-h-0 shrink overflow-y-auto border-t border-[var(--color-border)] bg-[var(--color-bg)] px-4 py-3" data-testid="live-question">
          <div className="mx-auto max-w-3xl">
            {subchatNotice}
            <AskUserCard key={liveQuestion.id} chatId={liveQuestion.chatId} questionId={liveQuestion.id} questions={liveQuestion.questions} />
          </div>
        </div>
      ) : pendingAskUser ? (
        <div className="min-h-0 shrink overflow-y-auto border-t border-[var(--color-border)] bg-[var(--color-bg)] px-4 py-3">
          <div className="mx-auto max-w-3xl">
            {subchatNotice}
            <AskUserCard
              chatId={pendingAskUser.chatId}
              questions={
                pendingAskUser.parsed.mode === "multi" &&
                Array.isArray(pendingAskUser.parsed.questions)
                  ? pendingAskUser.parsed.questions
                  : [
                      {
                        question: pendingAskUser.parsed.question ?? "",
                        options: Array.isArray(pendingAskUser.parsed.options)
                          ? pendingAskUser.parsed.options
                          : [],
                        allow_free_text: pendingAskUser.parsed.allow_free_text !== false,
                      },
                    ]
              }
            />
          </div>
        </div>
      ) : (
        <div
          ref={setComposerEl}
          className={floatComposer ? "absolute inset-x-0 bottom-0 z-10" : "shrink-0"}
        >
          <InputBar
            key={activeChat.id}
            chatId={activeChat.id}
            disabled={inputDisabled}
            cardIn={cardIn}
            ref={setInput}
            notice={
              <>
                {subchatNotice}
                <PlanStrip chatId={activeChat.id} />
                <ResearchStrip chatId={activeChat.id} />
                <CompeteStrip chatId={activeChat.id} />
              </>
            }
          />
        </div>
      )}
      {isDragOver && activeChat && (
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
    </div>
    </PaneChat.Provider>
  );
}


import type { Zone } from "@/lib/types";
import { claimSettingsDrop, isSettingsFileName } from "@/lib/importSettings";
import { laneZone } from "@/lib/grouping";
import { useZoneById } from "@/lib/zoneById";

/**
 * Notice above the composer in a subchat, naming the zone that started it.
 *
 * You can type here, but you are not the only one who can: the owning zone may
 * send to this same conversation in the middle of its own turn. Saying so is
 * the point of the banner — a reply that arrives out of nowhere is confusing in
 * a way that a reply you were told to expect is not.
 *
 * It renders as a pill centred over the composer's own column, the same shape as
 * the override / OCR-fallback notices. It used to be a full-width strip of its
 * own, which put a second horizontal rule a few pixels above the composer's and
 * left the text hanging off the left edge of the input box it belonged to.
 */
function SubchatBanner({ zone }: { zone: Zone | null }) {
  const Icon = zone ? getZoneIcon(zone.icon) : Eye;
  const color = zone?.accentColor ?? "var(--color-accent)";
  return (
    <div className="mx-auto mb-2 flex w-fit max-w-full items-center gap-2 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] py-1 pl-1 pr-3 text-2xs leading-relaxed text-[var(--color-text-muted)]">
      <span
        className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full"
        style={{ background: color }}
      >
        <Icon size={9} color="white" />
      </span>
      {zone ? (
        <span className="truncate">
          Sub-agent conversation ·{" "}
          <span className="font-medium text-[var(--color-text)]">{zone.name}</span> can also send
          here — you can reply directly.
        </span>
      ) : (
        <span className="truncate">Sub-agent conversation — you can reply here directly.</span>
      )}
    </div>
  );
}

const unanswered = reportError("Couldn't answer that"); // the card comes back by itself (ApprovalQueue)

/** A chat's tool approvals, each with the chat's own buttons: in the chat, and on its review card on a board (The Grid, step 5). */
export function ChatApprovals({ chatId, inChat = false }: { chatId: string; inChat?: boolean }) {
  const zoneOf = useZoneById(), respondApproval = useApp((s) => s.respondApproval);
  const pendingApprovals = useApp((s) => s.pendingApprovalByChat[chatId]) ?? NO_APPROVALS;
  return (
    <>
      {pendingApprovals.map((pa) => (
        <ToolApprovalBanner
          // The request too: one after another, the next card kept the last one's unticked changes and chosen rule.
          key={`${pa.zoneId ?? ""} ${pa.requestedAt}`}
          // In the chat's own pane the top bar can tell this card is on the page and leave the question to it.
          approvalKey={inChat ? (pa.zoneId ? `${chatId}::${pa.zoneId}` : chatId) : undefined}
          clockKey={pa.zoneId ? `${chatId}::${pa.zoneId}` : chatId}
          toolName={pa.name}
          toolArguments={pa.arguments}
          diff={pa.diff}
          zoneName={pa.zoneId ? zoneOf(laneZone(pa.zoneId!))?.name ?? "Zone" : null}
          onApprove={(hunks) => respondApproval(chatId, pa.zoneId, true, hunks, pa.requestedAt).catch(unanswered)}
          onDeny={() => respondApproval(chatId, pa.zoneId, false, undefined, pa.requestedAt).catch(unanswered)}
        />
      ))}
    </>
  );
}

/** The card's subtitle: how long is left (it denies itself at zero), or that it waits for you. Ticks on its own, so the pane does not redraw. */
function ApprovalWait({ clockKey, zoneName }: { clockKey: string; zoneName: string | null }) {
  const deadline = useDeadline(clockKey);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (typeof deadline === "number") setNow(Date.now());
  }, [deadline]);
  usePoll(() => setNow(Date.now()), 1000, typeof deadline === "number");
  const wait = waitText(deadline, now);
  if (zoneName) return <>{wait && typeof deadline === "number" ? `${zoneName} is waiting for your answer · ${wait}` : `${zoneName} is waiting for your answer.`}</>;
  return <>{wait}</>;
}

/**
 * The approval prompt. For a file write it leads with the diff (0.10.2): the
 * question "may I write this" is unanswerable when what you are shown is a wall
 * of proposed content, and every reviewer in the world already reads changes as
 * added and removed lines. Hunks are individually takeable — the call still
 * runs, against exactly the content that was agreed to.
 */
function ToolApprovalBanner({
  approvalKey,
  clockKey,
  toolName,
  toolArguments,
  diff,
  zoneName,
  onApprove: approve,
  onDeny: deny,
}: {
  approvalKey?: string;
  clockKey: string;
  toolName: string;
  toolArguments: string;
  diff: FileDiff | null;
  /** Perspective zone the approval belongs to, or null for the primary turn. */
  zoneName: string | null;
  /** `hunks` narrows the approval to a subset; omitted means the whole change. */
  onApprove: (hunks?: number[]) => void;
  onDeny: () => void;
}) {
  const justShown = useJustShown(clockKey);
  const onApprove = (hunks?: number[]) => { if (!justShown()) approve(hunks); };
  const onDeny = () => { if (!justShown()) deny(); };
  const [showArgs, setShowArgs] = useState(false);
  const shownTool = useToolName(toolName);
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  // Everything is taken by default: the prompt asks whether to run the model's
  // call, and starting with hunks deselected would quietly make "Approve" mean
  // something the user never chose.
  const [taken, setTaken] = useState<Set<number>>(
    () => new Set((diff?.hunks ?? []).map((h) => h.index)),
  );

  // The card takes the composer's place, and the focus that was in it: someone using keys is put on
  // the card (never on Approve, where the Enter that sent the message would answer it).
  useEffect(() => { if (approvalKey) focusBack(`[${APPROVAL_ATTR}="${approvalKey}"]`); }, [approvalKey]);

  let argsDisplay = toolArguments;
  let parsedArgs: any = null;
  try {
    parsedArgs = JSON.parse(toolArguments);
    argsDisplay = JSON.stringify(parsedArgs, null, 2);
  } catch { /* leave as-is */ }

  const asked = askedOf(toolName, toolArguments);
  const question = `${askTitle(toolName, toolArguments, useApp.getState().mcpServers)}?`;
  const hunkCount = diff?.hunks.length ?? 0;
  const partial = hunkCount > 0 && taken.size < hunkCount;

  // Shell calls can be answered *permanently* from here (0.14.3), and edits by
  // where they land (0.14.5). Walking to Settings to write a rule you have just
  // been asked about, while a turn sits blocked waiting for you, is a trip
  // nobody makes — so the rule gets written where the question is asked.
  const command = shellCommandOf(toolName, parsedArgs);
  const editPath = command ? null : editPathOf(toolName, parsedArgs);
  const setVars = command ? variablesOf(command, parsedArgs?.env).ask : [];
  const prefixes = command
    ? rulePrefixes(command)
    : editPath
      ? pathRulePrefixes(editPath)
      : [];
  const [rulePrefix, setRulePrefix] = useState<string | null>(null);
  // A command list is broadest-last and a path list narrowest-first, and both
  // pre-select the *narrower* end: the default has to be the rule someone would
  // have written without thinking about it, not the largest one on offer.
  const chosenPrefix = rulePrefix ?? (command ? prefixes[prefixes.length - 1] : prefixes[0]) ?? null;
  // `{project}` is how a rule is written, not words for a person.
  const ruleName = (p: string) => (p === "{project}" ? "the whole project folder" : `${p} …`);
  const [allowList, denyList] = editPath
    ? (["editAllow", "editDeny"] as const)
    : (["shellAllow", "shellDeny"] as const);

  // An MCP tool is answered for its whole server (R24), pinned to the server as it is now.
  const mcpServers = useApp((s) => s.mcpServers);
  const mcpServer = !chosenPrefix ? serverOfTool(toolName, mcpServers) : undefined;
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const mcpToolName = toolName.replace(/^mcp__[0-9a-f]{8}__/i, "");
  const toolChanged = mcpServer?.changedTools && mcpToolName in mcpServer.changedTools;
  function addServerRule(rule: "allow" | "deny") {
    if (!mcpServer || justShown()) return;
    void setAppSettings((s) => ({ approvals: withMcpToolRule(s.approvals, mcpServer, rule) }));
    // It agrees to what this tool says now, as shown here; another that changed still asks.
    if (rule === "allow" && toolChanged) void api.keepMcpTools(mcpServer.id, mcpServer.toolsFingerprint, mcpToolName).then(refreshMcpServers).catch(reportError("Couldn't save that; the tool will ask again"));
    if (rule === "allow") approve();
    else deny();
  }

  /** Add a prefix to the global allow or deny list, then answer this call. */
  function addRule(list: "shellAllow" | "shellDeny" | "editAllow" | "editDeny") {
    if (!chosenPrefix || justShown()) return;
    if (!appSettings.approvals[list].includes(chosenPrefix)) {
      void setAppSettings((s) => ({ approvals: { ...s.approvals, [list]: [...s.approvals[list], chosenPrefix] } }));
    }
    if (list === "shellAllow" || list === "editAllow") {
      approve(partial ? [...taken].sort((a, b) => a - b) : undefined);
    } else deny();
  }

  function toggle(index: number) {
    setTaken((s) => {
      const next = new Set(s);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  return (
    // On a phone (a landscape one is ~390px tall) the card is compact, so the
    // conversation it asks about stays in view above it.
    <div {...(approvalKey ? { [APPROVAL_ATTR]: approvalKey } : {})} role="group" aria-label={question} tabIndex={-1} className="rounded-xl border border-[var(--color-accent)]/40 bg-[var(--color-panel)] p-4 narrow:p-3">
          <div className="mb-3 flex items-center gap-3 narrow:mb-2">
            <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--color-accent)]/15 text-[var(--color-accent)]"><ShieldAlert size={18} /></span>
            <div className="min-w-0 flex-1 leading-snug">
              <div className="text-[0.9375rem] font-semibold [overflow-wrap:anywhere]">{question}</div>
              <div className="text-[0.8125rem] text-[var(--color-text-muted)]">
                <ApprovalWait clockKey={clockKey} zoneName={zoneName} />
              </div>
            </div>
          </div>
          {/* What the call will actually do, drawn the way the step card draws
              what it did (0.14.3). A diff, when the backend previewed one, is
              already the best possible answer to "what will this do"; anything
              else gets the intent visual. Raw JSON stays available, one click
              down, for the times the shaped view is not enough. */}
          {asked.said && (
            // The agent's browser is about to submit, sign in or pay (docs/BROWSER.md), or a tool to open a place with saved keys (docs/SANDBOX.md).
            <p className="mb-2 text-sm font-medium text-[var(--color-text)] [overflow-wrap:anywhere]" data-testid="browser-submit">
              {asked.said}
            </p>
          )}
          <ToolChanged tool={toolName} />
          {asked.extra && <p className="mb-2 text-xs text-[var(--color-text-muted)] [overflow-wrap:anywhere]">The agent also wrote: {asked.extra}</p>}
          <div className="mb-3">
          {/* Opened to all it sends, it is being read: it may take more of the page. */}
          <ScrollBox className="narrow:max-h-[34vh] narrow:has-[[aria-expanded=true]]:max-h-[45vh]">
            {hunkCount > 0 && diff ? (
              <>
                <DiffView
                  diff={diff}
                  selected={hunkCount > 1 ? taken : undefined}
                  onToggleHunk={hunkCount > 1 ? toggle : undefined}
                />
                {hunkCount > 1 && (
                  <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
                    Untick a change to leave it out. The rest is written as shown.
                  </p>
                )}
              </>
            ) : (
              <>
              {/* No changed lines to show (too big, binary, or an edit that will not match): the reason, then the call itself. */}
              {diff && <DiffView diff={diff} />}
              {asked.does && asked.sent ? <div className="text-sm"><PlainWords words={asked.does} sent={asked.sent} className="max-h-[max(18rem,45vh)] narrow:max-h-none" /></div>
              : <IntentVisual name={toolName} args={(({ submits: _said, "other fields": _other, "submits (from the agent)": _theirs, ...rest }) => rest)(parsedArgs ?? {})} />}
              </>
            )}
          </ScrollBox>
          </div>
          {showArgs && (
            <pre className="mb-3 overflow-x-auto rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2 text-2xs font-mono leading-relaxed text-[var(--color-text-muted)]">
              {argsDisplay}
            </pre>
          )}
          <div data-approval-answer className="sticky bottom-0 z-10 -my-1 flex items-center gap-2 bg-[var(--color-panel)] py-1">
            <button
              // A narrowed approval sends the selection; an untouched one sends
              // nothing, so the call runs exactly as the model wrote it.
              onClick={() => onApprove(partial ? [...taken].sort((a, b) => a - b) : undefined)}
              disabled={partial && taken.size === 0}
              className={`rounded-lg px-5 py-2 text-[0.8125rem] font-semibold coarse:min-h-11 ${PRIMARY_ACTION}`}
            >
              {partial ? `Apply ${taken.size} of ${hunkCount} hunks` : "Approve"}
            </button>
            <button
              onClick={onDeny}
              className="rounded-lg border border-[var(--color-border)] px-5 py-2 text-[0.8125rem] coarse:min-h-11 hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)]"
            >
              Deny
            </button>
            {!asked.does && <button
              onClick={() => setShowArgs((v) => !v)}
              className="ml-auto rounded-lg px-2 text-xs coarse:min-h-11 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
            >
              {showArgs ? "Hide" : "Show"} raw arguments
            </button>}
          </div>

          {/* Answer this one, or answer every command like it (0.14.3). The
              prefix is chosen rather than typed, and it is shown in full — a
              standing rule about every future command starting this way is not
              something to agree to by pressing a button labelled "always". */}
          {chosenPrefix && (
            <div className="mt-3 flex flex-wrap items-center gap-x-2 gap-y-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/50 px-3 py-2.5 text-xs">
              <span className="text-[var(--color-text-muted)]">Rule for</span>
              {prefixes.length > 1 ? (
                <select
                  value={chosenPrefix}
                  onChange={(e) => setRulePrefix(e.target.value)}
                  // Its widest option is the whole command, which ran past the card.
                  className="max-w-full rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 font-mono text-xs"
                >
                  {prefixes.map((p) => (
                    <option key={p} value={p}>
                      {ruleName(p)}
                    </option>
                  ))}
                </select>
              ) : (
                <code className="rounded bg-[var(--color-bg)] px-1.5 py-0.5">{ruleName(chosenPrefix)}</code>
              )}
              <span className="flex gap-2">
                <button
                  onClick={() => addRule(allowList)}
                  title={
                    editPath
                      ? `Edit anything inside "${chosenPrefix}" without asking, from now on`
                      : `Run anything starting with "${chosenPrefix}" without asking, from now on`
                  }
                  className="rounded-lg border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-11 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
                >
                  Always allow
                </button>
                <button
                  onClick={() => addRule(denyList)}
                  title={
                    editPath
                      ? `Refuse every edit inside "${chosenPrefix}", from now on`
                      : `Refuse anything starting with "${chosenPrefix}", from now on`
                  }
                  className="rounded-lg border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-11 hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)]"
                >
                  Never allow
                </button>
              </span>
              <span className="text-[var(--color-text-muted)] narrow:hidden">— saved to Settings → Approvals</span>
            </div>
          )}
          {setVars.length > 0 && (
            <p data-testid="asks-anyway" className="mt-2 text-xs text-[var(--color-text-muted)] [overflow-wrap:anywhere]">
              A command that sets <code>{setVars.join(", ")}</code> asks every time, whatever you allow: {setVars.length > 1 ? "they" : "it"} can change what the command runs.
            </p>
          )}
          {mcpServer && (
            <div data-testid="mcp-server-rule" className="mt-3 flex flex-wrap items-center gap-x-2 gap-y-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/50 px-3 py-2.5 text-xs">
              <span className="text-[var(--color-text-muted)]">Rule for all of <span className="font-medium text-[var(--color-text)]">{mcpServer.name}</span>'s tools</span>
              <span className="flex gap-2">
                <button
                  onClick={() => addServerRule("allow")}
                  title={`Run ${mcpServer.name}'s tools without asking, until the server is changed`}
                  className="rounded-lg border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-11 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
                >
                  Always allow
                </button>
                <button
                  onClick={() => addServerRule("deny")}
                  title={`Refuse every one of ${mcpServer.name}'s tools, from now on`}
                  className="rounded-lg border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-11 hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)]"
                >
                  Never allow
                </button>
              </span>
              <span className="text-[var(--color-text-muted)] narrow:hidden">— saved to Settings → MCP</span>
            </div>
          )}
    </div>
  );
}

