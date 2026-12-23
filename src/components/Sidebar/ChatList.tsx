import { memo, useEffect, useMemo, useRef, useState } from "react";
import type { Chat, ChatTagLink } from "@/lib/types";
import { AlertCircle, MoreHorizontal, Pencil, Trash2, Sparkles, Loader2, FolderInput, FolderMinus, ChevronRight, ShieldAlert, PauseCircle, History, FileText, FileType, Columns2, SquarePlus, Replace, Download, Lock, LockOpen, LockKeyholeOpen, Zap, Layers, MessageSquarePlus, LayoutDashboard, Archive } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { liveProjects } from "@/lib/archive";
import { archiveChat } from "@/lib/archiveActions";
import { useAutomationRuns } from "@/lib/automationRuns";
import { useShallow } from "zustand/react/shallow";
import { byId } from "@/lib/byId";
import { usePersistentSet } from "@/lib/uiState";
import { Popover, pointRect } from "@/components/common/Popover";
import { useChatExport } from "@/lib/useChatExport";
import { reportError } from "@/lib/reportError";
import { dragIntoTiles } from "@/components/Chat/Tiles";
import { boardOf, boardTab, chatTab, focusedGroup, openTab, type TabLayout } from "@/lib/tabLayout";
import { phoneNow } from "@/lib/mobileLayout";
import { lockRoot, useChatLocks } from "@/lib/chatLock";
import { warmMarkdown } from "@/components/Renderers/Markdown";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { DeleteLockedDialog, LockDialog, RemoveLockDialog, closeLock, keptGoes } from "@/components/Chat/LockGate";
import { useZoneById } from "@/lib/zoneById";
const openBoard = (id: string) => useApp.getState().updateTabLayout((l) => openTab(l, boardTab(id)));

interface Props {
  chats: Chat[];
  onSelect: (id: string) => void;
  /** Which project this list lives inside (null = ungrouped section). */
  projectId: string | null;
  /** Show this many top-level chats, then a "Show N more" row. */
  limit?: number;
  /** With a limit: each "Show more" adds this many rows instead of all of them. */
  step?: number;
}

/**
 * The sidebar's one row shape (0.18.1): projects, chats, branches and the
 * "show more" line are all this height and size, so the list reads as one
 * list rather than a stack of differently-sized ones.
 */
export const SIDEBAR_ROW = "group flex h-8 coarse:h-10 w-full cursor-pointer items-center gap-2 rounded-md px-2 text-left text-sm transition-colors";

/** The sidebar's one disclosure glyph: points right when closed, down when open. */
export function Disclosure({ open }: { open: boolean }) {
  return (
    <ChevronRight
      size={13}
      className={`shrink-0 transition-transform duration-150 ${open ? "rotate-90" : ""}`}
    />
  );
}

interface MenuState {
  chatId: string;
  x: number;
  y: number;
}

