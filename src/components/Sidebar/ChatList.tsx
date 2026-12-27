import { memo, useEffect, useMemo, useRef, useState } from "react";
import type { Chat, ChatTagLink } from "@/lib/types";
import { AlertCircle, Pencil, Trash2, Sparkles, Loader2, FolderInput, FolderMinus, ShieldAlert, Pin, PinOff, CircleHelp, PauseCircle, Hourglass, History, FileText, FileType, Columns2, SquarePlus, Replace, Download, Lock, LockOpen, LockKeyholeOpen, Zap, Layers, MessageSquarePlus, LayoutDashboard, Archive, Check, Flag } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { liveProjects } from "@/lib/archive";
import { archiveChat, canUndoDelete, deleteChat } from "@/lib/archiveActions";
import { useGoalsWaiting } from "@/lib/goalsWaiting";
import { useAutomationRuns } from "@/lib/automationRuns";
import { useShallow } from "zustand/react/shallow";
import { byId } from "@/lib/byId";
import { usePersistentSet } from "@/lib/uiState";
import { useChatExport } from "@/lib/useChatExport";
import { reportError } from "@/lib/reportError";
import { loadOptouts, optedOut, setOptout } from "@/lib/everything";
import { phoneStandalone } from "@/lib/remote/phone";
import { dragIntoTiles } from "@/components/Chat/Tiles";
import { boardTab, chatTab, focusedGroup, isOwnPlace, openTab } from "@/lib/tabLayout";
import { planWaits } from "@/lib/homeFeed";
import { shortTime, under, type SideRow } from "@/lib/sideList";
import { phoneNow } from "@/lib/mobileLayout";
import { lockRoot, useChatLocks } from "@/lib/chatLock";
import { warmMarkdown } from "@/components/Renderers/Markdown";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { DeleteLockedDialog, LockDialog, RemoveLockDialog, closeLock, keptGoes, setsAsked } from "@/components/Chat/LockGate";
import { useZoneById } from "@/lib/zoneById";
import { BoardRow } from "./BoardRow";
import { openOnPress, openedByPress, undoPress } from "./press";
import { ContextMenu, MenuHead, PinMark, RowEnd, SIDEBAR_ROW, ShowMore, TitleInput, rowHeight, rowTone, useMarks } from "./rows";
const openBoard = (id: string) => useApp.getState().updateTabLayout((l) => openTab(l, boardTab(id)));

interface Props {
  /** What the list holds, in order: chats that stand by themselves, and boards. */
  rows: SideRow[];
  /** The branches and sub-agents under each chat. */
  kids: Record<string, Chat[]>;
  onSelect: (id: string) => void;
  /**
   * What goes in the space before a name: "project", the colour of the project it is in; "board", a board's pencil, chats
   * keeping the same space clear; "none", for a list with no boards in it.
   */
  mark: "project" | "board" | "none";
  /** The time the rows' own are told against; changes when the day does. */
  now: number;
  /** Show this many rows, then a "Show N more" one. */
  limit?: number;
  /** With a limit: each "Show more" adds this many rows instead of all of them. */
  step?: number;
}

interface MenuState {
  chatId: string;
  x: number;
  y: number;
}

