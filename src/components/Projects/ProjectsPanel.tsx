import { keepInStep } from "@/lib/rebase";
import { useEffect, useState, type ReactNode } from "react";
import { DeleteProjectDialog, useConfirmDelete } from "@/components/common/ConfirmDelete";
import { X, Plus, Trash2, Folder, FolderOpen, Database, RefreshCw, FileText, Loader2, AlertTriangle, ChevronLeft, GraduationCap, PenTool } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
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
import { ErrorNote } from "@/components/common/ErrorNote";
import { EmptyState } from "@/components/common/EmptyState";
import { reportError } from "@/lib/reportError";
import { useZoneModel } from "@/lib/useZoneModel";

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

  return (
    <Modal
      onClose={closeProjectsPanel}
      header={
        <div className="flex items-center gap-1">
          {(["projects", "tags"] as const).map((t) => (
            <button
              key={t}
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
  const [selectedId, setSelectedId] = useState<string | null>(initNew ? null : initId ?? null);
  const [isNew, setIsNew] = useState(initNew);
  const narrow = useIsNarrow();
  // A wide pane opens on the first project rather than an empty "pick one"; the phone keeps the list first.
  const shownId = selectedId ?? (narrow || isNew ? null : projects[0]?.id ?? null);
  const selected = projects.find((p) => p.id === shownId) ?? null;
  const showForm = isNew || shownId !== null;

  async function onSaveProject(_saved: Project) {
    await onSaved();
    closeProjectsPanel();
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
            {projects.map((p, i) => {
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
                  tabIndex={rovingTab(isSelected, i, projects.some((q) => q.id === shownId) && !isNew)}
                  className={`flex w-full cursor-pointer items-center gap-2 px-2 py-2 text-left transition coarse:py-3 ${
                    isSelected ? "bg-[var(--color-panel-hover)]" : "hover:bg-[var(--color-panel-hover)]"
                  }`}
                >
                  <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded" style={{ background: color }}>
                    <Icon size={13} color="white" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-sm font-medium">{p.name}</div>
                  </div>
                </button>
              );
            })}
          </div>
        </>
      }
      detail={
        showForm ? (
          <ProjectForm
            project={isNew ? null : selected}
            zones={zones}
            onSaved={onSaveProject}
            onDeleted={onDeleteProject}
          />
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
  defaultContextEnabled: p?.defaultContextEnabled ?? false,
  lintCommand: p?.lintCommand ?? "",
  testCommand: p?.testCommand ?? "",
  studyMode: p?.studyMode ?? false,
  approvals: p ? parseApprovals(p.approvals) : EMPTY_APPROVALS,
  spendLimit: p?.spendLimit == null ? "" : String(p.spendLimit),
  review: p ? parseReview(p.review) : null,
});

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
  const [name, setName] = useState("");
  const [icon, setIcon] = useState<string | null>(null);
  const [accentColor, setAccentColor] = useState<string | null>(null);
  const [defaultZoneId, setDefaultZoneId] = useState<string | null>(null);
  const [contextSnippet, setContextSnippet] = useState("");
  const [directory, setDirectory] = useState<string | null>(null);
  const [defaultContextEnabled, setDefaultContextEnabled] = useState(false);
  const [lintCommand, setLintCommand] = useState("");
  const [testCommand, setTestCommand] = useState("");
  const [studyMode, setStudyMode] = useState(false);
  const [approvals, setApprovals] = useState<ApprovalPolicy>(EMPTY_APPROVALS);
  const [spendLimit, setSpendLimit] = useState("");
  // The reviewer (0.24): null follows Settings → Runs → Reviewer.
  const [review, setReview] = useState<ReviewSetting | null>(null);
  const [drawing, setDrawing] = useState(false);
  const [drawError, setDrawError] = useState<unknown>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const refreshProjects = useApp((s) => s.refreshProjects);
  // A change made elsewhere (an agent's app_control call, another window) comes into the form under what is typed
  // here and not saved yet, or the next autosave would put the old values back over it.
  const [step] = useState(() => keepInStep<ReturnType<typeof toForm>>());
  const form = () => ({ name, icon, accentColor, defaultZoneId, contextSnippet, directory, defaultContextEnabled, lintCommand, testCommand, studyMode, approvals, spendLimit, review });

  useEffect(() => {
    const news = step.arrived(project && { ...toForm(project), id: project.id, updatedAt: project.updatedAt }, form);
    if (project && !news) return;
    const f = news ?? toForm(null);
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
      // Blank inherits the global limit; anything not a whole number is too.
      spendLimit: /^\d+$/.test(f.spendLimit.trim()) ? Number(f.spendLimit.trim()) : null,
      review: f.review ? JSON.stringify(f.review) : null,
    };
  }

  async function onCreate() {
    if (!name.trim()) return;
    setSaving(true);
    try {
      onSaved(await api.upsertProject(payload()));
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
    } finally { setSaving(false); }
  }

  // An existing project saves itself, like the zone and provider editors. The
  // debounce is what makes switching projects safe — see ZoneForm.
  useAutosave(project?.id, project?.id && name.trim() ? async () => {
    setSaving(true);
    try {
      await step.save(project!.id, form(), (f) => api.upsertProject(payload(f)));
      await refreshProjects();
      setSaveError(null);
    } catch (e) {
      console.error("project autosave failed", e);
      setSaveError(e);
    } finally { setSaving(false); }
  } : null, [name, icon, accentColor, defaultZoneId, contextSnippet, directory, defaultContextEnabled, lintCommand, testCommand, studyMode, approvals, spendLimit, review]);

  const [askDelete, setAskDelete] = useState(false);
  const chats = useApp((s) => s.chats);
  const refreshChats = useApp((s) => s.refreshChats);
  // The same choice as the sidebar's project delete: keep the chats or take them too.
  async function onDelete(deleteChats: boolean) {
    setAskDelete(false);
    if (!project) return;
    await api.deleteProject(project.id, deleteChats);
    await refreshChats();
    onDeleted();
  }

  return (
    <>
      {askDelete && project && (
        <DeleteProjectDialog
          project={project}
          chatCount={chats.filter((c) => c.projectId === project.id).length}
          onKeepChats={() => void onDelete(false).catch(reportError("Couldn't delete the project"))}
          onDeleteChats={() => void onDelete(true).catch(reportError("Couldn't delete the project"))}
          onCancel={() => setAskDelete(false)}
        />
      )}
      <div className="flex-1 overflow-y-auto p-4">
        {/* Name + icon preview */}
        <div className="mb-3 flex items-end gap-3">
          <div className="flex-1">
            <label className="mb-3 block">
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name</div>
              <input value={name} onChange={(e) => setName(e.target.value)} className="input" />
            </label>
          </div>
          <div className="mb-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-lg shadow-sm" style={{ background: activeColor }}>
            <PreviewIcon size={18} color="white" />
          </div>
        </div>

        {/* Identity: the same side-by-side icon + colour pair the zone editor
            uses, from the same two controls. */}
        <div className="mb-4 grid grid-cols-2 gap-3 narrow:grid-cols-1">
          <div>
            <IconPicker value={icon} onChange={setIcon} activeColor={activeColor} />
            {project && (
              <button
                type="button"
                disabled={drawing}
                onClick={async () => {
                  setDrawing(true);
                  setDrawError(null);
                  try {
                    const drawn = await api.drawProjectIcon(project.id);
                    // Taken into the form, or the next autosave would put the
                    // old icon straight back.
                    setIcon(drawn.icon ?? null);
                    await refreshProjects();
                  } catch (e) {
                    setDrawError(e);
                  } finally {
                    setDrawing(false);
                  }
                }}
                title="Have the model draw an icon. It's kept under Generated."
                className="mt-1 flex items-center gap-1 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)] disabled:opacity-60"
              >
                {drawing ? <Loader2 size={11} className="animate-spin" /> : <PenTool size={11} />}
                {drawing ? "Drawing…" : "Draw an icon with AI"}
              </button>
            )}
            {drawError ? <ErrorNote error={drawError} context="Couldn't draw an icon" className="mt-1 text-2xs text-[var(--color-danger)]" /> : null}
          </div>
          <ColorPicker value={accentColor} onChange={setAccentColor} />
        </div>

        {/* Default zone */}
        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Default zone for new chats</div>
          <select value={defaultZoneId ?? ""} onChange={(e) => setDefaultZoneId(e.target.value || null)} className="input">
            <option value="">— inherit global default —</option>
            {zones.map((z: Zone) => <option key={z.id} value={z.id}>{z.name} · {zoneModel(z)}</option>)}
          </select>
        </label>

        {/* Study mode — changes what every chat in the project may answer
            from, so it sits up here with the other things that define the
            project rather than down among the checks. */}
        <div
          onClick={() => setStudyMode((v) => !v)}
          className="mb-3 flex cursor-pointer items-center justify-between rounded border border-[var(--color-border)] px-3 py-2.5 hover:border-[var(--color-accent)]"
        >
          <div className="flex items-start gap-2">
            <GraduationCap size={15} className="mt-0.5 shrink-0 text-[var(--color-text-muted)]" />
            <div>
              <div className="text-sm font-medium">Study project</div>
              <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">
                Chats answer only from this project's sources. Adds flashcards, quizzes and a Study tab.
              </div>
            </div>
          </div>
          <button
            onClick={(e) => { e.stopPropagation(); setStudyMode((v) => !v); }}
            aria-pressed={studyMode}
            aria-label="Study project"
            className={`relative h-5 w-9 flex-shrink-0 rounded-full transition-colors ${studyMode ? "bg-[var(--color-accent)]" : "bg-[var(--color-border)]"}`}
          >
            <span className={`absolute left-0.5 top-0.5 h-4 w-4 rounded-full bg-white shadow transition-all duration-200 ${studyMode ? "translate-x-4" : ""}`} />
          </button>
        </div>

        {!ALONE && (<>
        {/* Project directory */}
        <div className="mb-3">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">
            Project directory
            <span className="ml-2 font-normal opacity-60">(file_system tool reads run from here)</span>
          </div>
          {remote ? (
            <>
              <input
                value={directory ?? ""}
                onChange={(e) => setDirectory(e.target.value.trim() || null)}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                placeholder="C:\\Users\\you\\code\\thing"
                className="input font-mono text-xs"
              />
              <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
                A path on the computer, not on this device — the file tools run at the other end.
              </p>
            </>
          ) : (
            <div className="flex items-center gap-2 narrow:flex-col narrow:items-stretch">
              <button
                onClick={pickDirectory}
                className="flex shrink-0 items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                <FolderOpen size={13} /> Choose folder…
              </button>
              {directory ? (
                <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5">
                  <Folder size={12} className="shrink-0 text-[var(--color-text-muted)]" />
                  <span className="truncate font-mono text-xs" title={directory}>{directory}</span>
                  <button
                    onClick={() => setDirectory(null)}
                    className="ml-auto shrink-0 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                    title="Clear directory"
                  >
                    <X size={12} />
                  </button>
                </div>
              ) : (
                <span className="text-xs text-[var(--color-text-muted)]">No directory set</span>
              )}
            </div>
          )}
        </div>
        </>)}

        {/* Context snippet */}
        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">
            Context snippet
            <span className="ml-2 font-normal opacity-60">(prepended to system prompt when enabled per-chat)</span>
          </div>
          <textarea
            value={contextSnippet}
            onChange={(e) => setContextSnippet(e.target.value)}
            rows={5}
            className="input font-mono text-xs"
            placeholder="e.g. You are working in the context of the Work project. Always respond professionally."
          />
        </label>

        {/* Default context on */}
        <div
          onClick={() => setDefaultContextEnabled((v) => !v)}
          className="flex cursor-pointer items-center justify-between rounded border border-[var(--color-border)] px-3 py-2.5 hover:border-[var(--color-accent)]"
        >
          <div>
            <div className="text-sm font-medium">Enable context by default</div>
            <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">
              New chats in this project will start with the context snippet active
            </div>
          </div>
          <button
            type="button" role="switch" aria-checked={defaultContextEnabled} aria-label="Enable context by default"
            onClick={(e) => { e.stopPropagation(); setDefaultContextEnabled((v) => !v); }}
            className={`relative h-5 w-9 flex-shrink-0 rounded-full transition-colors ${defaultContextEnabled ? "bg-[var(--color-accent)]" : "bg-[var(--color-border)]"}`}
          >
            <span className={`absolute left-0.5 top-0.5 h-4 w-4 rounded-full bg-white shadow transition-all duration-200 ${defaultContextEnabled ? "translate-x-4" : ""}`} />
          </button>
        </div>

        {!ALONE && (<>
        {/* Checks (0.14.5) — what turns "done" into evidence. */}
        <div className="mt-3">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">
            Checks after an edit
          </div>
          <div className="grid gap-2 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-2xs font-medium">Lint / typecheck</span>
              <input
                value={lintCommand}
                onChange={(e) => setLintCommand(e.target.value)}
                spellCheck={false}
                placeholder="npm run typecheck"
                className="input font-mono text-xs"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-2xs font-medium">Tests</span>
              <input
                value={testCommand}
                onChange={(e) => setTestCommand(e.target.value)}
                spellCheck={false}
                placeholder="npm test"
                className="input font-mono text-xs"
              />
            </label>
          </div>
          <p className="mt-1 text-2xs text-[var(--color-text-muted)]">One command per line, run after each turn's edits. Failures go back to the model.</p>
        </div>
        </>)}

        {/* Permissions (0.20.0): what every chat here may do without asking.
            Shown so whatever an agent set through app_control is visible. */}
        <div className="mt-3">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Approvals for chats in this project</div>
          <p className="mb-2 text-2xs text-[var(--color-text-muted)]">Inherit follows Settings → Approvals; a zone's own overrides still win.</p>
          <ApprovalsEditor value={approvals} onChange={setApprovals} withPlanEntry />
          <label className="mt-2 flex items-center justify-between gap-2 text-xs">
            <span className="text-[var(--color-text-muted)]">Session token limit</span>
            <input
              value={spendLimit}
              onChange={(e) => setSpendLimit(e.target.value)}
              inputMode="numeric"
              placeholder="Global default"
              className="input w-36"
            />
          </label>
          <p className="mt-1 text-2xs text-[var(--color-text-muted)]">For chats with no limit of their own. 0 = unmetered.</p>
        </div>

        {!ALONE && (<>
        {/* The reviewer (0.24): off unless this project or Settings turns it on. */}
        <div className="mt-3">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Reviewer</div>
          <select
            value={review ? (review.enabled ? "on" : "off") : "inherit"}
            onChange={(e) => {
              const v = e.target.value;
              setReview(v === "inherit" ? null : { ...(review ?? {}), enabled: v === "on" });
            }}
            className="input text-xs"
            data-testid="project-review"
          >
            <option value="inherit">Follow Settings ({appReview?.enabled ? "on" : "off"})</option>
            <option value="on">On for this project</option>
            <option value="off">Off for this project</option>
          </select>
          {review?.enabled && (
            <div className="mt-2">
              <ReviewerModel value={review} onChange={setReview} />
            </div>
          )}
          <p className="mt-1 text-2xs text-[var(--color-text-muted)]">A read-only agent checks file changes and flags problems.</p>
        </div>
        </>)}

        {!ALONE && (<>
        {/* Knowledge (RAG) — only for saved projects, since indexing needs a
            persisted project id + directory. */}
        {project ? (
          <KnowledgeSection project={project} />
        ) : (
          <div className="mt-4 rounded border border-dashed border-[var(--color-border)] px-3 py-2.5 text-xs text-[var(--color-text-muted)]">
            <Database size={13} className="mb-1 inline" /> Set up Knowledge here once the project has a directory.
          </div>
        )}
        </>)}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
        {project && (saveError ? (
          <ErrorNote error={saveError} context="Not saved" className="mr-auto text-2xs text-[var(--color-danger)]" />
        ) : (
          <span className="mr-auto text-2xs text-[var(--color-text-muted)]">
            {saving ? "Saving…" : "Changes save as you make them"}
          </span>
        ))}
        {project && (
          <button onClick={() => setAskDelete(true)} className="flex items-center gap-1 rounded border border-[var(--color-danger)] px-3 py-1.5 text-xs text-[var(--color-danger)] hover:bg-[var(--color-danger)] hover:text-white">
            <Trash2 size={12} /> Delete
          </button>
        )}
        {!project && (
          <button onClick={onCreate} disabled={saving || !name.trim()} className="rounded px-3 py-1.5 text-xs text-white disabled:opacity-50" style={{ background: activeColor }}>
            Create project
          </button>
        )}
      </div>
    </>
  );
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

  // Saved config on the project; local state is "dirty" until applied.
  const savedProvider = project.kbProviderId;
  const savedModel = project.kbEmbeddingModel ?? "";
  const dirty = (providerId ?? null) !== (savedProvider ?? null) || model.trim() !== savedModel;
  const configured = !!savedProvider && !!savedModel;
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
      reportError("Couldn't load the knowledge base")(e);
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
        while (await reload()) await new Promise((r) => setTimeout(r, 700));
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
    if (!(await ask({ name: `${project.name}’s knowledge index`, action: "Clear", detail: "Every indexed document is removed; the embedding settings are kept." }))) return;
    await api.clearProjectKnowledge(project.id);
    await refreshProjects();
    await reload();
    setSummary(null);
  }

  async function removeDoc(id: string, path: string) {
    if (!(await ask({ name: path, action: "Remove", detail: "It leaves the index until the next Re-index finds it in the folder again." }))) return;
    await api.removeKnowledgeDocument(id);
    await refreshProjects();
    await reload();
  }

  const indexed = !!project.kbIndexedAt;

  return (
    <div className="mt-4 rounded-lg border border-[var(--color-border)] p-3">
      {askDialog}
      <div className="mb-2 flex items-center gap-2">
        <Database size={14} className="text-[var(--color-accent)]" />
        <span className="text-sm font-medium">Knowledge (document search)</span>
      </div>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Lets zones search this project's files. For a local model, add Ollama and pick <code className="rounded bg-[var(--color-bg)] px-1">nomic-embed-text</code>.</p>

      {/* Embedding provider + model */}
      <div className="mb-2 grid grid-cols-2 gap-2">
        <label className="block">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Embedding provider</div>
          <select
            value={providerId ?? ""}
            onChange={(e) => setProviderId(e.target.value || null)}
            className="input"
          >
            <option value="">— none —</option>
            {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label className="block">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Embedding model</div>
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
              ? "Applying this discards the current index and rebuilds it with the new model."
              : "Apply the embedding settings, then index the directory."}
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
            {savingCfg ? "Applying…" : "Apply & rebuild"}
          </button>
        )}
        <button
          onClick={runIndex}
          disabled={indexing || !configured || dirty || !hasDir}
          title={
            !hasDir ? "Set a project directory first."
              : !configured ? "Choose an embedding provider and model first."
              : dirty ? "Apply the embedding change first."
              : "Walk the directory and (re)build the index."
          }
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
        >
          {indexing ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
          {indexing ? "Indexing…" : indexed ? "Re-index" : "Index directory"}
        </button>
        {status && status.documentCount > 0 && (
          <button
            onClick={clearAll}
            className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-danger)] hover:text-[var(--color-danger)]"
          >
            <Trash2 size={11} /> Clear
          </button>
        )}
      </div>

      {!hasDir && (
        <div className="mb-2 text-2xs italic text-[var(--color-text-muted)]">
          This project has no directory set — choose one above and save the project first.
        </div>
      )}

      {/* Status line */}
      {status && (
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">
          {status.documentCount > 0 ? (
            <>
              {status.documentCount} document{status.documentCount === 1 ? "" : "s"} ·{" "}
              {status.chunkCount} chunk{status.chunkCount === 1 ? "" : "s"}
              {project.kbDimensions ? ` · ${project.kbDimensions}-dim` : ""}
              {project.kbIndexedAt ? ` · indexed ${new Date(project.kbIndexedAt).toLocaleString()}` : ""}
            </>
          ) : (
            <>Not indexed yet.</>
          )}
        </div>
      )}

      {/* Last run summary */}
      {summary && (
        <div className="mb-2 text-2xs text-[var(--color-text-muted)]">
          Indexed {summary.indexed}, unchanged {summary.unchanged}, removed {summary.removed}
          {summary.failed > 0 ? `, failed ${summary.failed}` : ""} · {summary.totalChunks} new chunks.
          {summary.errors.length > 0 && (
            <ul className="mt-1 list-disc pl-4 text-[var(--color-danger)]">
              {summary.errors.slice(0, 5).map((e, i) => <li key={i}>{e}</li>)}
            </ul>
          )}
        </div>
      )}

      <ErrorNote error={error} className="mb-2 text-2xs text-[var(--color-danger)]" />

      {/* Document viewer */}
      {docs.length > 0 && (
        <div>
          <button
            onClick={() => setShowDocs((v) => !v)}
            className="text-2xs text-[var(--color-accent)] hover:underline"
          >
            {showDocs ? "Hide" : "Show"} indexed documents ({docs.length})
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
                    <span className="shrink-0 text-2xs text-[var(--color-danger)]" title={d.error ?? ""}>error</span>
                  ) : (
                    <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">{d.chunkCount} ch.</span>
                  )}
                  <button
                    onClick={() => void removeDoc(d.id, d.path)}
                    className="shrink-0 text-[var(--color-text-muted)] opacity-0 transition hover:text-[var(--color-danger)] group-hover:opacity-100"
                    title="Remove from index"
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
            onChange={async (e) => {
              const v = e.target.value;
              await api.setProjectKbDefault(project.id, v === "inherit" ? null : v === "on");
              await refreshProjects();
            }}
            className="input w-32"
          >
            <option value="inherit">Use global default</option>
            <option value="on">On</option>
            <option value="off">Off</option>
          </select>
        </label>
        <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
          Whether chats in this project start with the <code className="rounded bg-[var(--color-bg)] px-1">search_local_files</code> tool available from the first message.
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
  const closeProjectsPanel = useApp((s) => s.closeProjectsPanel);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [isNew, setIsNew] = useState(false);
  const selected = tags.find((t) => t.id === selectedId) ?? null;
  const showForm = isNew || selectedId !== null;

  async function onSaveTag(_saved: Tag) { await onSaved(); closeProjectsPanel(); }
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
              <Plus size={12} /> New Tag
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
                  className={`flex w-full cursor-pointer items-center gap-2 px-2 py-2 text-left transition coarse:py-3 ${isSelected ? "bg-[var(--color-panel-hover)]" : "hover:bg-[var(--color-panel-hover)]"}`}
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
          <TagForm tag={isNew ? null : selected} onSaved={onSaveTag} onDeleted={onDeleteTag} />
        ) : (
          <div className="flex flex-1 items-center justify-center text-sm text-[var(--color-text-muted)]">
            Select a tag to edit, or create a new one.
          </div>
        )
      }
    />
  );
}

