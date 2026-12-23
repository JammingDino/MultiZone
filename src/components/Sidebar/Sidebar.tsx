import { useMemo, useRef, useState } from "react";
import { EmptyState } from "@/components/common/EmptyState";
import { CircleHelp, ChevronRight, FileDown, Flag, FolderOpen, PenLine, NotebookPen, Plus, Settings, Layers, Trash2, Tag as TagIcon, Check, Search, PanelLeftClose, PanelLeftOpen, Zap, Library, MessageSquare, SplitSquareHorizontal , Archive } from "lucide-react";
import { startSideBySide } from "@/components/Home/SideBySide";
import { openEverything } from "@/lib/everything";
import { Popover, pointRect } from "@/components/common/Popover";
import { useApp } from "@/store/app";
import { liveChats, liveProjects } from "@/lib/archive";
import { archiveProject } from "@/lib/archiveActions";
import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/tauri";
import { ChatList, Disclosure, RowMore, SIDEBAR_ROW } from "./ChatList";
import { ChatSearch } from "./ChatSearch";
import { phoneStandalone } from "@/lib/remote/phone";
import { BoardList, importWorkings, newBoard, newNotebook } from "./BoardList";
import { openGoals } from "@/components/Goals/openGoals";
import { reportError } from "@/lib/reportError";
import { phoneNow } from "@/lib/mobileLayout";
import { onPress } from "@/lib/onPress";
import { getZoneIcon } from "@/lib/zoneIcons";
import { setUi, usePersistentSet } from "@/lib/uiState";
import type { Chat, Project } from "@/lib/types";
import { CHROME_ACTIVE, CHROME_OUTLINED, CHROME_QUIET } from "@/lib/chrome";
import { ResizeHandle, usePanelWidth } from "@/components/common/ResizeHandle";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { DeleteProjectDialog } from "@/components/common/ConfirmDelete";

const NO_CHATS: Chat[] = [];

/**
 * `docked`: drawn as a pane of the window's layout (0.21.0), which sizes it and
 * moves it — so it fills its pane, has no handle of its own, and collapsing it
 * closes the pane.
 */
