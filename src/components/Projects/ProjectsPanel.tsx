import type { ProjectUsage } from "@/lib/types";
import { formatTokens, usageMoney } from "@/lib/format";
import { ArchivedLine } from "@/components/common/ArchivedLine";
import { archiveProject, deleteProject, setProjectArchived } from "@/lib/archiveActions";
import { chatsIn, liveProjects } from "@/lib/archive";
import { keepInStep } from "@/lib/rebase";
import { wholeNumber } from "@/lib/wholeNumber";
import { useMaker, type Makes } from "@/lib/useMaker";
import { create } from "zustand";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { DeleteProjectDialog, useConfirmDelete } from "@/components/common/ConfirmDelete";
import { X, Plus, Trash2, Folder, FolderOpen, RefreshCw, FileText, Loader2, AlertTriangle, ChevronLeft, PenTool, PenLine, Flag, Archive } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import { IS_MAC } from "@/lib/shortcuts";
import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/tauri";
import { useAutosave } from "@/lib/useAutosave";
import { isLocalBrowser, isRemote } from "@/lib/remote/transport";
import { phoneStandalone } from "@/lib/remote/phone";

/** No folders, checks, reviewer or directory index on a phone on its own. */
const ALONE = phoneStandalone();
import type { ApprovalPolicy, IndexSummary, KbDocument, KnowledgeStatus, Project, ReviewSetting, Tag, Zone } from "@/lib/types";
import { ReviewerModel } from "@/components/common/ReviewerModel";
import { EMPTY_APPROVALS, parseApprovals, serializeApprovals } from "@/lib/approvals";
import { ApprovalsEditor } from "@/components/common/ApprovalsEditor";
import { getZoneIcon } from "@/lib/zoneIcons";
import { rovingKeyDown, rovingTab } from "@/lib/keyboard";
import { IconPicker } from "@/components/common/IconPicker";
import { ColorPicker } from "@/components/common/ColorPicker";
import { Modal } from "@/components/common/Modal";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { KeptScope, forgetKept, useKept } from "@/lib/kept";
import { ErrorNote } from "@/components/common/ErrorNote";
import { EmptyState } from "@/components/common/EmptyState";
import { reportError } from "@/lib/reportError";
import { useZoneModel } from "@/lib/useZoneModel";
import { ToggleRow } from "@/components/common/Toggle";
import { SettingSelect } from "@/components/Settings/controls";
import { newBoard } from "@/components/Sidebar/BoardList";
import { relTime } from "@/lib/homeFeed";
import { useGoalDraft } from "@/components/Goals/goalDraft";
import { openGoals } from "@/components/Goals/openGoals";
import { Fold, ProjectWork, openFold } from "./ProjectOverview";
import { TypedInput } from "@/components/common/Typed";

export function ProjectsPanel() {
  const { zones, projects, tags, closeProjectsPanel, refreshProjects, refreshTags } = useApp(
    useShallow((s) => ({
      zones: s.zones,
      projects: s.projects,
      tags: s.tags,
      closeProjectsPanel: s.closeProjectsPanel,
      refreshProjects: s.refreshProjects,
      refreshTags: s.refreshTags,
    })),
  );
  const [tab, setTab] = useState<"projects" | "tags">("projects");
  const asked = useApp((s) => s.projectsPanelAsked);
  useEffect(() => setTab("projects"), [asked]);

  return (
    <Modal
      onClose={closeProjectsPanel}
      // As tall as the project is, not half empty; held at the top, so it only ever grows downwards.
      size="fit"
      className="self-start mt-[13vh] !max-h-[80vh] narrow:mt-0 narrow:!max-h-full short:mt-0 short:!max-h-full"
      header={
        <>
        <h2 className="sr-only">Projects and tags</h2>
        <div role="tablist" aria-label="Projects and tags" onKeyDown={(e) => rovingKeyDown(e, "[role=tab]", { select: true })} className="flex items-center gap-1">
          {(["projects", "tags"] as const).map((t) => (
            <button
              key={t}
              role="tab"
              aria-selected={tab === t}
              tabIndex={tab === t ? 0 : -1}
              onClick={() => setTab(t)}
              className={`rounded px-3 py-1.5 text-sm capitalize transition ${
                tab === t
                  ? "bg-[var(--color-panel-hover)] font-medium text-[var(--color-text)]"
                  : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              }`}
            >
              {t}
            </button>
          ))}
        </div>
        </>
      }
    >
      {/* Body */}
      <div className="mz-fields mz-fields-project flex min-h-0 flex-1">
        {tab === "projects" ? (
          <ProjectsTab projects={projects} zones={zones} onSaved={refreshProjects} onDeleted={refreshProjects} />
        ) : (
          <TagsTab tags={tags} onSaved={refreshTags} onDeleted={refreshTags} />
        )}
      </div>
    </Modal>
  );
}

// ─── Two panes, or one ───────────────────────────────────────────────

/**
 * The list-beside-editor shape both tabs are, arranged for the window it is in
 * (0.17.6).
 *
 * On a desktop this is what it always was: a fixed 224px list, the editor
 * taking the rest. On a phone that arithmetic is the bug — the list is
 * `shrink-0`, so on a 360px screen the editor is handed what is left, every
 * field in it is squeezed to a sliver, and the panel reads as "projects cannot
 * be opened here". A phone gets one screen at a time instead: the list, then
 * the editor, with back returning to the list rather than closing the panel.
 *
 * Shared rather than written twice because projects and tags are the same
 * screen with different rows, and the phone arrangement is the part that would
 * quietly rot in the copy nobody opened.
 */
function MasterDetail({
  list,
  detail,
  open,
  onBack,
  backLabel,
}: {
  list: ReactNode;
  detail: ReactNode;
  /** True when the editor has something to show — an existing row, or a new one. */
  open: boolean;
  onBack: () => void;
  backLabel: string;
}) {
  const narrow = useIsNarrow();
  // One layer, one press: back leaves the editor for the list, and only a
  // second press closes the panel (the Modal registers the layer under this
  // one). See lib/useBackDismiss.ts.
  useBackDismiss(narrow && open, onBack);

  if (!narrow) {
    return (
      <>
        <div className="flex w-56 shrink-0 flex-col border-r border-[var(--color-border)]">{list}</div>
        <div className="flex min-w-0 flex-1 flex-col">{detail}</div>
      </>
    );
  }

  if (!open) return <div className="flex min-h-0 w-full flex-col">{list}</div>;

  return (
    <div className="flex min-h-0 w-full min-w-0 flex-col">
      <button
        onClick={onBack}
        className="flex shrink-0 items-center gap-1 border-b border-[var(--color-border)] px-3 py-2.5 text-left text-sm text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      >
        <ChevronLeft size={15} /> {backLabel}
      </button>
      {detail}
    </div>
  );
}