function TagForm({
  tag,
  onSaved,
  onDeleted,
}: {
  tag: Tag | null;
  onSaved: (t: Tag) => void;
  onDeleted: () => void;
}) {
  const [name, setName] = useState("");
  const [color, setColor] = useState<string | null>(null);
  const [contextSnippet, setContextSnippet] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const refreshTags = useApp((s) => s.refreshTags);

  useEffect(() => {
    if (tag) { setName(tag.name); setColor(tag.color ?? null); setContextSnippet(tag.contextSnippet ?? ""); }
    else { setName(""); setColor(null); setContextSnippet(""); }
  }, [tag?.id]);

  async function onCreate() {
    if (!name.trim()) return;
    setSaving(true);
    try {
      const saved = await api.upsertTag({ id: tag?.id, name: name.trim(), color, contextSnippet: contextSnippet.trim() || null });
      onSaved(saved);
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
    } finally { setSaving(false); }
  }

  // An existing tag saves itself; see ProjectEditor.
  useEffect(() => {
    if (!tag?.id || !name.trim()) return;
    const timer = setTimeout(async () => {
      setSaving(true);
      try {
        await api.upsertTag({ id: tag.id, name: name.trim(), color, contextSnippet: contextSnippet.trim() || null });
        await refreshTags();
        setSaveError(null);
      } catch (e) {
        console.error("tag autosave failed", e);
        setSaveError(e);
      } finally { setSaving(false); }
    }, 600);
    return () => clearTimeout(timer);
  }, [tag?.id, name, color, contextSnippet]);

  async function onDelete() {
    if (!tag) return;
    await api.deleteTag(tag.id);
    onDeleted();
  }

  const activeColor = color ?? "var(--color-accent)";

  return (
    <>
      <div className="flex-1 overflow-y-auto p-4">
        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name</div>
          <input value={name} onChange={(e) => setName(e.target.value)} className="input" />
        </label>

        <div className="mb-4">
          <ColorPicker value={color} onChange={setColor} clearLabel="Use default" />
        </div>

        <label className="mb-3 block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">
            Context snippet
            <span className="ml-2 font-normal opacity-60">(injected when enabled on a chat)</span>
          </div>
          <textarea value={contextSnippet} onChange={(e) => setContextSnippet(e.target.value)} rows={6}
            className="input font-mono text-xs"
            placeholder="e.g. This conversation relates to legal matters. Always include appropriate disclaimers."
          />
        </label>
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
        {tag && (saveError ? (
          <ErrorNote error={saveError} context="Not saved" className="mr-auto text-2xs text-[var(--color-danger)]" />
        ) : (
          <span className="mr-auto text-2xs text-[var(--color-text-muted)]">
            {saving ? "Saving…" : "Changes save as you make them"}
          </span>
        ))}
        {tag && (
          <button onClick={onDelete} className="flex items-center gap-1 rounded border border-[var(--color-danger)] px-3 py-1.5 text-xs text-[var(--color-danger)] hover:bg-[var(--color-danger)] hover:text-white">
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