export function ChatList({ rows, kids: childrenByParent, onSelect, mark, now, limit, step }: Props) {
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [extra, setExtra] = useState(0);
  const [editingId, setEditingId] = useState<string | null>(null);
  const { projects, refreshChats, setChatTitle, regenerateTitle, setChatProject } = useApp(
    useShallow((s) => ({
      projects: s.projects,
      refreshChats: s.refreshChats,
      setChatTitle: s.setChatTitle,
      regenerateTitle: s.regenerateTitle,
      setChatProject: s.setChatProject,
    })),
  );
  const zoneOf = useZoneById();
  const marks = useMarks();
  const regenerating = useApp((s) => s.regeneratingTitles);
  const pendingApprovalByChat = useApp((s) => s.pendingApprovalByChat);
  const pendingPlanByChat = useApp((s) => s.pendingPlanByChat);
  const interruptedByChat = useApp((s) => s.interruptedByChat);
  const questionsByChat = useApp((s) => s.questionsByChat);
  const limitResumeByChat = useApp((s) => s.limitResumeByChat);
  // One string, not a row's own question: it says the same while an answer streams, so no row is asked again per word.
  const running = useApp((s) => [...new Set([...Object.keys(s.streamingByChat), ...Object.keys(s.perspectiveStreamsByChat).filter((id) => Object.keys(s.perspectiveStreamsByChat[id]).length > 0)])].sort().join("\n"));
  const runningIds = useMemo(() => new Set(running.split("\n")), [running]);
  const chatTagLinks = useApp((s) => s.chatTagLinks);
  const [movingTo, setMovingTo] = useState(false);
  const [boarding, setBoarding] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [, optoutsRead] = useState(0);
  // The lock dialogs outlive the menu that opened them.
  const [askDelete, deleteDialog] = useConfirmDelete();
  const [lockDialog, setLockDialog] = useState<{ chatId: string; remove: boolean } | null>(null);
  const [deleteLocked, setDeleteLocked] = useState<{ chatId: string; sets?: number } | null>(null);
  // Every chat, not just this section's: a lock is inherited from a parent
  // that may sit in another project.
  const allChats = useApp((s) => s.chats);
  const unlockedLocks = useChatLocks((s) => s.unlocked);
  // Folded branch groups persist across sessions (keyed by parent chat id).
  const collapsedBranches = usePersistentSet("collapsedBranches");
  const moveRef = useRef<HTMLDivElement>(null);
  const openReplay = useApp((s) => s.openReplay);
  const openZoneEditor = useApp((s) => s.openZoneEditor);
  const triggerNewChat = useApp((s) => s.triggerNewChat);
  const setActiveChat = useApp((s) => s.setActiveChat);
  const clickReplaces = useApp((s) => s.appSettings.chatClickOpens === "replace");
  // Set when a press became a drag into the tiles, so the click it ends in
  // does not also open the chat where it was.
  const dragged = useRef(false);
  // Bound to whichever chat the menu is open on; an empty id is harmless
  // because nothing runs until an entry is clicked.
  const { exportAs } = useChatExport(menu?.chatId ?? "");

  // Group every chat↔tag link by chat so each item can show its tag chips.
  const tagsByChatId = useMemo(() => {
    const m: Record<string, ChatTagLink[]> = {};
    for (const l of chatTagLinks) (m[l.chatId] ??= []).push(l);
    return m;
  }, [chatTagLinks]);

  function toggleBranches(chatId: string) {
    collapsedBranches.toggle(chatId);
  }

  function openMenu(e: React.MouseEvent, chatId: string, anchor?: HTMLElement) {
    e.preventDefault();
    setMovingTo(false);
    setBoarding(false);
    setExporting(false);
    if (!phoneStandalone()) void loadOptouts().then(() => optoutsRead((n) => n + 1)); // what the "Include in Everything" tick reads
    // From the "..." button the menu hangs off the button, not off wherever the finger landed.
    const r = anchor?.getBoundingClientRect();
    setMenu({ chatId, x: r ? r.right : e.clientX, y: r ? r.bottom : e.clientY });
  }

  function startRename(chat: Chat) {
    setEditingId(chat.id);
    setMenu(null);
  }

  async function commitRename(chat: Chat, title: string | null) {
    setEditingId(null);
    try {
      if (title?.trim() && title !== chat.title) {
        await api.renameChat(chat.id, title.trim());
        setChatTitle(chat.id, title.trim());
        await refreshChats();
      }
    } catch (e) { reportError("Couldn't rename the chat")(e); }
  }

  async function onDelete(chatId: string) {
    setMenu(null);
    const kept = await api.keptEdits(chatId, false).catch(() => 0);
    const undo = await canUndoDelete();
    const goes = [undo ? "" : "This can't be undone: your computer needs a newer MultiZone for Undo. Update it there.", kept ? keptGoes(kept) : "", lockRoot(allChats, chatId) ? "What this locked chat saved to memory goes too." : ""].filter(Boolean).join(" ");
    if (goes && !(await askDelete({ name: allChats.find((c) => c.id === chatId)?.title || "Untitled", detail: goes }))) return;
    await deleteChat(chatId).catch((e) => {
      const sets = setsAsked(e);
      if (sets) setDeleteLocked({ chatId, sets });
      else reportError("Couldn't delete the chat")(e);
    });
  }

  async function onRegenerate(chatId: string) {
    setMenu(null);
    // A user asking for a new title is judging the chat as it stands, so this
    // reads the whole conversation rather than just the opening message.
    try { await regenerateTitle(chatId, true); } catch (e) { reportError("Couldn't regenerate the title")(e); }
  }

  async function onMoveToProject(chatId: string, targetProjectId: string | null) {
    setMenu(null);
    await setChatProject(chatId, targetProjectId).catch(reportError("Couldn't move the chat"));
  }

  const projectId = (menu && allChats.find((c) => c.id === menu.chatId)?.projectId) ?? null;
  const moveItems = [
    // If in a project, offer "Remove from project"
    ...(projectId !== null
      ? [{ id: null as string | null, label: "Remove from project" }]
      : []),
    // All other projects
    ...liveProjects(projects)
      .filter((p) => p.id !== projectId)
      .map((p) => ({ id: p.id, label: p.name })),
  ];

  const { news: runNews } = useAutomationRuns();
  const goalsWaiting = useGoalsWaiting();
  const on = useRef<RowActions>({ onSelect, openMenu, startRename, commitRename, toggleBranches });
  useEffect(() => { on.current = { onSelect, openMenu, startRename, commitRename, toggleBranches }; });

  const approves = (id: string) => (pendingApprovalByChat[id]?.length ?? 0) > 0 || runNews.some((n) => n.what === "waiting" && n.chatId === id);
  const asks = (id: string) => (questionsByChat[id]?.length ?? 0) > 0;
  const limited = (id: string) => !!limitResumeByChat[id];
  const planned = (id: string) => planWaits(pendingPlanByChat, byId(allChats, id));
  // Mostly none, and then no row looks at what is folded under it.
  const waiting = new Set([...Object.keys(pendingApprovalByChat), ...runNews.map((n) => n.chatId ?? ""), ...Object.keys(questionsByChat), ...Object.keys(limitResumeByChat), ...allChats.filter((c) => c.planWaiting).map((c) => c.id), ...Object.keys(pendingPlanByChat)].filter((id) => approves(id) || asks(id) || limited(id) || planned(id)));

  const renderChat = (chat: Chat, depth: number): React.ReactNode => {
    const editing = chat.id === editingId;
    const isRegenerating = regenerating.has(chat.id);
    const kids = childrenByParent[chat.id] ?? [];
    const branchesOpen = !collapsedBranches.has(chat.id);
    const awaitingApproval = approves(chat.id), asked = asks(chat.id), goalWaits = goalsWaiting.includes(chat.id);
    // What this row waits for itself comes first; then what one folded under it does.
    const below = waiting.size > 0 && !branchesOpen && !awaitingApproval && !asked && !planned(chat.id) && !goalWaits && under(childrenByParent, chat.id, (id) => waiting.has(id));
    const folded = (has: (id: string) => boolean) => below && under(childrenByParent, chat.id, has);
    // A nested child is a subchat when a zone owns it, otherwise a branch. No
    // icon for either (0.18.1): the split bar on its left says it hangs off the
    // chat above, in the driving zone's colour for a sub-agent.
    const subchatZone = chat.initiatedByZoneId
      ? zoneOf(chat.initiatedByZoneId)
      : null;
    const tagLinks = tagsByChatId[chat.id] ?? NO_TAGS;
    const lockedBy = lockRoot(allChats, chat.id);
    const lockOpen = lockedBy !== null && unlockedLocks.includes(lockedBy);
    const interrupted = interruptedByChat[chat.id];
    const failed = (id: string) => byId(allChats, id)?.agentEnded === "failed";
    const project = byId(projects, chat.projectId);
    const row = (
      <ChatRow
        chat={chat}
        editing={editing}
        regenerating={isRegenerating}
        awaitingApproval={awaitingApproval ? "Waiting for your approval" : folded(approves) ? "A chat folded under this one is waiting for your approval" : null}
        interrupted={awaitingApproval ? null : interrupted?.reason === "gave_up" ? "gave_up" : failed(chat.id) ? "failed" : interrupted && interrupted.reason !== "stopped" ? (interrupted.reason === "outage" ? "outage" : "closed") : folded(failed) ? "failed_below" : null}
        running={runningIds.has(chat.id)}
        asked={asked ? "Waiting for your answer" : planned(chat.id) ? "A plan is waiting for you" : folded(asks) ? "A chat folded under this one is waiting for your answer" : folded(planned) ? "A plan in a chat folded under this one is waiting for you" : null}
        limitWaits={limitResumeByChat[chat.id] ? "Waiting for the plan limit" : folded(limited) ? "A chat folded under this one is waiting for the plan limit" : null}
        goalWaits={goalWaits}
        when={shortTime(chat.updatedAt, now)}
        pinned={mark !== "project" && !!chat.pinnedAt}
        mark={depth > 0 ? "none" : mark === "project" && !project ? "board" : mark}
        project={mark === "project" ? project?.name ?? null : null}
        tint={mark === "project" && project ? marks.project(project) : null}
        kids={kids.length}
        branchesOpen={branchesOpen}
        subchatZone={subchatZone?.name ?? null}
        tagLinks={tagLinks}
        lock={lockedBy === null ? null : lockOpen ? "open" : "locked"}
        on={on}
        dragged={dragged}
      />
    );
    return (
      // A branch's bar says where it hangs, so only the first row of a tree is moved in.
      <div key={chat.id} className={depth > 0 ? "[--row-in:0rem]" : undefined}>
        {depth > 0 ? (
          <div
            className="border-l-2 pl-1"
            style={{ borderColor: subchatZone?.accentColor ?? "var(--color-border-strong)" }}
          >
            {row}
          </div>
        ) : (
          row
        )}
        {kids.length > 0 && branchesOpen && (
          // Indent is capped (#12): a deep sub-agent tree otherwise walked the
          // title off the right-hand edge one level at a time.
          // Under a row with a mark, sub-agents start where its title does: the mark's slot and gap, less the bar and padding.
          <div className={depth === 0 && mark !== "none" ? "ml-[calc(1.3125rem-2px+var(--row-in,0rem))]" : depth < 4 ? "ml-[calc(0.75rem+var(--row-in,0rem))]" : ""}>{kids.map((k) => renderChat(k, depth + 1))}</div>
        )}
      </div>
    );
  };

  const renderRow = (r: SideRow) => {
    if (r.chat) return renderChat(r.chat, 0);
    const project = byId(projects, r.projectId);
    return <BoardRow key={r.key} board={r.board} when={shortTime(r.at, now)} pinned={mark !== "project" && !!r.pinned} tint={marks.board(project)} project={project?.name ?? null}
      editing={editingId === r.key} setEditing={setEditingId} />;
  };

  const cap = (limit ?? 0) + extra;
  const shown = useMemo(() => (limit && rows.length > cap + 1 ? rows.slice(0, cap) : rows), [limit, rows, cap]);
  // Kept from one render to the next: a click redraws this list, and walking thousands of chats each time was a tenth of it.
  const blocks = useMemo(() => {
    /** The rows a chat takes up: itself and its open branches. */
    const openRows = (c: Chat): number =>
      1 + (collapsedBranches.ids.has(c.id) ? 0 : (childrenByParent[c.id] ?? []).reduce((n, k) => n + openRows(k), 0));
    return blocksOf(shown).map((rows) => ({ rows, high: rows.reduce((n, r) => n + (r.chat ? openRows(r.chat) : 1), 0), keys: new Set(rows.map((r) => r.key)) }));
  }, [shown, collapsedBranches.ids, childrenByParent]);
  /** The row a chat (or a branch of it) is in here. */
  const rootOf = (id: string): string | null => {
    for (let c = byId(allChats, id), n = 0; c && n < 1000; c = byId(allChats, c.parentChatId), n++) if (here.has(`chat:${c.id}`)) return `chat:${c.id}`;
    return null;
  };
  const here = useMemo(() => new Set(shown.map((r) => r.key)), [shown]);
  // The open chat (where Tab lands) and one being renamed are there wherever the list is scrolled.
  const holds = (keys: Set<string>, id: string | null) => { if (!id) return false; if (keys.has(id)) return true; const root = rootOf(id); return root !== null && keys.has(root); };

  const menuLockRoot = menu ? lockRoot(allChats, menu.chatId) : null;
  const menuLockedNow = menuLockRoot !== null && !unlockedLocks.includes(menuLockRoot);
  // The zone the chat runs in (a sub-agent's, else the one that started it): its
  // editor, and a new chat in it (over the API: POST /api/chats {zoneId}).
  const menuChat = menu ? allChats.find((c) => c.id === menu.chatId) : undefined;
  const menuZone = menuChat ? zoneOf(menuChat.zoneId ?? menuChat.initiatedByZoneId) : undefined;

  const hidden = rows.length - shown.length;

  return (
    <div className="flex flex-col">
      {blocks.map((block, i) => (
        <Block
          key={i}
          rows={block.high}
          first={i * BLOCK * rowHeight() * useApp.getState().uiPx < window.innerHeight}
          keep={i === blocks.length - 1 || holds(block.keys, editingId)}
          holds={(id) => holds(block.keys, id)}
        >
          {() => block.rows.map(renderRow)}
        </Block>
      ))}
      {(hidden > 0 || (extra > 0 && limit && rows.length > limit + 1)) && (
        <ShowMore hidden={hidden} onClick={() => setExtra(hidden > 0 ? (step ? extra + step : Infinity) : 0)} />
      )}

      {lockDialog && (lockDialog.remove
        ? <RemoveLockDialog chatId={lockDialog.chatId} onClose={() => setLockDialog(null)} />
        : <LockDialog chatId={lockDialog.chatId} onClose={() => setLockDialog(null)} />)}
      {deleteDialog}
      {deleteLocked && <DeleteLockedDialog {...deleteLocked} onClose={() => setDeleteLocked(null)} />}

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          head={<MenuHead projectId={projectId} />}
          items={[
            // The menu offers whichever of the two a plain click does not.
            clickReplaces
              ? {
                  label: "Open in new tab",
                  icon: <SquarePlus size={14} />,
                  onClick: () => { const id = menu.chatId; setMenu(null); void setActiveChat(id, "tab"); },
                }
              : {
                  label: "Open here (replace tab)",
                  icon: <Replace size={14} />,
                  onClick: () => { const id = menu.chatId; setMenu(null); void setActiveChat(id, "here"); },
                },
            ...(phoneNow() ? [] : [{
              label: "Open to the side",
              icon: <Columns2 size={14} />,
              onClick: () => { const id = menu.chatId; setMenu(null); void setActiveChat(id, "right"); },
            }]),
            ...(menuZone
              ? [
                  {
                    label: `New chat in ${menuZone.name}`,
                    icon: <MessageSquarePlus size={14} />,
                    onClick: () => { setMenu(null); triggerNewChat(menuChat?.projectId ?? null, { zoneId: menuZone.id }); void setActiveChat(null); },
                  },
                  {
                    label: `Edit zone ${menuZone.name}`,
                    icon: <Layers size={14} />,
                    onClick: () => { setMenu(null); openZoneEditor(menuZone.id); },
                  },
                ]
              : []),
            {
              label: menuChat?.pinnedAt ? "Unpin" : "Pin to the top",
              icon: menuChat?.pinnedAt ? <PinOff size={14} /> : <Pin size={14} />,
              onClick: () => {
                setMenu(null);
                void api.setChatPinned(menu.chatId, !menuChat?.pinnedAt).then(refreshChats, reportError("Couldn't pin the chat"));
              },
            },
            {
              label: "Rename",
              icon: <Pencil size={14} />,
              onClick: () => {
                const chat = allChats.find((c) => c.id === menu.chatId);
                if (chat) startRename(chat);
              },
            },
            // Content actions are left off a chat that is locked right now:
            // Rust would refuse them, and the menu should not offer a dead end.
            ...(!menuLockedNow
              ? [{
                  label: "New title from the chat",
                  icon: <Sparkles size={14} />,
                  onClick: () => onRegenerate(menu.chatId),
                }]
              : []),
            // On a board as a live card (The Grid): the board stores which chat, never its words.
            {
              label: boarding ? "Put on the board:" : "Put on a board…",
              icon: <LayoutDashboard size={14} />,
              onClick: () => { setMovingTo(false); setBoarding((v) => !v); },
              submenu: boarding ? [
                ...useApp.getState().boards.filter((b) => !b.joined).slice(0, 12).map((b) => ({
                  label: b.title || "Untitled board",
                  onClick: () => { const id = menu.chatId; setMenu(null); void api.addBoardCard(b.id, id).then(() => openBoard(b.id), reportError("Couldn't put the chat on the board")); },
                })),
                { label: "A new board", onClick: () => { const id = menu.chatId, t = useApp.getState().chats.find((c) => c.id === id)?.title; setMenu(null); void api.createBoard(t ? `${t}: board` : "Chats").then((b) => api.addBoardCard(b.id, id).then(() => { void useApp.getState().loadBoards(); openBoard(b.id); })).catch(reportError("Couldn't make the board")); } },
              ] : undefined,
            },
            ...(moveItems.length > 0
              ? [{
                  label: movingTo ? "Move to:" : "Move to project…",
                  icon: projectId ? <FolderMinus size={14} /> : <FolderInput size={14} />,
                  onClick: () => { setExporting(false); setMovingTo((v) => !v); },
                  submenu: movingTo ? moveItems.map((item) => ({
                    label: item.label,
                    onClick: () => onMoveToProject(menu.chatId, item.id),
                  })) : undefined,
                }]
              : []),
            ...(!menuLockedNow
              ? [
                  {
                    label: "Replay this chat",
                    icon: <History size={14} />,
                    onClick: () => {
                      const id = menu.chatId;
                      setMenu(null);
                      openReplay(id);
                    },
                  },
                  {
                    // One entry for every format, opened in place like "Move to".
                    label: exporting ? "Export as:" : "Export…",
                    icon: <Download size={14} />,
                    onClick: () => { setMovingTo(false); setExporting((v) => !v); },
                    submenu: exporting
                      ? [
                          { label: "Markdown", icon: <FileText size={13} />, onClick: () => { setMenu(null); void exportAs("md"); } },
                          { label: "PDF", icon: <FileType size={13} />, onClick: () => { setMenu(null); void exportAs("pdf"); } },
                        ]
                      : undefined,
                  },
                ]
              : []),
            // A chat with a lock is never in Everything, and a phone by itself has none.
            ...(menuLockRoot === null && !phoneStandalone()
              ? [{
                  label: "Include in Everything",
                  checked: !optedOut.chats.has(menu.chatId),
                  icon: <Check size={14} className={optedOut.chats.has(menu.chatId) ? "invisible" : ""} />,
                  onClick: () => { const id = menu.chatId; setMenu(null); void setOptout("chat", id, !optedOut.chats.has(id)).catch(reportError("Couldn't change it")); },
                }]
              : []),
            // A chat under its parent's lock is locked and opened with it, so
            // only the chat that holds the lock offers these.
            ...(menuLockRoot === null
              ? [{
                  label: "Lock chat…",
                  icon: <Lock size={14} />,
                  onClick: () => { setLockDialog({ chatId: menu.chatId, remove: false }); setMenu(null); },
                }]
              : menuLockRoot === menu.chatId
                ? [
                    ...(!menuLockedNow
                      ? [{
                          label: "Lock now",
                          icon: <Lock size={14} />,
                          onClick: () => { const id = menu.chatId; setMenu(null); void closeLock(id).catch(reportError("Couldn't lock the chat")); },
                        }]
                      : []),
                    {
                      label: "Remove lock…",
                      icon: <LockKeyholeOpen size={14} />,
                      onClick: () => { setLockDialog({ chatId: menu.chatId, remove: true }); setMenu(null); },
                    },
                  ]
                : []),
            {
              label: "Archive",
              icon: <Archive size={14} />,
              onClick: () => { const id = menu.chatId; setMenu(null); archiveChat(id); },
            },
            {
              label: "Delete",
              icon: <Trash2 size={14} />,
              onClick: () => (menuLockedNow ? (setDeleteLocked({ chatId: menu.chatId }), setMenu(null)) : onDelete(menu.chatId)),
              danger: true,
            },
          ]}
          moveRef={moveRef}
        />
      )}
    </div>
  );
}

