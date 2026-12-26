import { useCallback, useEffect, useMemo, useRef, useState, useLayoutEffect } from "react";
import { EmptyState } from "@/components/common/EmptyState";
import { ChevronRight, Flag, Folder, FolderOpen, PenLine, NotebookPen, Plus, Settings, Layers, Trash2, Tag as TagIcon, Check, Search, X, Zap, Library, MessageSquare, SplitSquareHorizontal, Archive } from "lucide-react";
import { startSideBySide } from "@/components/Home/SideBySide";
import { openEverything } from "@/lib/everything";
import { Popover, menuPoint } from "@/components/common/Popover";
import { useApp } from "@/store/app";
import { goneChats, liveChats, liveProjects } from "@/lib/archive";
import { archiveProject, deleteProject } from "@/lib/archiveActions";
import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/tauri";
import { ChatList } from "./ChatList";
import { ContextMenu, RowMore, SIDEBAR_ROW, ShowMore, rowTone, useMarks } from "./rows";
import { BoardTiles } from "./BoardTiles";
import { ChatSearch } from "./ChatSearch";
import { phoneStandalone } from "@/lib/remote/phone";
import { newBoard, newNotebook } from "./BoardList";
import { useGoalsWaiting } from "@/lib/goalsWaiting";
import { openGoals } from "@/components/Goals/openGoals";
import { reportError } from "@/lib/reportError";
import { phoneNow } from "@/lib/mobileLayout";
import { onPress } from "@/lib/onPress";
import { setUi, usePersistentChoice, usePersistentSet } from "@/lib/uiState";
import { HEADINGS, boardRow, byProject, chatTree, holdStill, mix, pinsFirst, projectOpen, projectSections, recentSections, type SideRow, type SideSection } from "@/lib/sideList";
import { EVERYTHING_TAB, SETTINGS_TAB, boardOf, chatOf, focusedGroup, goalOf } from "@/lib/tabLayout";
import { byId } from "@/lib/byId";
import { usePoll } from "@/lib/usePoll";
import type { Board, Chat, Project } from "@/lib/types";
import { DeleteProjectDialog } from "@/components/common/ConfirmDelete";
import { ErrorToasts } from "@/components/common/ErrorToasts";

const NO_BOARDS: Board[] = [];
const TABS = ["recent", "projects", "boards"] as const;
type SideTab = (typeof TABS)[number];
const TAB_NAMES: Record<SideTab, string> = { recent: "Recent", projects: "Projects", boards: "Boards" };
/** A press on a tab opens it and nothing else, so what was asked for before this sidebar was there is told by this. */
let searchAsked = 0;

/**
 * The sidebar (docs/designs/sidebar.md): what you make at the top, then your work in one of three lists, then the app's
 * places along the foot. It fills its pane, or the phone's drawer, which size and move it.
 */