export function ChatList({ chats, onSelect, projectId, limit, step }: Props) {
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
  const regenerating = useApp((s) => s.regeneratingTitles);
  const pendingApprovalByChat = useApp((s) => s.pendingApprovalByChat);
  const interruptedByChat = useApp((s) => s.interruptedByChat);
  const chatTagLinks = useApp((s) => s.chatTagLinks);
  const [movingTo, setMovingTo] = useState(false);
  const [boarding, setBoarding] = useState(false);
  const [exporting, setExporting] = useState(false);
  // The lock dialogs outlive the menu that opened them.
  const [askDelete, deleteDialog] = useConfirmDelete();
  const [lockDialog, setLockDialog] = useState<{ chatId: string; remove: boolean } | null>(null);
  const [deleteLocked, setDeleteLocked] = useState<string | null>(null);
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

  // Nest branched chats under their parent. A chat is a root here if it has no
  // parent, or its parent isn't in this list (e.g. a different project section).
  const idSet = useMemo(() => new Set(chats.map((c) => c.id)), [chats]);
  const childrenByParent = useMemo(() => {
    const m: Record<string, Chat[]> = {};
    for (const c of chats) {
      if (c.parentChatId && idSet.has(c.parentChatId)) {
        (m[c.parentChatId] ??= []).push(c);
      }
    }
    return m;
  }, [chats, idSet]);
  const roots = useMemo(
    () => chats.filter((c) => !c.parentChatId || !idSet.has(c.parentChatId)),
    [chats, idSet],
  );

  function toggleBranches(chatId: string) {
    collapsedBranches.toggle(chatId);
  }

  function openMenu(e: React.MouseEvent, chatId: string, anchor?: HTMLElement) {
    e.preventDefault();
    setMovingTo(false);
    setBoarding(false);
    setExporting(false);
    // From the "..." button the menu hangs off the button, not off wherever the finger landed.
    const r = anchor?.getBoundingClientRect();
    setMenu({ chatId, x: r ? r.right : e.clientX, y: r ? r.bottom : e.clientY });
  }

  function startRename(chat: Chat) {
    setEditingId(chat.id);
    setMenu(null);
  }

  async function commitRename(chat: Chat, title: string | null) {
    if (title?.trim() && title !== chat.title) {
      await api.renameChat(chat.id, title.trim());
      setChatTitle(chat.id, title.trim());
      await refreshChats();
    }
    setEditingId(null);
  }

  async function onDelete(chatId: string) {
    setMenu(null);
    const kept = await api.keptEdits(chatId, false).catch(() => 0);
    if (kept && !(await askDelete({ name: allChats.find((c) => c.id === chatId)?.title || "Untitled", detail: `${keptGoes(kept)} This can't be undone.` }))) return;
    await api.deleteChat(chatId);
    await refreshChats();
  }

  async function onRegenerate(chatId: string) {
    setMenu(null);
    // A user asking for a new title is judging the chat as it stands, so this
    // reads the whole conversation rather than just the opening message.
    try { await regenerateTitle(chatId, true); } catch (e) { reportError("Couldn't regenerate the title")(e); }
  }

  async function onMoveToProject(chatId: string, targetProjectId: string | null) {
    await setChatProject(chatId, targetProjectId);
    await refreshChats();
    setMenu(null);
  }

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
  const on = useRef<RowActions>({ onSelect, openMenu, startRename, commitRename, toggleBranches });
  useEffect(() => { on.current = { onSelect, openMenu, startRename, commitRename, toggleBranches }; });

  const renderChat = (chat: Chat, depth: number): React.ReactNode => {
    const editing = chat.id === editingId;
    const isRegenerating = regenerating.has(chat.id);
    const awaitingApproval = (pendingApprovalByChat[chat.id]?.length ?? 0) > 0 || runNews.some((n) => n.what === "waiting" && n.chatId === chat.id);
    const kids = childrenByParent[chat.id] ?? [];
    const branchesOpen = !collapsedBranches.has(chat.id);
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
    const row = (
      <ChatRow
        chat={chat}
        editing={editing}
        regenerating={isRegenerating}
        awaitingApproval={awaitingApproval}
        interrupted={interrupted && interrupted.reason !== "stopped" && !awaitingApproval ? (interrupted.reason === "outage" ? "outage" : "closed") : null}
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
      <div key={chat.id}>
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
          <div className={depth < 4 ? "ml-3" : ""}>{kids.map((k) => renderChat(k, depth + 1))}</div>
        )}
      </div>
    );
  };

  const cap = (limit ?? 0) + extra;
  const shown = useMemo(() => (limit && roots.length > cap + 1 ? roots.slice(0, cap) : roots), [limit, roots, cap]);
  // Kept from one render to the next: a click redraws this list, and walking thousands of chats each time was a tenth of it.
  const blocks = useMemo(() => {
    /** The rows a chat takes up: itself and its open branches. */
    const openRows = (c: Chat): number =>
      1 + (collapsedBranches.ids.has(c.id) ? 0 : (childrenByParent[c.id] ?? []).reduce((n, k) => n + openRows(k), 0));
    return blocksOf(shown).map((chats) => ({ chats, rows: chats.reduce((n, c) => n + openRows(c), 0), ids: new Set(chats.map((c) => c.id)) }));
  }, [shown, collapsedBranches.ids, childrenByParent]);
  /** The chat a branch hangs under in this list. */
  const rootOf = (id: string | null): string | null => {
    for (let c = id ? byId(chats, id) : undefined, n = 0; c && n < 1000; c = byId(chats, c.parentChatId!), n++) if (!c.parentChatId || !idSet.has(c.parentChatId)) return c.id;
    return null;
  };
  // The open chat (where Tab lands) and one being renamed are there wherever the list is scrolled.
  const holds = (ids: Set<string>, id: string | null) => { const root = rootOf(id); return root !== null && ids.has(root); };

  const menuLockRoot = menu ? lockRoot(allChats, menu.chatId) : null;
  const menuLockedNow = menuLockRoot !== null && !unlockedLocks.includes(menuLockRoot);
  // The zone the chat runs in (a sub-agent's, else the one that started it): its
  // editor, and a new chat in it (over the API: POST /api/chats {zoneId}).
  const menuChat = menu ? allChats.find((c) => c.id === menu.chatId) : undefined;
  const menuZone = menuChat ? zoneOf(menuChat.zoneId ?? menuChat.initiatedByZoneId) : undefined;

  const hidden = roots.length - shown.length;

  return (
    <div className="flex flex-col gap-px">
      {blocks.map((block, i) => (
        <Block
          key={i}
          rows={block.rows}
          roots={block.chats.length}
          first={i * BLOCK * rowHeight() * useApp.getState().uiPx < window.innerHeight}
          keep={i === Math.ceil(shown.length / BLOCK) - 1 || holds(block.ids, editingId)}
          holds={(id) => holds(block.ids, id)}
        >
          {() => block.chats.map((chat) => renderChat(chat, 0))}
        </Block>
      ))}
      {(hidden > 0 || (extra > 0 && limit && roots.length > limit + 1)) && (
        <button
          data-row=""
          tabIndex={-1}
          onClick={() => setExtra(hidden > 0 ? (step ? extra + step : Infinity) : 0)}
          className={`${SIDEBAR_ROW} text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}
        >
          {hidden > 0 ? `Show ${hidden} more` : "Show less"}
        </button>
      )}

      {lockDialog && (lockDialog.remove
        ? <RemoveLockDialog chatId={lockDialog.chatId} onClose={() => setLockDialog(null)} />
        : <LockDialog chatId={lockDialog.chatId} onClose={() => setLockDialog(null)} />)}
      {deleteDialog}
      {deleteLocked && <DeleteLockedDialog chatId={deleteLocked} onClose={() => setDeleteLocked(null)} />}

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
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
              label: "Rename",
              icon: <Pencil size={14} />,
              onClick: () => {
                const chat = chats.find((c) => c.id === menu.chatId);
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
              onClick: () => (menuLockedNow ? (setDeleteLocked(menu.chatId), setMenu(null)) : onDelete(menu.chatId)),
              danger: true,
            },
          ]}
          moveRef={moveRef}
        />
      )}
    </div>
  );
}

/** Chats per block. A list of thousands only holds the blocks near the view; see `Block`. */
const BLOCK = 40;
const blocksOf = (chats: Chat[]) => Array.from({ length: Math.ceil(chats.length / BLOCK) }, (_, i) => chats.slice(i * BLOCK, (i + 1) * BLOCK));
/** SIDEBAR_ROW's h-8, or h-10 under a finger. */
const rowHeight = () => (matchMedia("(pointer: coarse)").matches ? 2.5 : 2); // rem

/**
 * A block of rows that exists while it is within a screen of the view, and is an empty box of the same height otherwise.
 * 10,000 chats were 97,000 elements, which made everything from start-up to opening Settings pay for them.
 */
function Block({ rows, roots, first, keep, holds, children }: { rows: number; roots: number; first: boolean; keep: boolean; holds: (id: string | null) => boolean; children: () => React.ReactNode }) {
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
    <div ref={el} className="flex flex-col gap-px" style={there ? undefined : { height: `calc(${rows * rowHeight()}rem + ${roots - 1}px)` }}>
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

/**
 * A mouse press opens the chat as the button goes down, not when it comes up (R17): a click holds the button about
 * 80 ms, so the chat is on screen by the time it would have started drawing. A chat not read yet opens once its
 * messages are in, so it never shows empty first. A press that becomes a drag puts the tiles back as they were.
 */
type Press = { id: string; layout: TabLayout; active: string | null; done?: TabLayout };
let pressed: Press | null = null;
function openOnPress(id: string, open: (id: string) => void) {
  const s = useApp.getState(), p: Press = (pressed = { id, layout: s.tabLayout, active: s.activeChatId });
  const go = () => { if (pressed !== p) return; open(id); p.done = useApp.getState().tabLayout; };
  // Forgotten once the click that ends this press has run (it comes in the same task as the button going up).
  const end = () => { removeEventListener("pointerup", end, true); removeEventListener("pointercancel", end, true); setTimeout(() => { if (pressed === p) pressed = null; }); };
  addEventListener("pointerup", end, true); addEventListener("pointercancel", end, true);
  if (s.messagesByChat[id]) go();
  else void s.loadMessages(id).then(go, () => {});
}
function undoPress() {
  const p = pressed;
  pressed = null;
  // Unless something else has moved the tiles since.
  if (p?.done && useApp.getState().tabLayout === p.done) {
    useApp.getState().updateTabLayout(() => p.layout);
    useApp.setState({ activeChatId: p.active });
  }
}

/** One chat. Memoized on what it shows: a list of hundreds redraws only the rows that changed. */
const ChatRow = memo(function ChatRow({ chat, editing, regenerating, awaitingApproval, interrupted, kids, branchesOpen, subchatZone, tagLinks, lock, on, dragged }: {
  chat: Chat;
  editing: boolean;
  regenerating: boolean;
  awaitingApproval: boolean;
  interrupted: "outage" | "closed" | null;
  kids: number;
  branchesOpen: boolean;
  subchatZone: string | null;
  tagLinks: ChatTagLink[];
  lock: "open" | "locked" | null;
  on: React.RefObject<RowActions>;
  dragged: React.RefObject<boolean>;
}) {
  // One place is marked at a time: with a board in front, that is the board.
  const active = useApp((s) => s.activeChatId === chat.id && !boardOf(focusedGroup(s.tabLayout).active));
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
        if (e.pointerType === "mouse" && !e.ctrlKey && !e.metaKey && !(e.target as Element).closest("button")) openOnPress(chat.id, on.current.onSelect);
        else if (e.pointerType !== "touch" && !s.messagesByChat[chat.id]) void s.loadMessages(chat.id).then(() => warmMarkdown(useApp.getState().messagesByChat[chat.id] ?? []), () => {});
      }}
      onClick={(e) => {
        if (dragged.current) { dragged.current = false; return; }
        if (e.ctrlKey || e.metaKey) void useApp.getState().setActiveChat(chat.id, "right");
        else if (!(pressed?.id === chat.id && pressed.done)) on.current.onSelect(chat.id);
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
      className={`${SIDEBAR_ROW} select-none touch-pan-y narrow:touch-auto ${
        active
          ? "bg-[color-mix(in_srgb,var(--color-accent)_14%,transparent)] text-[var(--color-text)]"
          : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
      }`}
    >
      <div
        // Arrows, Enter and the menu key are the list's (Sidebar's listKeys); a
        // click or a contextmenu event here bubbles to the box's handlers.
        role={editing ? undefined : "button"}
        tabIndex={-1}
        data-row=""
        aria-current={active || undefined}
        onKeyDown={(e) => { if (e.key === "F2" && e.target === e.currentTarget) { e.preventDefault(); on.current.startRename(chat); } }}
        className="flex min-w-0 flex-1 items-center gap-2 self-stretch"
      >
      {editing ? (
        <TitleInput title={chat.title} onDone={(title) => on.current.commitRename(chat, title)} />
      ) : (
        <span className="min-w-0 flex-1 truncate" title={chat.title}>
          {chat.title}
        </span>
      )}
      {regenerating && <Loader2 role="img" aria-label="Working" size={12} className="shrink-0 animate-spin text-[var(--color-accent)]" />}
      {lock && (
        <span role="img" aria-label={lock === "open" ? "Unlocked" : "Locked"} className="shrink-0 text-[var(--color-text-muted)]" title={lock === "open" ? "Unlocked until you lock it or restart" : "Locked"}>
          {lock === "open" ? <LockOpen size={12} /> : <Lock size={12} />}
        </span>
      )}
      {/* A chat the quick assistant started (0.22.2): its tag shows as a bolt, not a dot. */}
      {!editing && tagLinks.some((t) => t.name.toLowerCase() === "quick") && (
        <span role="img" aria-label="Started in the quick assistant" title="Started in the quick assistant" className="shrink-0" data-testid="quick-marker">
          <Zap size={11} className="text-amber-500" />
        </span>
      )}
      {/* Tags as dots, inline, so every row is the same height. */}
      {!editing && tagLinks.some((t) => t.name.toLowerCase() !== "quick") && (
        <span role="img" aria-label={`Tags: ${tagLinks.filter((t) => t.name.toLowerCase() !== "quick").map((t) => t.name).join(", ")}`} className="flex shrink-0 gap-0.5" title={tagLinks.map((t) => t.name).join(", ")}>
          {tagLinks.filter((t) => t.name.toLowerCase() !== "quick").slice(0, 3).map((t) => (
            <span key={t.tagId} className="h-1.5 w-1.5 rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
          ))}
        </span>
      )}
      {/* A tool call waiting on the user in a chat that isn't open. Mostly
          background sub-agents: without a marker here the request is
          invisible until it times out and auto-denies. */}
      {awaitingApproval && (
        <span role="img" aria-label="Waiting for your approval" title="Waiting for your approval" className="shrink-0">
          <ShieldAlert size={13} className="animate-pulse text-amber-500" />
        </span>
      )}
      {/* A run a crash or an outage interrupted (0.22.0): open it to resume. */}
      {interrupted && (
        <span
          role="img"
          aria-label={interrupted === "outage" ? "Stopped on a model error" : "Cut off when MultiZone closed"}
          title={interrupted === "outage"
            ? "Stopped on a model error. Open it to carry on"
            : "Cut off when MultiZone closed. Open it to carry on"}
          className="shrink-0"
        >
          {/* As the card inside: red for a model error, amber for a pause. */}
          {interrupted === "outage" ? <AlertCircle size={13} className="text-[var(--color-danger-ink)]" /> : <PauseCircle size={13} className="text-amber-500" />}
        </span>
      )}
      </div>
      {kids > 0 && (
        <button
          onClick={(e) => { e.stopPropagation(); on.current.toggleBranches(chat.id); }}
          title={branchesOpen ? "Hide branches and sub-agents" : "Show branches and sub-agents"}
          className="flex shrink-0 items-center gap-0.5 rounded px-0.5 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:h-10 coarse:px-2"
        >
          {kids}
          <Disclosure open={branchesOpen} />
        </button>
      )}
      {!editing && <RowMore name={chat.title} onOpen={(e) => on.current.openMenu(e, chat.id, e.currentTarget)} />}
    </div>
  );
});

/**
 * A sidebar row's menu, for whoever doesn't try the right button: there under the pointer, always there on a
 * touchscreen, which has no right button (and a long press is not something anyone finds).
 */
export function RowMore({ name, onOpen }: { name: string; onOpen: (e: React.MouseEvent<HTMLButtonElement>) => void }) {
  return (
    <button
      type="button"
      title="More"
      aria-label={`More for ${name}`}
      onClick={(e) => { e.stopPropagation(); onOpen(e); }}
      className="hidden h-5 w-5 shrink-0 items-center justify-center rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)] group-hover:flex group-focus-within:flex coarse:flex coarse:h-10 coarse:w-10"
    >
      <MoreHorizontal size={15} />
    </button>
  );
}

/** A rename finished by key: the box goes, so the focus goes back to its row. */
export function focusRowAfter(box: Element) {
  const row = box.closest<HTMLElement>("[data-row]");
  setTimeout(() => row?.focus());
}

/** Renaming in place, the old name selected so typing replaces it. `onDone(null)` is Escape. */
function TitleInput({ title, onDone }: { title: string; onDone: (title: string | null) => void }) {
  const [value, setValue] = useState(title);
  return (
    <input
      autoFocus
      value={value}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => onDone(value)}
      aria-label="Chat name"
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === "Escape") focusRowAfter(e.currentTarget);
        if (e.key === "Enter") onDone(value);
        if (e.key === "Escape") { e.stopPropagation(); onDone(null); }
      }}
      onClick={(e) => e.stopPropagation()}
      className="min-w-0 flex-1 rounded bg-[var(--color-bg)] px-1 text-sm ring-1 ring-[var(--color-accent)]"
    />
  );
}

/** The sidebar's right-click menu, for chats and boards. */
export function ContextMenu({
  x,
  y,
  onClose,
  items,
  moveRef,
}: {
  x: number;
  y: number;
  onClose: () => void;
  items: {
    label: string;
    icon?: React.ReactNode;
    onClick: () => void;
    danger?: boolean;
    submenu?: { label: string; icon?: React.ReactNode; onClick: () => void }[];
  }[];
  moveRef?: React.RefObject<HTMLDivElement | null>;
}) {
  // Anchored on the click point and clamped to the window (#12): a right-click
  // near the bottom of a full sidebar used to open a menu whose last entries —
  // Delete among them — were off-screen with no way to scroll to them.
  return (
    <Popover open onClose={onClose} anchorRect={pointRect(x, y)} zIndex={40}
      className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg">
      <div>
        {items.map((item, i) => (
          <div key={i}>
            <button
              onClick={item.onClick}
              className={`flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)] ${
                item.danger ? "text-[var(--color-danger-ink)]" : ""
              }`}
            >
              {item.icon}
              {item.label}
            </button>
            {item.submenu && (
              <div ref={moveRef} className="border-t border-[var(--color-border)] py-0.5">
                {item.submenu.map((sub, j) => (
                  <button
                    key={j}
                    onClick={sub.onClick}
                    className="flex w-full items-center gap-2 px-5 py-1.5 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                  >
                    {sub.icon}
                    {sub.label}
                  </button>
                ))}
              </div>
            )}
          </div>
        ))}
      </div>
    </Popover>
  );
}