/** Rows per block. A list of thousands only holds the blocks near the view; see `Block`. */
const BLOCK = 40;
const blocksOf = (rows: SideRow[]) => Array.from({ length: Math.ceil(rows.length / BLOCK) }, (_, i) => rows.slice(i * BLOCK, (i + 1) * BLOCK));

/**
 * A block of rows that exists while it is within a screen of the view, and is an empty box of the same height otherwise.
 * 10,000 chats were 97,000 elements, which made everything from start-up to opening Settings pay for them.
 */
function Block({ rows, first, keep, holds, children }: { rows: number; first: boolean; keep: boolean; holds: (id: string | null) => boolean; children: () => React.ReactNode }) {
  const el = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(first);
  useEffect(() => {
    const root = el.current?.closest(".overflow-y-auto");
    if (!el.current || !root) return setNear(true);
    const io = new IntersectionObserver((es) => {
      const e = es[es.length - 1], box = el.current;
      // A list that is itself hidden (a search is open) has no size and says nothing about what is near.
      if (!box || !e.rootBounds?.height) return;
      // Rows around the keyboard's place stay, so the arrows always have a next one to go to.
      const held = [box.previousElementSibling, box, box.nextElementSibling].some((b) => b?.contains(document.activeElement));
      setNear(e.isIntersecting || held);
    }, { root, rootMargin: "100% 0px" });
    io.observe(el.current);
    return () => io.disconnect();
  }, []);
  // Asked here, not by the list: a chat switch then redraws the two rows it changes, not the list.
  const open = useApp((s) => holds(s.activeChatId));
  const there = near || keep || open;
  return (
    <div ref={el} className="flex flex-col" style={there ? undefined : { height: `${rows * rowHeight()}rem` }}>
      {there && children()}
    </div>
  );
}