export function Sidebar() {
  const {
    allChats,
    allProjects,
    refreshChats,
    refreshProjects,
    setActiveChat,
    openSettings,
    openZoneLibrary,
    openProjectsPanel,
    setSidebarOpen,
  } = useApp(
    useShallow((s) => ({
      allChats: s.chats,
      allProjects: s.projects,
      refreshChats: s.refreshChats,
      refreshProjects: s.refreshProjects,
      setActiveChat: s.setActiveChat,
      openSettings: s.openSettings,
      openZoneLibrary: s.openZoneLibrary,
      openProjectsPanel: s.openProjectsPanel,
      setSidebarOpen: s.setSidebarOpen,
    })),
  );
  const triggerNewChat = useApp((s) => s.triggerNewChat);
  // Archived ones are out of the lists, except while one is writing or waits for the user: that must not go unseen (as on Home).
  const busyGone = useApp((s) => {
    const gone = goneChats(s.chats, s.projects);
    if (!gone.size) return "";
    const busy = [...Object.keys(s.streamingByChat), ...Object.keys(s.pendingApprovalByChat).filter((id) => s.pendingApprovalByChat[id]?.length), ...Object.keys(s.questionsByChat).filter((id) => s.questionsByChat[id]?.length)];
    return [...new Set(busy.filter((id) => gone.has(id)))].sort().join("\n");
  });
  const projects = liveProjects(allProjects);
  const chats = useMemo(() => {
    const live = liveChats(allChats, allProjects), busy = new Set(busyGone.split("\n"));
    if (!busyGone) return live;
    const gone = goneChats(allChats, allProjects);
    return allChats.filter((c) => !gone.has(c.id) || busy.has(c.id));
  }, [allChats, allProjects, busyGone]);
  const tagBtnRef = useRef<HTMLButtonElement>(null);
  const [tagMenuOpen, setTagMenuOpen] = useState(false);

  // The tab, and what the user folded and unfolded, are in the `ui` row: they come back after a restart, and the API sets them.
  const [tab, setTab] = usePersistentChoice<SideTab>("sidebarTab", "recent", TABS);
  const folded = usePersistentSet("collapsedProjects");
  const opened = usePersistentSet("openProjects");
  const [projectMenu, setProjectMenu] = useState<{ projectId: string; x: number; y: number } | null>(null);
  const [deleteConfirm, setDeleteConfirm] = useState<Project | null>(null);
  // The search field takes the tabs' place while it is open; once there are words in it, its results take the list's (0.15.0).
  const [searchOpen, setSearchOpen] = useState(false);
  const [searching, setSearching] = useState(false);
  const searchNonce = useApp((s) => s.focusChatSearchNonce);
  useLayoutEffect(() => { // in the same commit as what asked for it, so the first letters are the box's
    if (searchNonce === searchAsked) return;
    searchAsked = searchNonce;
    setSearchOpen(true);
  }, [searchNonce]);
  const searchBtn = useRef<HTMLButtonElement>(null);
  const closeSearch = useCallback((left?: boolean) => { setSearchOpen(false); setSearching(false); if (!left) requestAnimationFrame(() => searchBtn.current?.focus()); }, []);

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
  const filtering = tagFilter.size > 0;
  const boards = useApp((s) => (filtering ? NO_BOARDS : s.boards)); // a board has no tags
  const now = useToday();
  // One pass over the chats, and only when they change: a pass per project on each click was most of a frame with 10,000 chats.
  const listed = useMemo(
    () => (filtering ? chats.filter((c) => [...tagFilter].some((tid) => tagIdsByChat[c.id]?.has(tid))) : chats),
    [chats, filtering, tagFilter, tagIdsByChat],
  );
  const { live, kids } = useMemo((): { live: SideSection[]; kids: Record<string, Chat[]> } => {
    if (tab === "boards") return { live: [{ id: "boards", rows: pinsFirst(boards.map(boardRow)) }], kids: {} };
    if (tab === "recent") {
      const { roots, kids } = chatTree(listed, true);
      return { live: recentSections(mix(roots, boards), now), kids };
    }
    // In its project, a branch hangs under its chat only when both are in it.
    const parts = new Map<string, Chat[]>(), roots: Chat[] = [], kids: Record<string, Chat[]> = {};
    for (const c of listed) (parts.get(c.projectId ?? "") ?? parts.set(c.projectId ?? "", []).get(c.projectId ?? "")!).push(c);
    for (const part of parts.values()) { const t = chatTree(part); roots.push(...t.roots); Object.assign(kids, t.kids); }
    const all = mix(roots, boards), rows = byProject(all), there = new Set(projects.map((p) => p.id));
    // An archived project has no row here, so what shows of it (a chat still writing, a board) stands with the rest.
    const loose = all.filter((r) => !r.projectId || !there.has(r.projectId));
    const known = projectSections(projects, rows).filter((p) => !filtering || p.rows.length > 0); // a tag filter hides projects with no matching chats
    return { live: [...known, { id: "", rows: loose }].map((s) => ({ ...s, rows: pinsFirst(s.rows) })), kids };
  }, [tab, listed, boards, projects, filtering, now]);
  // The project of what is in front, or the one it was last: opening a chat that is in none folds nothing away. Asked only
  // where it shows, so opening a chat from Recent doesn't go through the whole list again.
  const inFront = useApp((s) => {
    if (tab !== "projects") return null;
    const front = focusedGroup(s.tabLayout).active, chat = chatOf(front), board = boardOf(front);
    return (chat ? byId(s.chats, chat) : board ? s.boards.find((b) => b.id === board) : undefined)?.projectId ?? null;
  });
  const { sections, current, over, letGo } = useStill(tab, live, inFront ?? null);
  const toggleTagFilter = tagFilterSet.toggle;

  async function onNewChat(projectId?: string) {
    triggerNewChat(projectId ?? null);
    await setActiveChat(null);
  }

  function openProjectMenu(e: React.MouseEvent, projectId: string) {
    e.preventDefault();
    e.stopPropagation();
    setProjectMenu({ projectId, ...menuPoint(e) });
  }

  async function confirmDeleteProject(deleteChats: boolean) {
    if (!deleteConfirm) return;
    const project = deleteConfirm;
    setDeleteConfirm(null);
    // Closes the tabs of any chats that went with it (see `refreshChats`).
    await deleteProject(project, deleteChats);
    await refreshProjects();
  }

  const chatLimit = useApp((s) => s.appSettings.sidebarChatLimit);
  const [extra, setExtra] = useState(0);
  const cap = chatLimit > 0 && !filtering ? Math.floor(chatLimit) + extra : Infinity;

  // The place in front, marked as a chat's row is.
  const place = useApp((s) => {
    const front = focusedGroup(s.tabLayout).active;
    return goalOf(front) ? "Goals" : front === EVERYTHING_TAB ? "Everything" : front !== SETTINGS_TAB ? "" : s.settingsTab === "automations" ? "Automations" : "Settings";
  });
  const goalsWaiting = useGoalsWaiting().length;
  const foot = (icon: React.ReactNode, label: string, run: () => void, waits = 0) => (
    <button {...onPress(run)} title={waits ? `${label}: ${waits} waiting for you` : label} aria-label={waits ? `${label}, ${waits} waiting for you` : undefined} aria-current={place === label || undefined}
      className={`flex min-w-0 flex-col items-center gap-[3px] rounded-lg px-0.5 py-1.5 text-[0.625rem] @[17rem]:text-2xs transition-colors coarse:min-h-11 coarse:flex-auto ${place === label ? rowTone(true) : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}>
      <span className="relative">
        {icon}
        {waits > 0 && <span className="absolute -right-1 -top-0.5 h-[7px] w-[7px] rounded-full bg-amber-500" />}
      </span>
      {label}
    </button>
  );
  const away = () => { if (phoneNow()) setSidebarOpen(false); };

  // Every tag in one list, from a button beside the search box. The strip it
  // replaces scrolled sideways under a hidden scrollbar, so past the fourth tag
  // the rest were effectively unreachable.
  const tagButton = tags.length > 0 && (
    <>
      <button
        ref={tagBtnRef}
        onClick={() => setTagMenuOpen((v) => !v)}
        title={filtering ? `Filtering by ${tagFilter.size} tag${tagFilter.size === 1 ? "" : "s"}` : "Filter by tag"}
        aria-label={filtering ? `Filter by tag, ${tagFilter.size} on` : "Filter by tag"}
        aria-haspopup="menu"
        aria-expanded={tagMenuOpen}
        className={`relative ${SQUARE} ${filtering || tagMenuOpen ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)]"}`}
      >
        <TagIcon size={15} />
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
            <button aria-label="Clear the tag filter" onClick={() => setUi("sidebarTagFilter", [])} className="normal-case tracking-normal hover:text-[var(--color-text)]">
              Clear
            </button>
          )}
        </div>
        <div role="menu" aria-label="Filter by tag">
        {tags.map((t) => (
          <button
            key={t.id}
            role="menuitemcheckbox"
            aria-checked={tagFilter.has(t.id)}
            onClick={() => toggleTagFilter(t.id)}
            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
          >
            <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
            <span className="min-w-0 flex-1 truncate">{t.name}</span>
            {tagFilter.has(t.id) && <Check size={13} className="shrink-0 text-[var(--color-accent)]" />}
          </button>
        ))}
        </div>
      </Popover>
    </>
  );

  const newChat = (projectId?: string) => { void onNewChat(projectId); };
  const inMenu = (label: string, icon: React.ReactNode, run: (p: Project) => void) => ({
    label, icon, onClick: () => { const p = byId(projects, projectMenu?.projectId); setProjectMenu(null); if (p) run(p); },
  });
  const list = (rows: SideRow[], mark: "project" | "board" | "none", limit?: number) => (
    <ChatList rows={rows} kids={kids} mark={mark} now={now} limit={limit} onSelect={setActiveChat} />
  );
  let left = cap;
  const tagNames = tags.filter((t) => tagFilter.has(t.id)).map((t) => t.name).join(", ");

  return (
    <aside className="@container relative flex h-full w-full flex-col overflow-hidden bg-[var(--color-panel)]">
      {/* With large text on a phone the four don't fit one row: "New chat" takes one of its own. */}
      <div className="grid shrink-0 grid-cols-[1fr_auto_auto_auto] gap-1.5 px-2 pb-[1.0625rem] pt-2.5 coarse:@max-[17rem]:grid-cols-3">
        <button {...onPress(() => newChat())} aria-label="New chat"
          className="flex h-[2.125rem] min-w-0 items-center justify-center gap-[7px] rounded-lg border border-transparent bg-[var(--color-accent-fill)] px-2 text-sm font-semibold text-[var(--color-on-accent)] transition hover:bg-[var(--color-accent-fill-hover)] coarse:h-11 coarse:@max-[17rem]:col-span-3">
          <Plus size={16} className="shrink-0" />
          <span className="truncate">New chat</span>
        </button>
        <Named name="New board" about="draw, sketch, mark up PDFs" run={() => void newBoard().then(away, reportError("Couldn't make the board"))}><PenLine size={16} /></Named>
        <Named name="Side by side" about="ask two models the same thing" run={() => { startSideBySide(); away(); }}><SplitSquareHorizontal size={16} /></Named>
        <Named name="New notebook" about="record a meeting, get a transcript and write-up on a board" run={() => void newNotebook().then(away, reportError("Couldn't start the notebook"))}><NotebookPen size={16} /></Named>
      </div>

      {searchOpen ? (
        <ChatSearch onActiveChange={setSearching} onClose={closeSearch} trailing={tagButton || undefined} />
      ) : (
        <div className="mx-2 flex shrink-0 items-center gap-1.5">
          <div role="tablist" aria-label="What the sidebar lists" onKeyDown={tabKeys}
            className="flex min-w-0 flex-1 gap-0.5 coarse:@max-[17rem]:gap-0 rounded-[9px] bg-[color-mix(in_srgb,var(--color-bg)_70%,var(--color-panel))] p-[3px]">
            {TABS.map((t) => (
              <button key={t} type="button" role="tab" aria-selected={t === tab} aria-controls="mz-side-list" tabIndex={t === tab ? 0 : -1} {...onPress(() => { letGo(); setTab(t); })}
                className={`h-7 min-w-0 flex-auto truncate rounded-[7px] px-1 text-[0.8125rem] transition-colors coarse:h-[2.375rem] coarse:@max-[17rem]:px-0 ${t === tab ? "bg-[var(--color-panel-hover)] font-semibold text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
                {TAB_NAMES[t]}
              </button>
            ))}
          </div>
          <button ref={searchBtn} type="button" onClick={() => setSearchOpen(true)} title="Search chats, boards and projects" aria-label="Search" className={`${SQUARE} border-transparent text-[var(--color-text-muted)]`}>
            <Search size={17} />
          </button>
        </div>
      )}
      {filtering && !searching && (
        <button type="button" onClick={() => setUi("sidebarTagFilter", [])} title="Show everything again" aria-label={`Showing only ${tagNames}. Show everything again`}
          className="mx-2 mt-1.5 flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-left text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:h-11">
          <TagIcon size={12} className="shrink-0" />
          <span className="min-w-0 flex-1 truncate">Only {tagNames}</span>
          <X size={13} className="shrink-0" />
        </button>
      )}

      {/* Hidden outright while a search is running: the results take its place rather than filter it. */}
      <div
        key={tab} // each tab starts at its top
        id="mz-side-list"
        role="tabpanel"
        className={`mt-2 min-h-0 flex-1 overflow-y-auto px-2 pb-2 ${searching ? "hidden" : ""}`}
        // One Tab stop for the whole list, landing on the open chat.
        tabIndex={0}
        aria-label={TAB_NAMES[tab]}
        onFocus={(e) => {
          if (e.target !== e.currentTarget) return;
          // Backwards from a row's own button, its row; from outside, the open one.
          const own = e.currentTarget.contains(e.relatedTarget) && e.relatedTarget?.closest("[data-row-box]")?.querySelector<HTMLElement>("[data-row]");
          (own || (e.currentTarget.querySelector<HTMLElement>("[data-row][aria-current]") ?? e.currentTarget.querySelector<HTMLElement>("[data-row]")))?.focus();
        }}
        onKeyDown={listKeys}
        ref={over}
      >
        {tab === "boards" && !filtering && <BoardTiles rows={sections[0].rows} now={now} onNew={() => { letGo(); void newBoard().then(away, reportError("Couldn't make the board")); }} />}

        {tab === "recent" && sections.map((s) => {
          const rows = s.id === "pinned" ? s.rows : s.rows.slice(0, Math.max(0, left));
          if (s.id !== "pinned") left -= s.rows.length;
          return rows.length > 0 && (
            <section key={s.id} aria-label={HEADINGS[s.id]}>
              <Heading>{HEADINGS[s.id]}</Heading>
              {list(rows, "project")}
            </section>
          );
        })}
        {tab === "recent" && left < 0 && <ShowMore hidden={-left} onClick={() => setExtra(extra + 500)} />}

        {tab === "projects" && (
          <>
            <div className="h-2" />
            {sections.map((s) => {
              const project = byId(projects, s.id);
              if (!project) return null;
              const isOpen = filtering || projectOpen(s.id, current, opened.ids, folded.ids);
              return (
                <section key={s.id} aria-label={project.name}>
                  <ProjectRow
                    project={project}
                    count={s.rows.length}
                    isOpen={isOpen}
                    onToggle={() => { opened.set(s.id, !isOpen); folded.set(s.id, isOpen); }}
                    onNewChat={() => newChat(s.id)}
                    onContextMenu={(e) => openProjectMenu(e, s.id)}
                  />
                  {/* A project shows its five latest; the rest are a click away, so a busy one doesn't push the others off the screen. */}
                  {isOpen && s.rows.length > 0 && <div className="[--row-in:1.0625rem]">{list(s.rows, "board", filtering ? undefined : 5)}</div>}
                  {isOpen && s.rows.length === 0 && (
                    <div className="pl-[1.6875rem]"><EmptyLine text="Nothing in it yet." action="New chat" onClick={() => newChat(s.id)} /></div>
                  )}
                </section>
              );
            })}
            {!filtering && (
              <button type="button" data-row="" tabIndex={-1} onClick={() => openProjectsPanel("__new__")} title="Chats that share a folder and what they know"
                className={`${SIDEBAR_ROW} mt-1 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}>
                <span className="flex w-4 shrink-0 justify-center"><Plus size={16} /></span>
                New project
              </button>
            )}
            {sections.filter((s) => s.id === "" && s.rows.length > 0).map((s) => (
              <section key="none" aria-label="Not in a project">
                <Heading>Not in a project</Heading>
                {list(s.rows.slice(0, cap), s.rows.some((r) => r.board) ? "board" : "none")}
                {s.rows.length > cap && <ShowMore hidden={s.rows.length - cap} onClick={() => setExtra(extra + 500)} />}
              </section>
            ))}
          </>
        )}

        {tab === "recent" && sections.length === 0 && !filtering && (
          <EmptyState icon={<MessageSquare size={16} />} title="Nothing here yet">
            Your chats and boards show here, newest first.
          </EmptyState>
        )}
        {filtering && (tab === "boards" || listed.length === 0) && (
          <EmptyState icon={<Search size={16} />} title={tab === "boards" ? "Boards have no tags" : "No chats match"}>
            {tab === "boards" ? "Clear the tag to see them." : "Try another tag."}
          </EmptyState>
        )}
      </div>

      <ErrorToasts drawer />
      {/* Everything you have made; work that runs on its own; the app's own places. Named, always: icons alone had to be learned. */}
      <nav aria-label="Places" className="flex shrink-0 justify-between border-t border-[var(--color-border)] px-1 py-1 @[17rem]:px-2">
        {foot(<Library size={18} />, "Everything", () => { away(); openEverything(); })}
        {foot(<Flag size={18} />, "Goals", () => openGoals(), goalsWaiting)}
        {!phoneStandalone() && foot(<Zap size={18} />, "Automations", () => { useApp.setState({ settingsTab: "automations" }); openSettings(); })}
        {foot(<Layers size={18} />, "Zones", () => openZoneLibrary())}
        {foot(<Settings size={18} />, "Settings", openSettings)}
      </nav>

      {/* Project right-click menu */}
      {projectMenu && (
        <ContextMenu x={projectMenu.x} y={projectMenu.y} label="Project" onClose={() => setProjectMenu(null)} items={[
          inMenu("New chat", <Plus size={14} />, (p) => newChat(p.id)),
          inMenu("Open project", <FolderOpen size={14} />, (p) => openProjectsPanel(p.id)),
          inMenu("Archive project", <Archive size={14} />, archiveProject),
          { ...inMenu("Delete project", <Trash2 size={14} />, setDeleteConfirm), danger: true },
        ]} />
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

/** A quiet square button: 34 px, a finger's 44. */
const SQUARE = "flex h-[2.125rem] w-[2.125rem] shrink-0 items-center justify-center rounded-lg border transition-colors hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:h-11 coarse:w-11";

/** A button that is only an icon: named by its tooltip, and by a card for a finger or pen that holds it. */
function Named({ name, about, run, children }: { name: string; about: string; run: () => void; children: React.ReactNode }) {
  const [told, setTold] = useState(false);
  const el = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!told) return;
    const t = setTimeout(() => setTold(false), 2500);
    return () => clearTimeout(t);
  }, [told]);
  return (
    <>
      <button ref={el} type="button" onClick={run} onContextMenu={(e) => { e.preventDefault(); setTold(true); }} title={`${name}: ${about}`} aria-label={name}
        className={`${SQUARE} border-[var(--color-border)] text-[var(--color-text)] coarse:@max-[17rem]:w-full`}>
        {children}
      </button>
      <Popover open={told} onClose={() => setTold(false)} anchorRef={el} zIndex={40} className="pointer-events-none max-w-60 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] px-2.5 py-1.5 text-xs shadow-lg">
        <span className="font-semibold">{name}</span>: {about}
      </Popover>
    </>
  );
}

/** Now, as far as the list's headings and times go: it changes when the day does. */
function useToday(): number {
  const [now, setNow] = useState(() => Date.now());
  usePoll(() => setNow((was) => (new Date(was).toDateString() === new Date().toDateString() ? was : Date.now())), 60_000);
  return now;
}

/**
 * The list as it is shown: it keeps its order, and the project that is open by itself, while the pointer is over it or a
 * finger is on it, and catches up once that leaves (lib/sideList.ts, holdStill). `letGo` is for a press that asks for the change.
 */
function useStill(tab: string, live: SideSection[], inFront: string | null) {
  const held = useRef(false), last = useRef<{ tab: string; sections: SideSection[]; current: string | null } | null>(null);
  const [, again] = useState(0);
  const was = last.current, holding = held.current && was?.tab === tab;
  const sections = holding ? holdStill(was.sections, live) : live;
  const current = holding ? was.current : inFront ?? was?.current ?? null;
  // Nothing has been in front yet: the project used last.
  const shown = current ?? (tab === "projects" ? (sections.find((s) => s.id && s.rows.length > 0) ?? sections.find((s) => s.id))?.id ?? null : null);
  useEffect(() => { last.current = { tab, sections, current }; });
  const behind = useRef(false);
  behind.current = sections !== live || current !== (inFront ?? current);
  const letGo = useCallback(() => { held.current = false; if (behind.current) again((n) => n + 1); }, []);
  const lift = useRef(0);
  // The element's own events: React's would count a menu opened from a row as part of the list, and a menu that closes under
  // the pointer never says it was left.
  const over = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const hold = () => { clearTimeout(lift.current); held.current = true; };
    // After the lift, so the tap that ends it lands on the row it was aimed at.
    const lifted = (e: TouchEvent) => { if (e.touches.length === 0) { clearTimeout(lift.current); lift.current = window.setTimeout(letGo, 400); } };
    const mouse = (run: () => void) => (e: PointerEvent) => { if (e.pointerType !== "touch") run(); };
    const off = new AbortController(), on = { signal: off.signal, passive: true };
    el.addEventListener("pointerenter", mouse(hold), on);
    el.addEventListener("pointerleave", mouse(letGo), on);
    el.addEventListener("touchstart", hold, on);
    el.addEventListener("touchend", lifted, on);
    el.addEventListener("touchcancel", lifted, on);
    return () => { off.abort(); clearTimeout(lift.current); held.current = false; };
  }, [letGo]);
  return { sections, current: shown, over, letGo };
}