export function Sidebar({ docked = false }: { docked?: boolean } = {}) {
  const {
    chats,
    projects,
    defaultZoneId,
    refreshChats,
    refreshProjects,
    setActiveChat,
    openSettings,
    openZoneLibrary,
    openProjectsPanel,
    sidebarOpen,
    setSidebarOpen,
  } = useApp(
    useShallow((s) => ({
      chats: liveChats(s.chats, s.projects),
      projects: liveProjects(s.projects),
      defaultZoneId: s.defaultZoneId,
      refreshChats: s.refreshChats,
      refreshProjects: s.refreshProjects,
      setActiveChat: s.setActiveChat,
      openSettings: s.openSettings,
      openZoneLibrary: s.openZoneLibrary,
      openProjectsPanel: s.openProjectsPanel,
      sidebarOpen: s.sidebarOpen,
      setSidebarOpen: s.setSidebarOpen,
    })),
  );
  const triggerNewChat = useApp((s) => s.triggerNewChat);
  const focusChatSearch = useApp((s) => s.focusChatSearch);
  const tagBtnRef = useRef<HTMLButtonElement>(null);
  const [tagMenuOpen, setTagMenuOpen] = useState(false);
  const [editingBoard, setEditingBoard] = useState<string | null>(null);

  // Which project folders are collapsed persists across sessions (ui.* key) so
  // the layout is restored. Sidebar open/closed now lives in the store (so a
  // global shortcut can toggle it) but persists under the same key.
  const collapsed = usePersistentSet("collapsedProjects");
  const [projectMenu, setProjectMenu] = useState<{ projectId: string; x: number; y: number } | null>(null);
  const [deleteConfirm, setDeleteConfirm] = useState<Project | null>(null);
  // While a message search is running its results take the chat list's place —
  // the question is "which chat was that in", so the answer belongs where the
  // chats normally are (0.15.0).
  const [searching, setSearching] = useState(false);

  // Tag filtering: a chat matches when no filter is set, or it carries any of
  // the selected tags (union). Built from the flat chat↔tag link list.
  const tags = useApp((s) => s.tags);
  const chatTagLinks = useApp((s) => s.chatTagLinks);
  // In the `ui` row so the API can set it; a tag deleted since is dropped.
  const tagFilterSet = usePersistentSet("sidebarTagFilter");
  const tagFilter = useMemo(
    () => new Set(tags.filter((t) => tagFilterSet.ids.has(t.id)).map((t) => t.id)),
    [tags, tagFilterSet.ids],
  );
  const tagIdsByChat = useMemo(() => {
    const m: Record<string, Set<string>> = {};
    for (const l of chatTagLinks) (m[l.chatId] ??= new Set()).add(l.tagId);
    return m;
  }, [chatTagLinks]);
  // Every list in one pass over the chats ("" holds the ungrouped), and only when they change: a pass per project on each
  // click was most of a frame with 10,000 chats, and a new array each time redrew every row.
  const chatsByProject = useMemo(() => {
    const m = new Map<string, Chat[]>();
    for (const c of chats) {
      if (tagFilter.size > 0 && ![...tagFilter].some((tid) => tagIdsByChat[c.id]?.has(tid))) continue;
      const list = m.get(c.projectId ?? "");
      if (list) list.push(c);
      else m.set(c.projectId ?? "", [c]);
    }
    return m;
  }, [chats, tagFilter, tagIdsByChat]);
  const toggleTagFilter = tagFilterSet.toggle;

  async function onNewChat(projectId?: string) {
    triggerNewChat(projectId ?? null);
    await setActiveChat(null);
  }

  function openProjectMenu(e: React.MouseEvent, projectId: string) {
    e.preventDefault();
    e.stopPropagation();
    setProjectMenu({ projectId, x: e.clientX, y: e.clientY });
  }

  async function confirmDeleteProject(deleteChats: boolean) {
    if (!deleteConfirm) return;
    const project = deleteConfirm;
    setDeleteConfirm(null);
    await api.deleteProject(project.id, deleteChats);
    await refreshProjects();
    // Closes the tabs of any chats that went with it (see `refreshChats`).
    await refreshChats();
  }

  const chatLimit = useApp((s) => s.appSettings.sidebarChatLimit);
  const ungroupedChats = chatsByProject.get("") ?? NO_CHATS;
  const filtering = tagFilter.size > 0;

  // The expanded width is the user's (0.17.10). On a phone the sidebar is a
  // drawer capped by the viewport, so the handle is left out there.
  const narrow = useIsNarrow();
  const size = usePanelWidth("sidebarWidth", 288, 200);

  // One footer for both states, so the collapsed rail and the open sidebar put
  // Zones and Settings in exactly the same place (0.18.1): collapsing hides
  // the labels and moves nothing.
  const footer = (
    <div className="mt-auto flex shrink-0 flex-col gap-0.5 border-t border-[var(--color-border)] p-2">
      {/* Everything you have made, searched and asked across (moved here from the home screen's links); then work that runs on its own; then the app's own places. */}
      <RailButton icon={<Library size={16} />} label="Everything" open={sidebarOpen} onClick={() => { if (phoneNow()) setSidebarOpen(false); openEverything(); }} />
      <RailButton icon={<Flag size={16} />} label="Goals" open={sidebarOpen} onClick={() => { if (phoneNow()) setSidebarOpen(false); openGoals(); }} />
      {!phoneStandalone() && <RailButton icon={<Zap size={16} />} label="Automations" open={sidebarOpen} onClick={() => { useApp.setState({ settingsTab: "automations" }); openSettings(); }} />}
      <RailButton icon={<Layers size={16} />} label="Zones" open={sidebarOpen} onClick={() => openZoneLibrary()} />
      <RailButton icon={<Settings size={16} />} label="Settings" open={sidebarOpen} onClick={openSettings} />
      <RailButton icon={<CircleHelp size={16} />} label="Help" open={sidebarOpen} onClick={() => { if (phoneNow()) setSidebarOpen(false); useApp.getState().openHelp(); }} />
    </div>
  );

  // Both states render this same <aside>, so React keeps one element and its
  // width animates each way (0.18.1). Closing used to snap: the rail dropped
  // the transition class, and a width change without one does not animate.
  const asideClass = `relative flex h-full flex-shrink-0 flex-col overflow-hidden border-r border-[var(--color-border)] bg-[var(--color-panel)] ${
    size.dragging ? "" : "transition-[width] duration-200 ease-in-out"
  }`;

  if (!sidebarOpen && !docked) {
    return (
      <aside className={asideClass} style={{ width: "3rem" }}>
        <div className="flex h-12 w-full shrink-0 items-center border-b border-[var(--color-border)] pl-[0.5625rem]">
          <button onClick={() => setSidebarOpen(true)} title="Expand sidebar" className={`rounded-md p-1.5 ${CHROME_QUIET}`}>
            <PanelLeftOpen size={16} />
          </button>
        </div>
        <div className="flex flex-col gap-2 p-2">
          <RailButton
            icon={<Plus size={16} />}
            label="New chat"
            open={false}
              onClick={() => onNewChat()}
          />
          <RailButton icon={<SplitSquareHorizontal size={16} />} label="Side by side: ask two models the same thing" open={false} onClick={startSideBySide} />
          <RailButton icon={<PenLine size={16} />} label="New board" open={false} makes onClick={() => void newBoard()} />
          <RailButton icon={<Search size={16} />} label="Search chats" open={false} onClick={focusChatSearch} />
        </div>
        {footer}
      </aside>
    );
  }

  // Every tag in one list, from a button beside the search box. The strip it
  // replaces scrolled sideways under a hidden scrollbar, so past the fourth tag
  // the rest were effectively unreachable.
  const tagButton = tags.length > 0 && (
    <>
      <button
        ref={tagBtnRef}
        onClick={() => setTagMenuOpen((v) => !v)}
        title={filtering ? `Filtering by ${tagFilter.size} tag${tagFilter.size === 1 ? "" : "s"}` : "Filter by tag"}
        className={`relative flex h-8 w-8 coarse:h-10 coarse:w-10 shrink-0 items-center justify-center rounded-md ${
          filtering || tagMenuOpen ? CHROME_ACTIVE : CHROME_OUTLINED
        }`}
      >
        <TagIcon size={14} />
        {filtering && (
          <span className="absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-full bg-[var(--color-accent-fill)] px-0.5 text-2xs text-[var(--color-on-accent)]">
            {tagFilter.size}
          </span>
        )}
      </button>
      <Popover
        open={tagMenuOpen}
        onClose={() => setTagMenuOpen(false)}
        anchorRef={tagBtnRef}
        zIndex={40}
        className="max-h-80 w-56 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div className="flex items-center justify-between px-3 pb-1 pt-0.5 text-2xs font-medium text-[var(--color-text-muted)]">
          Filter by tag
          {filtering && (
            <button onClick={() => setUi("sidebarTagFilter", [])} className="normal-case tracking-normal hover:text-[var(--color-text)]">
              Clear
            </button>
          )}
        </div>
        {tags.map((t) => (
          <button
            key={t.id}
            onClick={() => toggleTagFilter(t.id)}
            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
          >
            <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
            <span className="min-w-0 flex-1 truncate">{t.name}</span>
            {tagFilter.has(t.id) && <Check size={13} className="shrink-0 text-[var(--color-accent)]" />}
          </button>
        ))}
      </Popover>
    </>
  );

  return (
    <aside
      className={docked ? "relative flex h-full w-full flex-col overflow-hidden bg-[var(--color-panel)]" : asideClass}
      style={docked ? undefined : { width: narrow ? 288 : size.width }}
    >
      {!narrow && !docked && (
        <ResizeHandle
          side="right"
          width={size.width}
          onResize={size.set}
          onDragging={size.setDragging}
          onReset={size.reset}
          label="Resize sidebar"
        />
      )}
      {/* Docked, the pane's tab names it and its menu closes it, and the
          title bar already says MultiZone (0.21.0): no header of its own. */}
      {!docked && (
        <div className="flex h-12 shrink-0 items-center justify-between border-b border-[var(--color-border)] pl-4 pr-2">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <Layers size={16} className="text-[var(--color-accent)]" />
            MultiZone
          </div>
          <button onClick={() => setSidebarOpen(false)} className={`rounded-md p-1.5 ${CHROME_QUIET}`} title="Collapse sidebar">
            <PanelLeftClose size={16} />
          </button>
        </div>
      )}

      {/* New chat and Search: the same height, the same outline, one above the
          other — the rail's two buttons in the same order. */}
      <div className="@container grid shrink-0 grid-cols-[1fr_1fr_auto_auto] gap-1.5 p-2 pb-2">
        <button
          {...onPress(() => void onNewChat())}
          className="flex h-8 coarse:h-10 min-w-0 w-full items-center justify-center gap-1 whitespace-nowrap @[12rem]:justify-start rounded-md border border-[var(--color-border)] px-1.5 text-sm text-[var(--color-text)] transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="New chat"
          aria-label="New chat"
        >
          <Plus size={15} className="shrink-0" />
          <span className="hidden min-w-0 truncate @[12rem]:inline"><span className="@[17rem]:hidden">Chat</span><span className="hidden @[17rem]:inline">New chat</span></span>
        </button>
        <button
          onClick={() => void newBoard().then(() => { if (phoneNow()) setSidebarOpen(false); }, reportError("Couldn't make the board"))}
          className="flex h-8 coarse:h-10 min-w-0 w-full items-center justify-center gap-1 whitespace-nowrap @[12rem]:justify-start rounded-md border border-[var(--color-border)] px-1.5 text-sm text-[var(--color-text)] transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="New board: draw, sketch, mark up PDFs"
          aria-label="New board"
        >
          <PenLine size={15} className="shrink-0" />
          <span className="hidden min-w-0 truncate @[12rem]:inline"><span className="@[17rem]:hidden">Board</span><span className="hidden @[17rem]:inline">New board</span></span>
        </button>
        <button
          onClick={() => { startSideBySide(); if (phoneNow()) setSidebarOpen(false); }}
          className="flex h-8 coarse:h-10 coarse:min-w-10 items-center justify-center rounded-md border border-[var(--color-border)] px-1.5 text-sm text-[var(--color-text)] transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="Side by side: ask two models the same thing"
          aria-label="Side by side"
        >
          <SplitSquareHorizontal size={15} className="shrink-0" />
        </button>
        <button
          onClick={() => void newNotebook().then(() => { if (phoneNow()) setSidebarOpen(false); }, reportError("Couldn't start the notebook"))}
          className="flex h-8 coarse:h-10 items-center gap-1.5 whitespace-nowrap rounded-md border border-[var(--color-border)] px-1.5 text-sm text-[var(--color-text)] transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="New notebook: record a meeting, get a transcript and write-up on a board"
          aria-label="New notebook"
        >
          <NotebookPen size={15} className="shrink-0" />
          <span className="hidden @[20rem]:inline">Notebook</span>
        </button>
      </div>

      <ChatSearch onActiveChange={setSearching} trailing={tagButton || undefined} />

      {/* Chat list with project folders. Hidden outright while a search is
          running — the results took its place rather than filtering it. */}
      <div
        className={`flex-1 overflow-y-auto px-2 pb-2 ${searching ? "hidden" : ""}`}
        // One Tab stop for the whole list, landing on the open chat.
        tabIndex={0}
        aria-label="Projects and chats"
        onFocus={(e) => {
          if (e.target !== e.currentTarget || e.currentTarget.contains(e.relatedTarget as Node | null)) return;
          const rows = e.currentTarget.querySelectorAll<HTMLElement>("[data-row]");
          (e.currentTarget.querySelector<HTMLElement>("[data-row][aria-current]") ?? rows[0])?.focus();
        }}
        onKeyDown={listKeys}
      >
        <SectionLabel
          label="Projects"
          action={
            <button onClick={() => openProjectsPanel("__new__")} title="New project" className={`rounded p-0.5 coarse:p-3 ${CHROME_QUIET}`}>
              <Plus size={13} />
            </button>
          }
        />
        {projects.length === 0 && !filtering && (
          <EmptyLine text="Chats that share a folder and what they know." action="New project" onClick={() => openProjectsPanel("__new__")} />
        )}
        {projects.map((project) => {
          const projectChats = chatsByProject.get(project.id) ?? NO_CHATS;
          // While a tag filter is active, hide projects with no matching chats.
          if (filtering && projectChats.length === 0) return null;
          const isOpen = !collapsed.has(project.id) || filtering;
          const color = project.accentColor ?? "var(--color-accent)";
          const ProjectIcon = getZoneIcon(project.icon);
          return (
            <div key={project.id}>
              <ProjectFolderHeader
                project={project}
                chatCount={projectChats.filter((c) => !c.initiatedByZoneId).length /* as its page counts them */}
                isOpen={isOpen}
                onToggle={() => collapsed.toggle(project.id)}
                onNewChat={() => onNewChat(project.id)}
                onContextMenu={(e) => openProjectMenu(e, project.id)}
                color={color}
                ProjectIcon={ProjectIcon}
              />
              {/* A project shows its five latest chats; the rest are a click
                  away, so a busy project no longer pushes every other one off
                  the screen. */}
              {isOpen && projectChats.length > 0 && (
                <div className="pl-6">
                  <ChatList
                    chats={projectChats}
                    onSelect={(id) => setActiveChat(id)}
                    projectId={project.id}
                    limit={filtering ? undefined : 5}
                  />
                </div>
              )}
              {isOpen && projectChats.length === 0 && (
                <div className="pl-6"><EmptyLine text="No chats yet." action="New chat" onClick={() => void onNewChat(project.id)} /></div>
              )}
            </div>
          );
        })}

        {!filtering && (
          <>
            <SectionLabel
              label="Boards"
              open={!collapsed.has("__boards")}
              onToggle={() => collapsed.toggle("__boards")}
              action={
                <span className="flex items-center gap-0.5">
                {!phoneStandalone() && <button onClick={() => void importWorkings().catch(reportError("Couldn't import the board"))} title="Import a Workings board (.dpo)" aria-label="Import a Workings board" className={`rounded p-0.5 coarse:p-3 ${CHROME_QUIET}`}>
                  <FileDown size={13} />
                </button>}
                <button onClick={() => void newBoard().then(setEditingBoard, () => undefined)} title="New board" aria-label="New board" className={`rounded p-0.5 coarse:p-3 ${CHROME_QUIET}`}>
                  <Plus size={13} />
                </button>
                </span>
              }
            />
            {!collapsed.has("__boards") && <BoardList editingId={editingBoard} setEditingId={setEditingBoard} limit={5} />}
          </>
        )}

        {ungroupedChats.length > 0 && (
          <>
            {/* Always labelled: the Projects heading is always there, so an
                unlabelled list reads as the projects' own. */}
            <SectionLabel label="Chats" />
            <ChatList
              chats={ungroupedChats}
              onSelect={(id) => setActiveChat(id)}
              projectId={null}
              limit={filtering || !(chatLimit > 0) ? undefined : Math.floor(chatLimit)}
              step={500}
            />
          </>
        )}

        {chats.length === 0 && projects.length === 0 && (
          <EmptyState icon={<MessageSquare size={16} />} title="No chats yet">
            Start one with New chat.
          </EmptyState>
        )}

        {filtering && chatsByProject.size === 0 && (
          <EmptyState icon={<Search size={16} />} title="No chats match">
            Try another tag.
          </EmptyState>
        )}
      </div>

      {footer}

      {/* Project right-click menu */}
      {projectMenu && (
        <Popover
          open
          onClose={() => setProjectMenu(null)}
          anchorRect={pointRect(projectMenu.x, projectMenu.y)}
          zIndex={40}
          className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
        >
          <div>
            <button
              onClick={() => { setProjectMenu(null); onNewChat(projectMenu.projectId); }}
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
            >
              <Plus size={14} /> New chat
            </button>
            <button
              {...onPress(() => { const id = projectMenu.projectId; setProjectMenu(null); openProjectsPanel(id); })}
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
            >
              <FolderOpen size={14} /> Open project
            </button>
            <div className="my-0.5 border-t border-[var(--color-border)]" />
            <button
              onClick={() => {
                const project = projects.find((p) => p.id === projectMenu.projectId);
                setProjectMenu(null);
                if (project) archiveProject(project);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
            >
              <Archive size={14} /> Archive project
            </button>
            <button
              onClick={() => {
                const project = projects.find((p) => p.id === projectMenu.projectId) ?? null;
                setProjectMenu(null);
                setDeleteConfirm(project);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm text-[var(--color-danger-ink)] hover:bg-[var(--color-panel-hover)]"
            >
              <Trash2 size={14} /> Delete project
            </button>
          </div>
        </Popover>
      )}

      {/* Delete-project confirmation: keep chats (out of the project) or delete all */}
      {deleteConfirm && (
        <DeleteProjectDialog
          project={deleteConfirm}
          chats={useApp.getState().chats} // deleting takes its archived chats too
          onKeepChats={() => confirmDeleteProject(false)}
          onDeleteChats={() => confirmDeleteProject(true)}
          onCancel={() => setDeleteConfirm(null)}
        />
      )}

    </aside>
  );
}

function ProjectFolderHeader({
  project,
  chatCount,
  isOpen,
  onToggle,
  onNewChat,
  onContextMenu,
  color,
  ProjectIcon,
}: {
  project: Project;
  chatCount: number;
  isOpen: boolean;
  onToggle: () => void;
  onNewChat: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
  color: string;
  ProjectIcon: React.ComponentType<{ size?: number; color?: string }>;
}) {
  // The same row as a chat (0.18.1) — height, size, trailing chevron — with
  // the project's swatch where a chat has nothing. `min-w-0` on the name so a
  // long one truncates instead of pushing the controls off the edge (#12).
  return (
    // The box takes the pointer; the button inside is what the keyboard reaches,
    // so "New chat in this project" sits beside it, not in it (5 Dec).
    <div
      data-row-box=""
      {...onPress(onToggle)}
      onContextMenu={onContextMenu}
      className={`${SIDEBAR_ROW} font-medium text-[var(--color-text)] hover:bg-[var(--color-panel-hover)]`}
    >
      <div role="button" tabIndex={-1} data-row="" aria-expanded={isOpen} className="flex min-w-0 flex-1 items-center gap-2 self-stretch">
        <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded" style={{ background: color }}>
          <ProjectIcon size={10} color="white" />
        </span>
        <span className="min-w-0 flex-1 truncate" title={project.name}>
          {project.name}
        </span>
        {chatCount > 0 && (
          <span className="shrink-0 text-2xs font-normal text-[var(--color-text-muted)] group-hover:hidden group-focus-within:hidden">{chatCount}</span>
        )}
      </div>
      <button
        onClick={(e) => { e.stopPropagation(); onNewChat(); }}
        title="New chat in this project"
        className={`hidden shrink-0 rounded p-0.5 group-hover:block group-focus-within:block coarse:block coarse:p-3 ${CHROME_QUIET}`}
      >
        <Plus size={13} />
      </button>
      <RowMore name={project.name} onOpen={onContextMenu} />
      <span className="text-[var(--color-text-muted)]">
        <Disclosure open={isOpen} />
      </span>
    </div>
  );
}

/**
 * The chat list from the keyboard: up and down the rows (projects, chats,
 * "show more"), Enter or Space to open one, Right and Left to open and close
 * a project, the menu key or Shift+F10 for its right-click menu.
 */
function listKeys(e: React.KeyboardEvent<HTMLElement>) {
  const target = e.target as HTMLElement;
  const row = target.closest<HTMLElement>("[data-row]");
  if (!row || e.altKey || e.ctrlKey || e.metaKey || target.matches("input, textarea")) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("[data-row]")];
  const go = (i: number) => {
    e.preventDefault();
    rows[Math.max(0, Math.min(rows.length - 1, i))]?.focus();
  };
  const i = rows.indexOf(row);
  const expanded = row.getAttribute("aria-expanded");
  if (e.key === "ArrowDown") return go(i + 1);
  if (e.key === "ArrowUp") return go(i - 1);
  if (e.key === "Home") return go(0);
  if (e.key === "End") return go(rows.length - 1);
  if (target !== row) return;
  if (e.key === "Enter" || e.key === " " || (e.key === "ArrowRight" && expanded === "false") || (e.key === "ArrowLeft" && expanded === "true")) {
    e.preventDefault();
    row.click();
  } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
    e.preventDefault();
    const r = row.getBoundingClientRect();
    row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 24, clientY: r.bottom }));
  }
}