const NO_TAGS: ChatTagLink[] = [];

/** What a row can ask of its list. Read through a ref, so handing it over never redraws a row. */
interface RowActions {
  onSelect: (id: string) => void;
  openMenu: (e: React.MouseEvent, chatId: string, anchor?: HTMLElement) => void;
  startRename: (chat: Chat) => void;
  commitRename: (chat: Chat, title: string | null) => void;
  toggleBranches: (chatId: string) => void;
}

/** One chat. Memoized on what it shows: a list of hundreds redraws only the rows that changed. */
const ChatRow = memo(function ChatRow({ chat, editing, regenerating, awaitingApproval, interrupted, running, asked, limitWaits, goalWaits, when, pinned, mark, project, tint, kids, branchesOpen, subchatZone, tagLinks, lock, on, dragged }: {
  chat: Chat;
  editing: boolean;
  regenerating: boolean;
  /** What each of the three marks for something it waits for says; null for none. */
  awaitingApproval: string | null;
  interrupted: "outage" | "gave_up" | "failed" | "failed_below" | "closed" | null;
  /** It is answering now. */
  running: boolean;
  asked: string | null;
  limitWaits: string | null;
  /** It leads a goal with something for the user to answer or look over. */
  goalWaits: boolean;
  when: string;
  /** Pinned, in a list with no Pinned heading. */
  pinned: boolean;
  mark: Props["mark"];
  /** The project it is in and its colour, where the list shows that. */
  project: string | null;
  tint: string | null;
  kids: number;
  branchesOpen: boolean;
  subchatZone: string | null;
  tagLinks: ChatTagLink[];
  lock: "open" | "locked" | null;
  on: React.RefObject<RowActions>;
  dragged: React.RefObject<boolean>;
}) {
  // One place is marked at a time: with a board, Goals, Settings or Everything in front, that is the one.
  const active = useApp((s) => s.activeChatId === chat.id && !isOwnPlace(focusedGroup(s.tabLayout).active));
  return (
    <div
      // A click opens the chat as the "Clicking a chat" setting says;
      // middle-click always opens a new tab, the way a link does in a
      // browser, and Ctrl/⌘-click opens it to the side (0.21.0). Or drag
      // it onto the tiles: into a tab strip, or onto a pane's edge to open
      // it beside what is there (0.18.3).
      onPointerDown={(e) => {
        if (e.button !== 0 || editing) return;
        dragIntoTiles(e, chatTab(chat.id), dragged, undoPress);
        // Read while the button is still going down, so the click has the messages to draw. Not under a finger: that may be a scroll.
        const s = useApp.getState();
        if (e.pointerType === "mouse" && !e.ctrlKey && !e.metaKey && !(e.target as Element).closest("button")) openOnPress(chatTab(chat.id), () => on.current.onSelect(chat.id), s.messagesByChat[chat.id] ? undefined : s.loadMessages(chat.id));
        else if (e.pointerType !== "touch" && !s.messagesByChat[chat.id]) void s.loadMessages(chat.id).then(() => warmMarkdown(useApp.getState().messagesByChat[chat.id] ?? []), () => {});
      }}
      onClick={(e) => {
        if (dragged.current) { dragged.current = false; return; }
        if (e.ctrlKey || e.metaKey) void useApp.getState().setActiveChat(chat.id, "right");
        else if (!openedByPress(chatTab(chat.id))) on.current.onSelect(chat.id);
        // On a phone the drawer closes once the picked chat is on screen; the chat already there changes nothing to close it on.
        if (phoneNow()) useApp.getState().setSidebarOpen(false);
      }}
      onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }}
      onAuxClick={(e) => { if (e.button === 1) void useApp.getState().setActiveChat(chat.id, "tab"); }}
      onContextMenu={(e) => on.current.openMenu(e, chat.id)}
      // The box takes the pointer; the button inside it is what the keyboard
      // and a screen reader reach, so the branches toggle beside it is not
      // nested in another control (5 Dec, axe nested-interactive).
      data-row-box=""
      title={chat.initiatedByZoneId ? `Sub-agent${subchatZone ? ` · ${subchatZone}` : ""}` : undefined}
      // A finger: up and down scrolls the list, sideways picks the chat up (lib/followDrag.ts).
      className={`${SIDEBAR_ROW} select-none touch-pan-y narrow:touch-auto ${rowTone(active)}`}
    >
      <div
        // Arrows, Enter and the menu key are the list's (Sidebar's listKeys); a
        // click or a contextmenu event here bubbles to the box's handlers.
        role={editing ? undefined : "button"}
        tabIndex={-1}
        data-row=""
        aria-current={active || undefined}
        onKeyDown={(e) => { if (e.key === "F2" && e.target === e.currentTarget) { e.preventDefault(); on.current.startRename(chat); } }}
        className="flex min-w-0 flex-1 items-center gap-[0.5625rem] self-stretch"
      >
      {mark !== "none" && (
        // The project is a colour here and a name on a hover, in the row's menu and to a screen reader: a folder on every other row read as a list of folders.
        <span role={project ? "img" : undefined} aria-label={project ? `In ${project}` : undefined} title={project ? `In ${project}` : undefined} className="flex w-4 shrink-0 items-center justify-center self-stretch">
          {tint && <span className="h-2 w-2 rounded-[2px]" style={{ background: tint }} />}
        </span>
      )}
      {editing ? (
        <TitleInput title={chat.title} label="Chat name" onDone={(title) => on.current.commitRename(chat, title)} />
      ) : (
        <span className="min-w-0 flex-1 truncate" title={project ? `${chat.title}\nIn ${project}` : chat.title}>
          {chat.title}
        </span>
      )}
      {regenerating && <Loader2 role="img" aria-label="Making a new title" size={12} className="shrink-0 animate-spin text-[var(--color-accent)]" />}
      {lock && (
        <span role="img" aria-label={lock === "open" ? "Unlocked" : "Locked"} className="shrink-0 text-[var(--color-text-muted)]" title={lock === "open" ? "Unlocked until you lock it or restart" : "Locked"}>
          {lock === "open" ? <LockOpen size={12} /> : <Lock size={12} />}
        </span>
      )}
      {pinned && <PinMark />}
      {/* A chat the quick assistant started (0.22.2): its tag shows as a bolt, not a dot. */}
      {!editing && tagLinks.some((t) => t.name.toLowerCase() === "quick") && (
        <span role="img" aria-label="Started in the quick assistant" title="Started in the quick assistant" className="shrink-0" data-testid="quick-marker">
          <Zap size={11} className="text-amber-500" />
        </span>
      )}
      {/* Tags as short bars, inline, so every row is the same height. Not dots: a dot says it is running. */}
      {!editing && tagLinks.some((t) => t.name.toLowerCase() !== "quick") && (
        <span role="img" aria-label={`Tags: ${tagLinks.filter((t) => t.name.toLowerCase() !== "quick").map((t) => t.name).join(", ")}`} className="flex shrink-0 gap-[3px]" title={tagLinks.map((t) => t.name).join(", ")}>
          {tagLinks.filter((t) => t.name.toLowerCase() !== "quick").slice(0, 3).map((t) => (
            <span key={t.tagId} className="h-2.5 w-[3px] rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
          ))}
        </span>
      )}
      {/* A tool call waiting on the user in a chat that isn't open. Mostly
          background sub-agents: without a marker here the request is
          invisible until it times out and auto-denies. */}
      {awaitingApproval && (
        <span role="img" aria-label={awaitingApproval} title={awaitingApproval} className="shrink-0">
          <ShieldAlert size={13} className="animate-pulse text-amber-500" />
        </span>
      )}
      {asked && !awaitingApproval && (
        <span role="img" aria-label={asked} title={asked} className="shrink-0">
          <CircleHelp size={13} className="text-amber-500" />
        </span>
      )}
      {goalWaits && !awaitingApproval && !asked && (
        <span role="img" aria-label="This goal is waiting for you" title="This goal is waiting for you" className="shrink-0">
          <Flag size={13} className="text-amber-500" />
        </span>
      )}
      {limitWaits && !running && !awaitingApproval && !asked && !goalWaits && (
        <span role="img" aria-label={limitWaits} title={limitWaits} className="shrink-0">
          <Hourglass size={13} className="text-amber-500" />
        </span>
      )}
      {running && !awaitingApproval && !asked && (
        <span role="img" aria-label="Working on an answer" title="Working on an answer" className="mz-live h-[7px] w-[7px] shrink-0 rounded-full bg-[var(--color-accent)]" />
      )}
      {/* A run a crash or an outage interrupted (0.22.0): open it to resume. */}
      {interrupted && (
        <span
          role="img"
          aria-label={interrupted === "closed" ? "Cut off when MultiZone closed" : interrupted === "outage" ? "Stopped on a model error" : interrupted === "failed" ? "Sub-agent failed" : interrupted === "failed_below" ? "A sub-agent folded under this one failed" : "Stopped waiting for the usage limit"}
          title={interrupted === "failed" ? "This sub-agent failed. Open it to see why" : interrupted === "failed_below" ? "A sub-agent folded under this one failed" : interrupted === "gave_up" ? "Stopped waiting for the usage limit. Open it to carry on" : interrupted === "outage"
            ? "Stopped on a model error. Open it to carry on"
            : "Cut off when MultiZone closed. Open it to carry on"}
          className="shrink-0"
        >
          {/* As the card inside: red for a model error, amber for a pause. */}
          {interrupted === "outage" || interrupted === "failed" || interrupted === "failed_below" ? <AlertCircle size={13} className="text-[var(--color-danger-ink)]" /> : interrupted === "gave_up" ? <Hourglass size={13} className="text-[var(--color-danger-ink)]" /> : <PauseCircle size={13} className="text-amber-500" />}
        </span>
      )}
      </div>
      {kids > 0 && (
        <button
          onClick={(e) => { e.stopPropagation(); on.current.toggleBranches(chat.id); }}
          title={branchesOpen ? "Hide branches and sub-agents" : "Show branches and sub-agents"}
          className="flex shrink-0 items-center gap-0.5 rounded px-0.5 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] h-8 min-w-8 justify-center coarse:h-11 coarse:min-w-11"
        >
          {kids}
          <Disclosure open={branchesOpen} />
        </button>
      )}
      {!editing && <RowEnd when={when} name={chat.title} onOpen={(e) => on.current.openMenu(e, chat.id, e.currentTarget)} />}
    </div>
  );
});