function ProjectRow({ project, count, isOpen, onToggle, onNewChat, onContextMenu }: {
  project: Project;
  count: number;
  isOpen: boolean;
  onToggle: () => void;
  onNewChat: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}) {
  return (
    // The box takes the pointer; the button inside is what the keyboard reaches,
    // so "New chat in this project" sits beside it, not in it (5 Dec).
    <div data-row-box="" {...onPress(onToggle)} onContextMenu={onContextMenu}
      className={`${SIDEBAR_ROW} mt-1 select-none pr-0! font-semibold text-[var(--color-text)] hover:bg-[var(--color-panel-hover)]`}>
      <div role="button" tabIndex={-1} data-row="" aria-expanded={isOpen} className="flex min-w-0 flex-1 items-center gap-[0.5625rem] self-stretch">
        <span className="flex w-4 shrink-0 justify-center">
          <Folder size={16} style={{ color: useMarks().project(project) }} />
        </span>
        <span className="min-w-0 flex-1 truncate" title={project.name}>{project.name}</span>
      </div>
      <span className="flex shrink-0 items-center">
        <RowMore name={project.name} onOpen={onContextMenu} />
        {isOpen
          ? <button type="button" onClick={(e) => { e.stopPropagation(); onNewChat(); }} title="New chat in this project" aria-label={`New chat in ${project.name}`}
              className="flex h-8 w-8 items-center justify-center rounded-md text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-accent)] coarse:order-first coarse:h-11 coarse:w-11">
              <Plus size={15} />
            </button>
          : count > 0 && <span className="order-first px-1 text-[0.71875rem] font-normal tabular-nums text-[var(--color-text-muted)]">{count}</span>}
        <ChevronRight size={14} aria-hidden className={`mx-[0.5625rem] shrink-0 text-[var(--color-text-muted)] transition-transform duration-150 ${isOpen ? "rotate-90" : ""}`} />
      </span>
    </div>
  );
}