/** What an empty part of the list is for, and the one thing to press. */
function EmptyLine({ text, action, onClick }: { text: string; action: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick}
      className="w-full px-2 py-1 coarse:min-h-11 text-left text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
      {text} <span className="text-[var(--color-accent)]">{action}</span>
    </button>
  );
}

/** A quiet heading over a part of the list, with an optional action on the right. */
function SectionLabel({ label, action, open, onToggle }: { label: string; action?: React.ReactNode; open?: boolean; onToggle?: () => void }) {
  return (
    <div className="flex h-7 coarse:h-10 items-center justify-between px-2 pt-1 text-2xs font-medium text-[var(--color-text-muted)]">
      {onToggle ? (
        <button type="button" onClick={onToggle} aria-expanded={open} className="flex items-center gap-0.5 hover:text-[var(--color-text)] coarse:h-10">
          <ChevronRight size={11} className={open ? "rotate-90" : ""} />
          {label}
        </button>
      ) : label}
      {action}
    </div>
  );
}

/**
 * A rail or footer control. Open, it is an icon and a label; collapsed, the
 * same icon in the same place, with the label as its tooltip.
 */
function RailButton({
  icon, label, open, onClick, makes,
}: {
  icon: React.ReactNode; label: string; open: boolean; onClick: () => void;
  /** It makes something, so it waits for the whole click: a press can still be slid off. */
  makes?: boolean;
}) {
  return (
    <button
      {...(makes ? { onClick } : onPress(onClick))}
      title={label}
      className={`flex h-8 coarse:h-10 shrink-0 items-center gap-2 rounded-md text-sm ${CHROME_QUIET} ${
        open ? "w-full px-2" : "w-8 justify-center"
      }`}
    >
      {icon}
      {open && label}
    </button>
  );
}