// ─── Projects tab ─────────────────────────────────────────────────────────────

function ProjectsTab({
  projects,
  zones,
  onSaved,
  onDeleted,
}: {
  projects: Project[];
  zones: Zone[];
  onSaved: () => void;
  onDeleted: () => void;
}) {
  const initId = useApp((s) => s.projectsPanelInitId);
  const closeProjectsPanel = useApp((s) => s.closeProjectsPanel);
  // The sidebar's "New project" button opens the panel with the "__new__"
  // sentinel so we land straight in the create form.
  const initNew = initId === "__new__";
  const narrow = useIsNarrow();
  // With one project there is nothing to pick on a phone either: it opens on it, and Back shows the list.
  const [selectedId, setSelectedId] = useState<string | null>(initNew ? null : initId ?? (narrow && liveProjects(projects).length === 1 ? liveProjects(projects)[0].id : null));
  const [isNew, setIsNew] = useState(initNew);
  // Open already, and asked for another (a limit card's link, `@projects:<id>` over the API): go to that one.
  const asked = useApp((s) => s.projectsPanelAsked);
  useEffect(() => {
    const id = useApp.getState().projectsPanelInitId;
    if (!id) return;
    setSelectedId(id === "__new__" ? null : id);
    setIsNew(id === "__new__");
  }, [asked]);
  const chats = useApp((s) => s.chats);
  /** "12 chats · 3 d": how much is in it, and when it was last used. */
  const since = (p: Project) => {
    const own = chatsIn(p.id, chats);
    return own.length ? `${own.length} ${own.length === 1 ? "chat" : "chats"} · ${relTime(Math.max(...own.map((c) => c.updatedAt)), Date.now())}` : "No chats yet";
  };
  // A wide pane opens on the first project rather than an empty "pick one"; the phone keeps the list first.
  // Picked for real: the list is by name, so renaming it would put another first, and the typing in that one.
  const first = liveProjects(projects)[0]?.id;
  useEffect(() => { if (!narrow && !isNew && !selectedId && first) setSelectedId(first); }, [narrow, isNew, selectedId, first]);
  const shownId = selectedId ?? (narrow || isNew ? null : first ?? null);
  // An archived project is listed only while it is the one open (reached from Everything).
  const listed = liveProjects(projects, shownId);
  const selected = projects.find((p) => p.id === shownId) ?? null;
  const showForm = isNew || shownId !== null;

  /** A new project opens: its New chat is what comes next. */
  async function onSaveProject(saved: Project) {
    await onSaved();
    setSelectedId(saved.id);
    setIsNew(false);
  }

  async function onDeleteProject() {
    await onDeleted();
    setSelectedId(null);
    setIsNew(false);
  }

  return (
    <MasterDetail
      open={showForm}
      onBack={() => { setSelectedId(null); setIsNew(false); }}
      backLabel="All projects"
      list={
        <>
          <div className="border-b border-[var(--color-border)] p-2">
            <button
              onClick={() => { setSelectedId(null); setIsNew(true); }}
              className={`flex w-full items-center justify-center gap-1.5 rounded border border-dashed py-2 text-xs transition ${
                isNew
                  ? "border-[var(--color-accent)] text-[var(--color-accent)]"
                  : "border-[var(--color-border)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              }`}
            >
              <Plus size={12} /> New project
            </button>
          </div>
          {/* One Tab stop, the arrows opening each project as they go, as the Settings rail does:
              as Tab stops, fifty projects stood between the list and the one opened. */}
          <div className="flex-1 overflow-y-auto py-1" onKeyDown={(e) => rovingKeyDown(e, "[data-project-row]", { orientation: "vertical", select: true })}>
            {listed.map((p, i) => {
              const isSelected = p.id === shownId && !isNew;
              const Icon = getZoneIcon(p.icon);
              const color = p.accentColor ?? "var(--color-accent)";
              return (
                <button
                  type="button"
                  key={p.id}
                  onClick={() => { setSelectedId(p.id); setIsNew(false); }}
                  aria-current={isSelected || undefined}
                  data-project-row
                  tabIndex={rovingTab(isSelected, i, listed.some((q) => q.id === shownId) && !isNew)}
                  className={`flex w-full cursor-pointer items-center gap-3 px-3 py-2 text-left transition coarse:py-3 ${
                    isSelected ? "bg-[var(--color-panel-hover)]" : "hover:bg-[var(--color-panel-hover)]"
                  }`}
                >
                  <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md" style={{ background: color }}>
                    <Icon size={16} color="white" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-sm font-medium">{p.name}</div>
                    <div className="truncate text-xs text-[var(--color-text-muted)]">{since(p)}</div>
                  </div>
                </button>
              );
            })}
          </div>
        </>
      }
      detail={
        showForm ? (
          <KeptScope key={isNew ? "new" : "made"} chat={isNew ? NEW_PROJECT : undefined} id="form">
            <ProjectForm
              project={isNew ? null : selected}
              zones={zones}
              onSaved={onSaveProject}
              onDeleted={onDeleteProject}
            />
          </KeptScope>
        ) : (
          <EmptyState icon={<FolderOpen size={16} />} title="No projects yet" className="flex-1"
            action={<button onClick={() => { setSelectedId(null); setIsNew(true); }} className={`flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}><Plus size={12} /> New project</button>}>
            A project keeps a folder, its chats, notes and rules together.
          </EmptyState>
        )
      }
    />
  );
}

/** A folder's last two names: enough to know it by; the whole path is its tooltip. */
const shortDir = (d: string) => d.split(/[\\/]/).filter(Boolean).slice(-2).join("/");

/** A project's stored reviewer setting; null (or unreadable) follows Settings. */
function parseReview(raw: string | null): ReviewSetting | null {
  if (!raw) return null;
  try {
    const v = JSON.parse(raw);
    return v && typeof v === "object" ? { ...v, enabled: !!v.enabled } : null;
  } catch {
    return null;
  }
}

/** A stored project (or a blank one) as the form holds it: as typed, trimmed only when saved. */
const toForm = (p: Project | null) => ({
  name: p?.name ?? "",
  icon: p?.icon ?? null,
  accentColor: p?.accentColor ?? null,
  defaultZoneId: p?.defaultZoneId ?? null,
  contextSnippet: p?.contextSnippet ?? "",
  directory: p?.directory ?? null,
  defaultContextEnabled: p?.defaultContextEnabled ?? true, // what you write about a project is for its chats
  lintCommand: p?.lintCommand ?? "",
  testCommand: p?.testCommand ?? "",
  studyMode: p?.studyMode ?? false,
  approvals: p ? parseApprovals(p.approvals) : EMPTY_APPROVALS,
  spendLimit: p?.spendLimit == null ? "" : String(p.spendLimit),
  review: p ? parseReview(p.review) : null,
});

/** Where a new project's form is kept until it is made. */
const NEW_PROJECT = "@new-project";
const NEW_TAG = "@new-tag";

/** The icons being drawn, or that couldn't be, by project: another one may be open by the time it is done. */
const useDrawing = create<Record<string, { error?: unknown }>>(() => ({}));

function ProjectForm({
  project,
  zones,
  onSaved,
  onDeleted,
}: {
  project: Project | null;
  zones: Zone[];
  onSaved: (p: Project) => void;
  onDeleted: () => void;
}) {
  const zoneModel = useZoneModel();
  const appReview = useApp((s) => s.appSettings.reviewDefault);
  // Kept while it is a new project (see `NEW_PROJECT`): closing the panel is not a way to lose what was typed.
  const [name, setName] = useKept("name", "");
  const [icon, setIcon] = useKept<string | null>("icon", null);
  const [accentColor, setAccentColor] = useKept<string | null>("accentColor", null);
  const [defaultZoneId, setDefaultZoneId] = useKept<string | null>("defaultZoneId", null);
  const [contextSnippet, setContextSnippet] = useKept("contextSnippet", "");
  const [directory, setDirectory] = useKept<string | null>("directory", null);
  const [defaultContextEnabled, setDefaultContextEnabled] = useKept("defaultContextEnabled", true);
  const [lintCommand, setLintCommand] = useKept("lintCommand", "");
  const [testCommand, setTestCommand] = useKept("testCommand", "");
  const [studyMode, setStudyMode] = useKept("studyMode", false);
  const [approvals, setApprovals] = useKept<ApprovalPolicy>("approvals", EMPTY_APPROVALS);
  const [spendLimit, setSpendLimit] = useKept("spendLimit", "");
  // The reviewer (0.24): null follows Settings → Runs → Reviewer.
  const [review, setReview] = useKept<ReviewSetting | null>("review", null);
  const tokens = wholeNumber(spendLimit);
  const badTokens = !!spendLimit.trim() && tokens === null;
  const drawn = useDrawing((s) => (project ? s[project.id] : undefined));
  const drawError = drawn?.error;
  const drawing = !!drawn && !drawError;
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const refreshProjects = useApp((s) => s.refreshProjects);
  // A change made elsewhere (an agent's app_control call, another window) comes into the form under what is typed
  // here and not saved yet, or the next autosave would put the old values back over it.
  const [step] = useState(() => keepInStep<ReturnType<typeof toForm>>());
  const stored = (p: Project) => ({ ...toForm(p), id: p.id, updatedAt: p.updatedAt });
  const form = () => ({ name, icon, accentColor, defaultZoneId, contextSnippet, directory, defaultContextEnabled, lintCommand, testCommand, studyMode, approvals, spendLimit, review });

  useEffect(() => {
    const f = step.arrived(project && stored(project), form);
    if (!f) return;
    setName(f.name); setIcon(f.icon); setAccentColor(f.accentColor);
    setDefaultZoneId(f.defaultZoneId); setContextSnippet(f.contextSnippet); setDirectory(f.directory);
    setDefaultContextEnabled(f.defaultContextEnabled);
    setLintCommand(f.lintCommand); setTestCommand(f.testCommand); setStudyMode(f.studyMode);
    setApprovals(f.approvals); setSpendLimit(f.spendLimit); setReview(f.review);
  }, [project?.id, project?.updatedAt]);

  /**
   * The folder picker is *this* window's file dialog, and this window is not
   * always the machine the path is for (0.17.6).
   *
   * A project directory is where the file tools read and write, and they run on
   * the desktop. From a phone the native dialog offers the phone's own storage,
   * so anything chosen there names a directory the desktop does not have — and
   * on Android there is no directory picker to offer in the first place, so the
   * button was simply dead. A remote types the path instead, which is the one
   * thing it knows better than a picker pointed at the wrong filesystem.
   */
  const remote = isRemote() && !isLocalBrowser();

  async function pickDirectory() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") setDirectory(selected);
  }

  const activeColor = accentColor ?? "var(--color-accent)";
  const PreviewIcon = getZoneIcon(icon);

  function payload(f = form()) {
    return {
      id: project?.id,
      name: f.name.trim(),
      icon: f.icon,
      accentColor: f.accentColor,
      defaultZoneId: f.defaultZoneId,
      contextSnippet: f.contextSnippet.trim() || null,
      directory: f.directory || null,
      defaultContextEnabled: f.defaultContextEnabled,
      lintCommand: f.lintCommand.trim() || null,
      testCommand: f.testCommand.trim() || null,
      studyMode: f.studyMode,
      approvals: serializeApprovals(f.approvals),
      // Blank inherits the global limit. What can't be read leaves the limit as it is: the box says so.
      spendLimit: f.spendLimit.trim() ? wholeNumber(f.spendLimit) ?? project?.spendLimit ?? null : null,
      review: f.review ? JSON.stringify(f.review) : null,
    };
  }

  const made = (p: Project) => { forgetKept([NEW_PROJECT]); onSaved(p); };
  const make = useMaker(project ? null : form, (f, id) => api.upsertProject({ ...payload(f), id }), useKept<Makes | null>("makes", null), useApp((s) => s.projects), made);
  async function onCreate() {
    if (!name.trim() || badTokens) return;
    setSaving(true);
    try {
      made(await make());
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
    } finally { setSaving(false); }
  }

  // An existing project saves itself, like the zone and provider editors. The
  // debounce is what makes switching projects safe — see ZoneForm.
  const dropSave = useAutosave(project?.id, project?.id && name.trim() ? async () => {
    try {
      if (await step.save(project!.id, form(), (f, at) => { setSaving(true); return api.upsertProject(payload(f), at); }, async () => (await api.listProjects()).filter((p) => p.id === project!.id).map(stored)[0])) await refreshProjects();
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
      throw e;
    } finally { setSaving(false); }
  } : null, [name, icon, accentColor, defaultZoneId, contextSnippet, directory, defaultContextEnabled, lintCommand, testCommand, studyMode, approvals, spendLimit, review]);

  const [askDelete, setAskDelete] = useState(false);
  const closeProjectsPanel = useApp((s) => s.closeProjectsPanel);
  const chats = useApp((s) => s.chats);
  const refreshChats = useApp((s) => s.refreshChats);
  // The same choice as the sidebar's project delete: keep the chats or take them too.
  async function onDelete(deleteChats: boolean) {
    setAskDelete(false);
    if (!project) return;
    await deleteProject(project, deleteChats);
    dropSave();
    onDeleted();
  }

  return (
    <>
      {askDelete && project && (
        <DeleteProjectDialog
          project={project}
          chats={chats}
          onKeepChats={() => void onDelete(false).catch(reportError("Couldn't delete the project"))}
          onDeleteChats={() => void onDelete(true).catch(reportError("Couldn't delete the project"))}
          onCancel={() => setAskDelete(false)}
        />
      )}
      <div className="mz-pj" data-testid="project-page">
        <header className="mz-pj-head">
          {/* The same tile as a zone's: icon and colour in one popover. */}
          <IconPicker value={icon} onChange={setIcon} activeColor={activeColor} tile>
            <ColorPicker value={accentColor} onChange={setAccentColor} label="Colour" />
            {project && (
              <button
                type="button"
                disabled={drawing}
                onClick={async () => {
                  useDrawing.setState({ [project.id]: {} });
                  try {
                    await api.drawProjectIcon(project.id);
                    // It reaches the form as a change made elsewhere: another project may be open here by now.
                    await refreshProjects();
                    useDrawing.setState(({ [project.id]: _, ...rest }) => rest, true);
                  } catch (e) {
                    useDrawing.setState({ [project.id]: { error: e } });
                  }
                }}
                title="Have the model draw an icon. It's kept under Generated."
                className="mt-2 flex items-center gap-1.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-60 coarse:min-h-11"
              >
                {drawing ? <Loader2 size={12} className="animate-spin" /> : <PenTool size={12} />}
                {drawing ? "Drawing…" : "Draw an icon with AI"}
              </button>
            )}
            {drawError ? <ErrorNote error={drawError} context="Couldn't draw an icon" className="mt-1 text-2xs text-[var(--color-danger-ink)]" /> : null}
          </IconPicker>
          <input key={project ? "is" : "new"} value={name} onChange={(e) => setName(e.target.value)} onBlur={() => { if (project && !name.trim()) setName(project.name); }} aria-label="Project name" placeholder="Name this project" autoFocus={!project} className="mz-pj-name" />
          {project && (
            <div className="mz-pj-acts">
              <button type="button" onClick={() => { closeProjectsPanel(); void newBoard(undefined, project.id).catch(reportError("Couldn't make a board")); }}><PenLine size={14} /> New board</button>
              <button type="button" onClick={() => {
                  closeProjectsPanel();
                  // Over the form as it stands: words already typed there are not thrown away.
                  useGoalDraft.setState({ projectId: project.id, folder: project.directory ?? "", testCommand: project.testCommand ?? "", kind: project.directory ? "code" : "general" });
                  openGoals(undefined, true);
                }}><Flag size={14} /> New goal</button>
              <button type="button" onClick={() => { closeProjectsPanel(); useApp.getState().triggerNewChat(project.id); void useApp.getState().setActiveChat(null); }} className={`new ${PRIMARY_ACTION}`}><Plus size={14} /> New chat</button>
            </div>
          )}
          {project && (
            <div className="mz-pj-is">
              <button type="button" onClick={() => openFold("chats")} title="Change what it says about this project" className={contextSnippet.trim() ? "about" : ""}>
                {contextSnippet.trim() || "Say what this project is"}
              </button>
              <div className="flex max-w-full flex-wrap items-center gap-x-4 gap-y-1">
              {!ALONE && (directory && !remote ? (
                <button type="button" onClick={() => void api.openPath(directory).catch(reportError("Couldn't open the folder"))} title={`Open ${directory}`} className="folder"><Folder size={13} aria-hidden /> <span>{shortDir(directory)}</span></button>
              ) : (
                <button type="button" onClick={() => openFold("folder")} title={directory ?? undefined} className="folder"><Folder size={13} aria-hidden /> <span>{directory ? shortDir(directory) : "Add a folder"}</span></button>
              ))}
              <ProjectCost key={project.id} projectId={project.id} />
              </div>
              {project.archivedAt && <ArchivedLine className="mt-1" onBack={() => void setProjectArchived(project, false).catch(reportError("Couldn't bring it back"))} />}
            </div>
          )}
        </header>

        {project && <ProjectWork project={project} />}

        <div className="mz-pj-set">
          {project && <h3>Settings{!saveError && <span className="n">{saving ? "Saving…" : "Changes save as you make them"}</span>}</h3>}

          <Fold id="chats" title="New chats" open={!project} now={[
            zones.find((z) => z.id === defaultZoneId)?.name ?? "Your usual zone",
            contextSnippet.trim() && (defaultContextEnabled ? "told about the project" : "not told about the project"),
            studyMode && "study",
          ].filter(Boolean).join(" · ")}>
            <label className="block">
              <span className="mz-pj-label">About this project</span>
              <textarea
                data-first
                value={contextSnippet}
                onChange={(e) => setContextSnippet(e.target.value)}
                rows={4}
                className="input"
                placeholder="What it is, who it is for, and how you want things done."
              />
            </label>
            <ToggleRow label="Tell new chats about it" description="They start out knowing what you wrote above. You can switch it for one chat, under This chat." checked={defaultContextEnabled} onChange={setDefaultContextEnabled} />
            <label className="block">
              <span className="mz-pj-label">Zone</span>
              <SettingSelect value={defaultZoneId ?? ""} onChange={(v) => setDefaultZoneId(v || null)}>
                <option value="">Your usual zone</option>
                {zones.map((z: Zone) => <option key={z.id} value={z.id}>{z.name} · {zoneModel(z)}</option>)}
              </SettingSelect>
            </label>
            <ToggleRow label="Study project" description="Chats answer only from this project's sources. Adds flashcards, quizzes and a Study tab." checked={studyMode} onChange={setStudyMode} />
          </Fold>

          {!ALONE && (
          <Fold id="folder" title="Folder and checks" open={!project} now={[
            directory ? shortDir(directory) : "No folder",
            (lintCommand.trim() || testCommand.trim()) && "checks after an edit",
            review?.enabled && "reviewer",
          ].filter(Boolean).join(" · ")}>
            <div>
              <span className="mz-pj-label">Folder</span>
              {remote ? (
                <>
                  <TypedInput
                    data-first
                    value={directory ?? ""}
                    onSave={(v) => setDirectory(v.trim() || null)}
                    aria-label="Folder"
                    spellCheck={false}
                    autoCapitalize="off"
                    autoCorrect="off"
                    placeholder={IS_MAC ? "/Users/me/code/thing" : "C:\\Users\\me\\code\\thing"}
                    className="input font-mono text-xs"
                  />
                  <p>A folder on your computer, not on this device. Chats here read and write files in it.</p>
                </>
              ) : (
                <>
                  <div className="flex items-center gap-2">
                    <button type="button" data-first onClick={pickDirectory} className="mz-pj-btn"><FolderOpen size={13} /> {directory ? "Change…" : "Choose…"}</button>
                    <span className="min-w-0 truncate font-mono text-xs" title={directory ?? undefined}>{directory}</span>
                    {directory && <button type="button" onClick={() => setDirectory(null)} className="mz-pj-btn quiet" title="Take the folder off this project" aria-label="Take the folder off this project"><X size={13} /></button>}
                  </div>
                  <p>Chats here read and write files in it.</p>
                </>
              )}
            </div>
            {/* Checks (0.14.5) — what turns "done" into evidence. */}
            <div>
              <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
                <label className="block">
                  <span className="mz-pj-label">Check after an edit</span>
                  <input value={lintCommand} onChange={(e) => setLintCommand(e.target.value)} spellCheck={false} placeholder="npm run typecheck" className="input font-mono text-xs" />
                </label>
                <label className="block">
                  <span className="mz-pj-label">Then test with</span>
                  <input value={testCommand} onChange={(e) => setTestCommand(e.target.value)} spellCheck={false} placeholder="npm test" className="input font-mono text-xs" />
                </label>
              </div>
              <p>Commands run in the folder when a chat has changed files. What fails goes back to it to fix.</p>
            </div>
            {/* The reviewer (0.24): off unless this project or Settings turns it on. */}
            <div>
              <label className="block">
                <span className="mz-pj-label">Reviewer</span>
                <select
                  value={review ? (review.enabled ? "on" : "off") : "inherit"}
                  onChange={(e) => {
                    const v = e.target.value;
                    setReview(v === "inherit" ? null : { ...(review ?? {}), enabled: v === "on" });
                  }}
                  className="input"
                  data-testid="project-review"
            aria-label="Review of replies"
                >
                  <option value="inherit">As in Settings ({appReview?.enabled ? "on" : "off"})</option>
                  <option value="on">On for this project</option>
                  <option value="off">Off for this project</option>
                </select>
              </label>
              {review?.enabled && (
                <div className="mt-2">
                  <ReviewerModel value={review} onChange={setReview} />
                </div>
              )}
              <p>A second agent reads each change and points out problems. It can't edit anything.</p>
            </div>
          </Fold>
          )}

          {/* Permissions (0.20.0): what every chat here may do without asking.
              Shown so whatever an agent set through app_control is visible. */}
          <Fold id="approvals" title="Approvals and limits" now={[
            serializeApprovals(approvals) ? "Its own rules" : "As in Settings",
            badTokens ? "token limit not saved" : tokens !== null && (tokens ? `${tokens.toLocaleString()} tokens a chat` : "no token limit"),
          ].filter(Boolean).join(" · ")}>
            <div>
              <ApprovalsEditor value={approvals} onChange={setApprovals} withPlanEntry />
              <p>Default does as Settings → Approvals says. A zone with its own rules keeps them.</p>
            </div>
            <label className="block">
              <span className="mz-pj-label">Tokens a chat may use</span>
              <input data-token-limit="" value={spendLimit} onChange={(e) => setSpendLimit(e.target.value)} inputMode="numeric" placeholder="As in Settings" aria-invalid={badTokens} className="input" />
              {badTokens && <p role="alert" className="!text-[var(--color-danger-ink)]">Not saved. Write a whole number, like 50000.</p>}
              <p>For chats with no limit of their own. 0 is no limit.</p>
            </label>
          </Fold>

          {/* Knowledge (RAG) — only for saved projects, since indexing needs a
              persisted project id + directory. */}
          {!ALONE && project && (
            <Fold id="knowledge" title="Knowledge" now={project.kbIndexedAt ? "Chats can search its files" : "Off: chats can't search its files"}>
              <KnowledgeSection key={project.id} project={project} />
            </Fold>
          )}
          {project && !project.archivedAt && <button type="button" onClick={() => archiveProject(project)} className="mz-pj-arch"><Archive size={14} /> Archive project</button>}
          {project && <button type="button" onClick={() => setAskDelete(true)} className="mz-pj-del"><Trash2 size={14} /> Delete project…</button>}
        </div>
      </div>

      {(!project || !!saveError) && (
        <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
          {!!saveError && <ErrorNote error={saveError} context="Not saved" className="mr-auto text-2xs text-[var(--color-danger-ink)]" />}
          {!project && !name.trim() && <span role="status" className="text-2xs text-[var(--color-text-muted)]">Give it a name.</span>}
          {!project && (
            <button onClick={onCreate} disabled={saving || !name.trim() || badTokens} className={`rounded-md px-4 py-2 text-sm disabled:opacity-50 coarse:min-h-11 ${PRIMARY_ACTION}`}>
              Create project
            </button>
          )}
        </div>
      )}
    </>
  );
}

/** What the project's chats have cost in all, as Settings → Usage counts it. Nothing is said before there is any. */
function ProjectCost({ projectId }: { projectId: string }) {
  const [used, setUsed] = useState<ProjectUsage["projects"][number] | null>(null);
  useEffect(() => {
    let live = true;
    api.usageByProject(null).then((u) => { if (live) setUsed(u.projects.find((x) => x.projectId === projectId) ?? null); }, () => {});
    return () => { live = false; };
  }, [projectId]);
  if (!used?.tokens) return null;
  const cost = used.cost === null ? "" : ` · ${usageMoney(used.cost)}${used.unpriced ? "+" : ""}`;
  return <span data-testid="project-cost" title={used.cost !== null && used.unpriced ? "Some of it has no cost, so this is the least it cost" : undefined}>{formatTokens(used.tokens)} tokens{cost} in all</span>;
}

// ─── Knowledge (RAG) section ───────────────────────────────────────────────────

function KnowledgeSection({ project }: { project: Project }) {
  const [ask, askDialog] = useConfirmDelete();
  const providers = useApp((s) => s.providers);
  const refreshProjects = useApp((s) => s.refreshProjects);

  const [providerId, setProviderId] = useState<string | null>(project.kbProviderId);
  const [model, setModel] = useState(project.kbEmbeddingModel ?? "");
  const [modelOptions, setModelOptions] = useState<string[]>([]);
  const [status, setStatus] = useState<KnowledgeStatus | null>(null);
  const [docs, setDocs] = useState<KbDocument[]>([]);
  const [showDocs, setShowDocs] = useState(false);
  const [savingCfg, setSavingCfg] = useState(false);
  const [indexing, setIndexing] = useState(false);
  const [summary, setSummary] = useState<IndexSummary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const open = useRef(true); // the wait for a rebuild ends with the panel
  useEffect(() => { open.current = true; return () => { open.current = false; }; }, []);

  // Saved config on the project; local state is "dirty" until applied.
  const savedProvider = project.kbProviderId;
  const savedModel = project.kbEmbeddingModel ?? "";
  const dirty = (providerId ?? null) !== (savedProvider ?? null) || model.trim() !== savedModel;
  const hasDir = !!project.directory?.trim();

  async function reload() {
    try {
      const [st, ds] = await Promise.all([
        api.getKnowledgeStatus(project.id),
        api.listKnowledgeDocuments(project.id),
      ]);
      setStatus(st);
      setDocs(ds);
      return st.indexing;
    } catch (e) {
      reportError("Couldn't load what the project knows")(e);
    }
  }

  useEffect(() => {
    setProviderId(project.kbProviderId);
    setModel(project.kbEmbeddingModel ?? "");
    setSummary(null);
    setError(null);
    reload();
    // Live auto re-index of this project's directory refreshes the panel.
    const un = api.onKnowledgeUpdated((e) => { if (e.scope === project.id) reload(); });
    return () => { un.then((f) => f()).catch(() => {}); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project.id]);

  // Offer model suggestions from the provider's /models list (best-effort;
  // embedding model ids aren't always listed, so the field stays free-text).
  useEffect(() => {
    let cancelled = false;
    if (!providerId) { setModelOptions([]); return; }
    api.fetchModels(providerId)
      .then((m) => { if (!cancelled) setModelOptions(m); })
      .catch(() => { if (!cancelled) setModelOptions([]); });
    return () => { cancelled = true; };
  }, [providerId]);

  async function saveConfig() {
    setSavingCfg(true);
    setError(null);
    try {
      await api.setProjectKbConfig(project.id, providerId, model.trim() || null);
      await refreshProjects();
      await reload();
      setSummary(null);
    } catch (e) {
      setError(String(e));
      return;
    } finally {
      setSavingCfg(false);
    }
    // "Apply & rebuild": the app rebuilds the index in the background; follow it until it is done.
    if (providerId && model.trim() && hasDir) {
      setIndexing(true);
      try {
        while (open.current && await reload()) await new Promise((r) => setTimeout(r, 700));
      } finally {
        setIndexing(false); await refreshProjects();
      }
    }
  }

  async function runIndex() {
    setIndexing(true);
    setError(null);
    setSummary(null);
    try {
      const s = await api.indexProjectKnowledge(project.id);
      setSummary(s);
      await refreshProjects();
      await reload();
    } catch (e) {
      setError(String(e));
    } finally {
      setIndexing(false);
    }
  }

  async function clearAll() {
    if (!(await ask({ name: `${project.name}’s files`, action: "Forget", detail: "Chats can't search them until you read the folder again. The files themselves stay." }))) return;
    await api.clearProjectKnowledge(project.id);
    await refreshProjects();
    await reload();
    setSummary(null);
  }

  async function removeDoc(id: string, path: string) {
    if (!(await ask({ name: path, action: "Remove", detail: "Chats can't search it until you press Read again. The file itself stays." }))) return;
    await api.removeKnowledgeDocument(id);
    await refreshProjects();
    await reload();
  }

  const indexed = !!project.kbIndexedAt;

  return (
    <div>
      {askDialog}
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Reads the folder's files once so chats can search them by words. With an embedding model they search by meaning too; to keep it on this computer, add Ollama and pick <code className="rounded bg-[var(--color-bg)] px-1">nomic-embed-text</code>.</p>

      {/* Embedding provider + model */}
      <div className="mb-2 grid grid-cols-2 gap-2">
        <label className="block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Reads them with</div>
          <select
            value={providerId ?? ""}
            onChange={(e) => setProviderId(e.target.value || null)}
            className="input"
          >
            <option value="">None</option>
            {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label className="block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Embedding model</div>
          <input
            value={model}
            onChange={(e) => setModel(e.target.value)}
            list={`kb-models-${project.id}`}
            placeholder="e.g. text-embedding-3-small"
            className="input"
            disabled={!providerId}
          />
          <datalist id={`kb-models-${project.id}`}>
            {modelOptions.map((m) => <option key={m} value={m} />)}
          </datalist>
        </label>
      </div>

      {dirty && (
        <div className="mb-2 flex items-start gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-2xs text-[var(--color-text-muted)]">
          <AlertTriangle size={12} className="mt-0.5 shrink-0 text-amber-500" />
          <span>
            {indexed
              ? "This reads every file again with the new model."
              : "Apply the model, then read the folder."}
          </span>
        </div>
      )}

      <div className="mb-3 flex flex-wrap items-center gap-2">
        {dirty && (
          <button
            onClick={saveConfig}
            disabled={savingCfg}
            className={`rounded px-2.5 py-1 text-xs ${PRIMARY_ACTION}`}
          >
            {savingCfg ? "Applying…" : "Apply and read again"}
          </button>
        )}
        <button
          onClick={runIndex}
          disabled={indexing || dirty || !hasDir}
          title={
            !hasDir ? "Choose the project's folder first."
              : dirty ? "Apply the model change above first."
              : "Read the folder's files again."
          }
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
        >
          {indexing ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
          {indexing ? "Reading…" : indexed ? "Read again" : "Read the folder"}
        </button>
        {status && status.documentCount > 0 && (
          <button
            onClick={() => void clearAll().catch(reportError("Couldn't clear it"))}
            className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)]"
          >
            <Trash2 size={11} /> Clear
          </button>
        )}
      </div>

      {!hasDir && (
        <div className="mb-2 text-2xs italic text-[var(--color-text-muted)]">
          Choose a folder under Folder and checks first.
        </div>
      )}

      {/* Status line */}
      {status && (
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">
          {status.documentCount > 0 ? (
            <>
              {status.documentCount} {status.documentCount === 1 ? "file" : "files"}, {status.chunkCount} {status.chunkCount === 1 ? "passage" : "passages"}
              {project.kbIndexedAt ? `, read ${new Date(project.kbIndexedAt).toLocaleString()}` : ""}
            </>
          ) : (
            <>Not read yet.</>
          )}
        </div>
      )}

      {/* Last run summary */}
      {summary && (
        <div className="mb-2 text-2xs text-[var(--color-text-muted)]">
          Read {summary.indexed}, unchanged {summary.unchanged}, removed {summary.removed}
          {summary.failed > 0 ? `, failed ${summary.failed}` : ""} · {summary.totalChunks} new passage{summary.totalChunks === 1 ? "" : "s"}.
          {summary.errors.length > 0 && (
            <ul className="mt-1 list-disc pl-4 text-[var(--color-danger-ink)]">
              {summary.errors.slice(0, 5).map((e, i) => <li key={i}>{e}</li>)}
            </ul>
          )}
        </div>
      )}

      <ErrorNote error={error} className="mb-2 text-2xs text-[var(--color-danger-ink)]" />

      {/* Document viewer */}
      {docs.length > 0 && (
        <div>
          <button
            onClick={() => setShowDocs((v) => !v)}
            className="text-2xs text-[var(--color-accent)] hover:underline"
          >
            {showDocs ? "Hide" : "Show"} the files read ({docs.length})
          </button>
          {showDocs && (
            <div className="mt-1 max-h-44 overflow-y-auto rounded border border-[var(--color-border)]">
              {docs.map((d) => (
                <div
                  key={d.id}
                  className="group flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5 last:border-b-0"
                >
                  <FileText size={12} className="shrink-0 text-[var(--color-text-muted)]" />
                  <span className="min-w-0 flex-1 truncate font-mono text-2xs" title={d.path}>{d.path}</span>
                  {d.status === "error" ? (
                    <span className="shrink-0 text-2xs text-[var(--color-danger-ink)]" title={d.error ?? ""}>error</span>
                  ) : (
                    <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">{d.chunkCount} {d.chunkCount === 1 ? "passage" : "passages"}</span>
                  )}
                  <button
                    onClick={() => void removeDoc(d.id, d.path).catch(reportError("Couldn't take the file off"))}
                    className="shrink-0 text-[var(--color-text-muted)] opacity-0 transition hover:text-[var(--color-danger-ink)] focus-visible:opacity-100 group-hover:opacity-100 coarse:opacity-100"
                    title="Stop searching this file"
                    aria-label={`Stop searching ${d.path}`}
                  >
                    <X size={11} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Per-project default for knowledge in new chats. */}
      <div className="mt-3 border-t border-[var(--color-border)] pt-3">
        <label className="flex items-center justify-between gap-2 text-xs">
          <span className="text-[var(--color-text-muted)]">Knowledge in new chats</span>
          <select
            value={project.kbDefaultEnabled === null ? "inherit" : project.kbDefaultEnabled ? "on" : "off"}
            onChange={(e) => {
              const v = e.target.value;
              void api.setProjectKbDefault(project.id, v === "inherit" ? null : v === "on").then(refreshProjects).catch(reportError("Couldn't change it"));
            }}
            className="input w-32"
          >
            <option value="inherit">As in Settings</option>
            <option value="on">On</option>
            <option value="off">Off</option>
          </select>
        </label>
        <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
          Whether new chats here can search the files from the first message.
        </div>
      </div>
    </div>
  );
}

// ─── Tags tab ─────────────────────────────────────────────────────────────────

function TagsTab({
  tags,
  onSaved,
  onDeleted,
}: {
  tags: Tag[];
  onSaved: () => void;
  onDeleted: () => void;
}) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [isNew, setIsNew] = useState(false);
  const selected = tags.find((t) => t.id === selectedId) ?? null;
  const showForm = isNew || selectedId !== null;

  // The window stays, on the new tag (TagForm's `onLanded` has chosen it), as it does for a new project.
  async function onSaveTag(_saved: Tag) { await onSaved(); }
  async function onDeleteTag() { await onDeleted(); setSelectedId(null); setIsNew(false); }

  return (
    <MasterDetail
      open={showForm}
      onBack={() => { setSelectedId(null); setIsNew(false); }}
      backLabel="All tags"
      list={
        <>
          <div className="border-b border-[var(--color-border)] p-2">
            <button
              onClick={() => { setSelectedId(null); setIsNew(true); }}
              className={`flex w-full items-center justify-center gap-1.5 rounded border border-dashed py-2 text-xs transition ${
                isNew ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              }`}
            >
              <Plus size={12} /> New tag
            </button>
          </div>
          <div className="flex-1 overflow-y-auto py-1">
            {tags.length === 0 && <div className="px-3 py-4 text-xs text-[var(--color-text-muted)]">No tags yet.</div>}
            {tags.map((t) => {
              const isSelected = t.id === selectedId && !isNew;
              return (
                <button
                  type="button"
                  key={t.id}
                  onClick={() => { setSelectedId(t.id); setIsNew(false); }}
                  aria-current={isSelected || undefined}
                  className={`flex w-full cursor-pointer items-center gap-3 px-3 py-2 text-left transition coarse:py-3 ${isSelected ? "bg-[var(--color-panel-hover)]" : "hover:bg-[var(--color-panel-hover)]"}`}
                >
                  <span className="h-3 w-3 shrink-0 rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
                  <span className="truncate text-sm">{t.name}</span>
                </button>
              );
            })}
          </div>
        </>
      }
      detail={
        showForm ? (
          <KeptScope key={isNew ? "new" : "made"} chat={isNew ? NEW_TAG : undefined} id="form">
            <TagForm tag={isNew ? null : selected} onSaved={onSaveTag} onLanded={(t) => { setSelectedId(t.id); setIsNew(false); }} onDeleted={onDeleteTag} />
          </KeptScope>
        ) : (
          <div className="flex flex-1 items-center justify-center text-sm text-[var(--color-text-muted)]">
            Pick a tag to change, or make a new one.
          </div>
        )
      }
    />
  );
}

function TagForm({
  tag,
  onSaved,
  onLanded,
  onDeleted,
}: {
  tag: Tag | null;
  onSaved: (t: Tag) => void;
  /** It was made by an earlier press whose answer was lost: shown, as nobody pressed anything now. */
  onLanded: (t: Tag) => void;
  onDeleted: () => void;
}) {
  // Kept while it is a new tag, as a new project is.
  const [name, setName] = useKept("name", "");
  const [color, setColor] = useKept<string | null>("color", null);
  const [contextSnippet, setContextSnippet] = useKept("contextSnippet", "");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const refreshTags = useApp((s) => s.refreshTags);

  const [step] = useState(() => keepInStep<{ name: string; color: string | null; contextSnippet: string }>());
  const stored = (t: Tag) => ({ ...t, contextSnippet: t.contextSnippet ?? "" });
  const form = () => ({ name, color, contextSnippet });

  useEffect(() => {
    const f = step.arrived(tag && stored(tag), form);
    if (!f) return;
    setName(f.name); setColor(f.color); setContextSnippet(f.contextSnippet);
  }, [tag?.id, tag?.updatedAt]);

  const make = useMaker(tag ? null : form, (f, id) => api.upsertTag({ id, name: f.name.trim(), color: f.color, contextSnippet: f.contextSnippet.trim() || null }),
    useKept<Makes | null>("makes", null), useApp((s) => s.tags), (t) => { forgetKept([NEW_TAG]); onLanded(t); });
  async function onCreate() {
    if (!name.trim()) return;
    setSaving(true);
    try {
      const saved = await make();
      forgetKept([NEW_TAG]);
      onSaved(saved);
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
    } finally { setSaving(false); }
  }

  // An existing tag saves itself; see ProjectEditor.
  const dropSave = useAutosave(tag?.id, tag?.id && name.trim() ? async () => {
    try {
      if (await step.save(tag.id, form(), (f, at) => { setSaving(true); return api.upsertTag({ id: tag.id, name: f.name.trim(), color: f.color, contextSnippet: f.contextSnippet.trim() || null }, at); }, async () => (await api.listTags()).filter((t) => t.id === tag.id).map(stored)[0])) await refreshTags();
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
      throw e;
    } finally { setSaving(false); }
  } : null, [name, color, contextSnippet]);

  const [ask, askDialog] = useConfirmDelete();
  async function onDelete() {
    if (!tag || !(await ask({ name: tag.name, detail: "It comes off every chat that has it, and its note to the model is deleted. This can't be undone." }))) return;
    await api.deleteTag(tag.id);
    dropSave();
    onDeleted();
  }

  const activeColor = color ?? "var(--color-accent)";

  return (
    <>
      {askDialog}
      <div className="flex-1 overflow-y-auto p-4">
        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name</div>
          <input value={name} onChange={(e) => setName(e.target.value)} onBlur={() => { if (tag && !name.trim()) setName(tag.name); }} className="input" />
        </label>

        <div className="mb-4">
          <ColorPicker value={color} onChange={setColor} clearLabel="Use default" />
        </div>

        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">
            Note to the model
            <span className="ml-2 font-normal text-[var(--color-text-muted)]">(sent in chats that have this tag)</span>
          </div>
          <textarea value={contextSnippet} onChange={(e) => setContextSnippet(e.target.value)} rows={6}
            className="input font-mono text-xs"
            placeholder="e.g. This conversation relates to legal matters. Always include appropriate disclaimers."
          />
        </label>
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
        {tag && (saveError ? (
          <ErrorNote error={saveError} context="Not saved" className="mr-auto text-2xs text-[var(--color-danger-ink)]" />
        ) : (
          <span className="mr-auto text-2xs text-[var(--color-text-muted)]">
            {saving ? "Saving…" : "Changes save as you make them"}
          </span>
        ))}
        {tag && (
          <button onClick={() => void onDelete().catch(reportError("Couldn't delete the tag"))} className="flex items-center gap-1 rounded border border-[var(--color-danger)] px-3 py-1.5 text-xs text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)] hover:text-white">
            <Trash2 size={12} /> Delete
          </button>
        )}
        {!tag && (
          <button onClick={onCreate} disabled={saving || !name.trim()} className="rounded px-3 py-1.5 text-xs text-white disabled:opacity-50" style={{ background: activeColor }}>
            Create tag
          </button>
        )}
      </div>
    </>
  );
}