/** Left and right along the tabs, as a tab list goes. */
function tabKeys(e: React.KeyboardEvent<HTMLElement>) {
  const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
  if (!by) return;
  e.preventDefault();
  const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=tab]")];
  const next = tabs[(tabs.indexOf(document.activeElement as HTMLElement) + by + tabs.length) % tabs.length];
  next.click();
  next.focus();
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
  if (e.key === "Tab" && e.shiftKey && target === row) {
    // Out of the list, not onto the list itself, which would hand the focus straight back.
    const list = e.currentTarget;
    list.tabIndex = -1;
    setTimeout(() => { list.tabIndex = 0; });
    return;
  }
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("[data-row]")];
  const go = (i: number) => {
    e.preventDefault();
    rows[Math.max(0, Math.min(rows.length - 1, i))]?.focus();
  };
  const i = rows.indexOf(row);
  const expanded = row.getAttribute("aria-expanded");
  // Two tiles to a line: up and down by lines, left and right along one.
  if ("tile" in row.dataset) {
    const by = { ArrowDown: 2, ArrowUp: -2, ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (by) return go(i + by);
  }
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
    <p className="flex items-center gap-1 px-2 text-xs text-[var(--color-text-muted)]">
      {text}
      <button type="button" onClick={onClick} className="flex min-h-8 items-center rounded px-1 text-[var(--color-accent)] hover:underline coarse:min-h-11">{action}</button>
    </p>
  );
}

/** A quiet heading over a part of the list. */
const Heading = ({ children }: { children: string }) => (
  <h3 className="mt-3.5 flex h-[1.625rem] items-center px-[0.5625rem] text-xs font-semibold text-[var(--color-text-muted)]">{children}</h3>
);
