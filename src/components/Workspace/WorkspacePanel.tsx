import { phoneStandalone } from "@/lib/remote/phone";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronLeft, ClipboardCheck, ClipboardList, FolderTree, Gauge, Globe, GraduationCap, Lock, MessageSquare, PanelRightClose, Telescope, TerminalSquare } from "lucide-react";
import { useApp, type WorkspaceSection } from "@/store/app";
import { byId } from "@/lib/byId";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { EmptyState } from "@/components/common/EmptyState";
import { ResizeHandle, usePanelWidth } from "@/components/common/ResizeHandle";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { dropTaps } from "@/lib/mobileLayout";
import { usePersistentChoice } from "@/lib/uiState";
import { reportError } from "@/lib/reportError";
import { Toggle } from "@/components/common/Toggle";
import { TaskPanel } from "@/components/Chat/TaskPanel";
import { PlanReview } from "@/components/Chat/PlanReview";
import { approveAndRun, keepPlanning } from "@/components/Chat/PlanStrip";
import { CodeSpans } from "@/components/common/CodeSpans";
import { activate, boardTab, groupOf, openBeside, planTab } from "@/lib/tabLayout";
import { setBoardBack, useBoardBack } from "@/lib/boardBack";
import type { Plan, PlanEntry } from "@/lib/types";
import { parsePlanSteps } from "@/lib/types";
import { ReviewQueue, useReviewSection } from "@/components/Chat/ReviewQueue";
import { ResearchSection, useResearchRuns } from "@/components/Chat/ResearchStrip";
import { TerminalPanel } from "@/components/Chat/TerminalPanel";
import { ContextPanel } from "./ContextPanel";
import { FilesPanel } from "./FilesPanel";
import { ChatSection } from "./ChatSection";
import { StudyPanel, useStudyDue } from "./StudyPanel";
import { BrowserPanel } from "./BrowserPanel";
import { zoneById } from "@/lib/zoneById";

/**
 * The workspace panel (0.17.9): everything that used to pile up between the
 * transcript and the composer, in a column of its own on the right.
 *
 * A plan being drafted, a task list ticking off, a terminal following a build,
 * staged edits waiting for review — each of these earned its place in the chat
 * column one release at a time, and together they left the conversation a
 * strip a few lines high. They are not messages; they are the state of the
 * work, and the state of the work wants a place you can glance at without it
 * scrolling the transcript away. Approvals and `ask_user` stay with the
 * composer: those are questions blocking the turn, and the answer is typed or
 * clicked right there.
 *
 * The panel opens itself when something arrives that needs the user (a filed
 * plan), and otherwise remembers whether it was left open. On a phone it is a
 * drawer over the chat, like the sidebar, rather than a third column.
 */
export function WorkspacePanel() {
  const chatId = useApp((s) => s.activeChatId);
  const open = useApp((s) => s.workspaceOpen);
  const setOpen = useApp((s) => s.setWorkspaceOpen);
  const narrow = useIsNarrow();
  useBackDismiss(narrow && open, () => setOpen(false));
  useEffect(() => (narrow && open ? () => dropTaps() : undefined), [narrow, open]);
  // The column's width is the user's (0.17.10); a file open in the viewer wants
  // more than the 340px it started at.
  const size = usePanelWidth("workspaceWidth", 360, 260);

  // Kept mounted through its closing slide, and drawn collapsed for a frame
  // before opening, so the column animates both ways like the sidebar
  // (0.18.1). It used to appear and vanish in a single frame.
  const [mounted, setMounted] = useState(open);
  const [shown, setShown] = useState(open);
  useEffect(() => {
    if (open) {
      setMounted(true);
      let inner = 0;
      const outer = requestAnimationFrame(() => { inner = requestAnimationFrame(() => setShown(true)); });
      return () => { cancelAnimationFrame(outer); cancelAnimationFrame(inner); };
    }
    setShown(false);
    const t = window.setTimeout(() => setMounted(false), SLIDE_MS);
    return () => window.clearTimeout(t);
  }, [open]);

  if (!chatId || !mounted) return null;

  const body = <PanelBody chatId={chatId} onClose={() => setOpen(false)} />;

  if (narrow) {
    return (
      <>
        <div
          className={`absolute inset-0 z-30 bg-black/40 transition-opacity duration-200 ${shown ? "opacity-100" : "opacity-0"}`}
          onClick={() => setOpen(false)}
        />
        <aside
          className={`absolute inset-y-0 right-0 z-40 flex w-full flex-col border-l border-[var(--color-border)] bg-[var(--color-panel)] shadow-xl transition-transform duration-200 ease-in-out ${
            shown ? "translate-x-0" : "translate-x-full"
          }`}
          // Solid over the chat, as the sidebar's drawer (App.tsx).
          style={{ background: "var(--color-panel)" }}
        >
          {body}
        </aside>
      </>
    );
  }
  return (
    <aside
      className={`relative flex shrink-0 flex-col overflow-hidden bg-[var(--color-panel)] ${
        shown ? "border-l border-[var(--color-border)]" : ""
      } ${size.dragging ? "" : "transition-[width] duration-200 ease-in-out"}`}
      style={{ width: shown ? size.width : 0 }}
    >
      <ResizeHandle
        side="left"
        width={size.width}
        onResize={size.set}
        onDragging={size.setDragging}
        onReset={size.reset}
        label="Resize workspace panel"
      />
      {/* Full width throughout, pinned to the right edge: the column slides
          in and out rather than its contents re-wrapping at every frame. */}
      <div className="flex min-h-0 flex-1 flex-col self-end" style={{ width: size.width }}>
        {body}
      </div>
    </aside>
  );
}

const SLIDE_MS = 200;

export const TABS: { id: WorkspaceSection; label: string; title: string; icon: ReactNode }[] = [
  { id: "chat", label: "Chat", title: "This chat: project, tags, zones", icon: <MessageSquare size={13} /> },
  { id: "plan", label: "Plan", title: "Plans and the task list", icon: <ClipboardList size={13} /> },
  // Only shown in a study project; see `PanelBody`.
  { id: "study", label: "Study", title: "Flashcards due, decks and quizzes", icon: <GraduationCap size={13} /> },
  // Only shown when edits are staged or the review queue is on; see `PanelBody`.
  { id: "review", label: "Review", title: "Edits waiting for your review", icon: <ClipboardCheck size={13} /> },
  { id: "terminals", label: "Term", title: "Terminals", icon: <TerminalSquare size={13} /> },
  { id: "files", label: "Files", title: "The folder this chat works in", icon: <FolderTree size={13} /> },
  { id: "context", label: "Ctx", title: "What the model is given, and what it uses up", icon: <Gauge size={13} /> },
  // Only shown once the chat has researched something; see `PanelBody`.
  { id: "research", label: "Web", title: "Deep research runs: questions, progress, sources", icon: <Telescope size={13} /> },
  // The agent's browser, live, with Take over (docs/BROWSER.md). Shown while one is open or once chosen.
  { id: "browser", label: "Browser", title: "The agent's browser, live; take over or hand back", icon: <Globe size={13} /> },
];

/** The chat's study project, when it is in one — the Study section's subject. */
function useStudyProject(chatId: string) {
  return useApp((s) => {
    const pid = byId(s.chats, chatId)?.projectId;
    return pid && s.projects.find((p) => p.id === pid)?.studyMode ? pid : null;
  });
}

function PanelBody({ chatId, onClose }: { chatId: string; onClose: () => void }) {
  const back = useBoardBack();
  const pendingPlan = useApp((s) => s.pendingPlanByChat[chatId] ?? null);
  const focusWorkspace = useApp((s) => s.focusWorkspace);

  // The five sections were a stack of collapsible bands, all in one scroller
  // (0.18). Every one started closed, so reaching the tree meant opening it
  // past three other headers — and once a file was open the tree had about a
  // quarter of the panel left. They are tabs now: one at a time, at full
  // height. `focusWorkspace(id)` switches tab instead of scrolling. (On a
  // wide window each section is a pane of its own since 0.21.0; this strip
  // is the phone's drawer.)
  const [savedTab, setTab] = usePersistentChoice<WorkspaceSection>("workspace.tab", "files", TABS.map((t) => t.id));
  // The Study tab exists only for a chat in a study project. A remembered
  // "study" in any other chat falls back to Files rather than a blank panel.
  const studyProjectId = useStudyProject(chatId);
  const studyDue = useStudyDue(studyProjectId);
  const researched = useResearchRuns(chatId).runs.length > 0;
  const browsing = useApp((s) => s.workspaceFocus === "browser");
  // A phone on its own has no folders or terminals: those tabs are not offered.
  const noComputer = (id: string) => phoneStandalone() && (id === "files" || id === "terminals");
  const review = useReviewSection(chatId);
  const tabs = TABS.filter((t) => !noComputer(t.id) && (t.id !== "review" || review.shown || savedTab === "review") && (t.id !== "study" || studyProjectId) && (t.id !== "research" || researched || savedTab === "research") && (t.id !== "browser" || browsing || savedTab === "browser"));
  const shown: WorkspaceSection = savedTab === "study" && !studyProjectId ? "files" : savedTab;
  const tab: WorkspaceSection = noComputer(shown) ? "chat" : shown === "review" && !review.shown ? "plan" : shown;
  const focus = useApp((s) => s.workspaceFocus);
  useEffect(() => {
    if (!focus) return;
    setTab(focus);
    focusWorkspace(null);
  }, [focus, setTab, focusWorkspace]);

  return (
    <>
      <div className="flex h-12 shrink-0 items-center gap-2 border-b border-[var(--color-border)] px-3">
        {back && ( // a window opened from a board: the way back is the first thing in the header
          <button type="button" aria-label="Back to the board" className="-ml-1 flex h-11 items-center gap-0.5 rounded-md pr-2 text-sm font-semibold text-[var(--color-accent)]"
            onClick={() => { const t = boardTab(back); setBoardBack(null); onClose(); useApp.getState().updateTabLayout((l) => { const g = groupOf(l, t); return g ? activate(l, g.id, t) : l; }); }}>
            <ChevronLeft size={18} />Board
          </button>
        )}
        <span className="text-xs font-medium text-[var(--color-text)]">Workspace</span>
        <button
          onClick={onClose}
          title="Hide the workspace panel"
          className="ml-auto rounded p-1 coarse:flex coarse:h-11 coarse:w-11 coarse:items-center coarse:justify-center text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
          aria-label="Hide the workspace panel"
        >
          <PanelRightClose size={16} />
        </button>
      </div>
      {/* The tab strip. Short labels because the panel is 360px by default and
          five tabs (six in a study project) have to fit; the icon carries the rest. A dot marks a tab
          with something waiting — a filed plan is the case that matters. */}
      <div className="flex shrink-0 border-b border-[var(--color-border)]">
        {tabs.map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            aria-pressed={tab === t.id}
            title={t.title}
            className={`relative flex h-9 coarse:h-11 min-w-0 flex-1 items-center justify-center gap-1.5 border-b-2 text-2xs narrow:flex-col narrow:gap-0.5 ${
              tab === t.id
                ? "border-[var(--color-accent)] font-medium text-[var(--color-text)]"
                : "border-transparent text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            }`}
          >
            {t.icon}
            <span>{t.label}</span>
            {((t.id === "plan" && pendingPlan) || (t.id === "study" && !!studyDue) || (t.id === "review" && review.waiting > 0)) && (
              <span className="absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full bg-[var(--color-accent)]" />
            )}
          </button>
        ))}
      </div>
      <SectionBody chatId={chatId} section={tab} />
    </>
  );
}

const SCROLLER = "min-h-0 flex-1 overflow-y-auto overscroll-contain px-2.5 py-2.5 text-xs";

/** Study, about a project rather than a chat: the one section with something to show before the first chat. */
export function StudySection({ projectId }: { projectId: string }) {
  return <div className={SCROLLER}><StudyPanel key={projectId} projectId={projectId} /></div>;
}

/**
 * One section's worth of panel, and the whole height to put it in (0.21.0:
 * shared by the phone's drawer and the docked panes). Files takes the height
 * directly (its tree is its own scroller); the rest keep the scrolling column
 * they were written for.
 */
export function SectionBody({ chatId, section }: { chatId: string; section: WorkspaceSection }) {
  const studyProjectId = useStudyProject(chatId);
  const unlocked = useChatLocks((s) => s.unlocked);
  const locked = useApp((s) => isLockedNow(s.chats, chatId, unlocked));
  // Its plan, terminals and runs were read while it was open, and stay in memory: not to be seen here once it is locked.
  if (locked && section !== "study")
    return <EmptyState icon={<Lock size={16} />} title="This chat is locked">Unlock it in its own tab to see this.</EmptyState>;
  if (section === "files") return <FilesPanel chatId={chatId} />;
  // A terminal is as tall as its pane, not a scroller's 50vh band.
  if (section === "terminals")
    return (
      <div className="flex min-h-0 flex-1 flex-col px-2.5 py-2.5 text-xs">
        {/* Keyed: another chat's half-typed command, error and terminal list don't carry over. */}
        <TerminalPanel key={chatId} chatId={chatId} embedded />
      </div>
    );
  if (section === "study" && studyProjectId) return <StudySection projectId={studyProjectId} />;
  return (
    <div className={SCROLLER}>
      {section === "chat" && <ChatSection chatId={chatId} />}
      {section === "plan" && <PlanSection chatId={chatId} />}
      {section === "study" && (
        <EmptyState icon={<GraduationCap size={16} />} title="Not in a study project">
          Study shows a project's sources, flashcards, quizzes and cheat sheets. Put this chat in a study project to see them.
        </EmptyState>
      )}
      {section === "review" && (
        <ReviewQueue chatId={chatId} embedded empty={<EmptyState icon={<ClipboardCheck size={16} />} title="Nothing to review">Edits waiting for your yes show here.</EmptyState>} />
      )}
      {section === "context" && <ContextPanel key={chatId} chatId={chatId} />}
      {section === "research" && <ResearchSection chatId={chatId} />}
      {section === "browser" && <BrowserPanel key={chatId} chatId={chatId} />}
    </div>
  );
}

const ENTRY_LABEL: Record<PlanEntry, string> = {
  auto: "Automatic",
  ask: "Ask first",
  manual: "Only when I ask",
};

function PlanSection({ chatId }: { chatId: string }) {
  const isStreaming = useApp(
    (s) => Boolean(s.streamingByChat[chatId]) || Object.keys(s.perspectiveStreamsByChat[chatId] ?? {}).length > 0,
  );
  const pendingPlan = useApp((s) => s.pendingPlanByChat[chatId] ?? null);
  const plans = useApp((s) => s.planTreeByChat[chatId]);
  const [planBusy, setPlanBusy] = useState(false);
  const updateTabLayout = useApp((s) => s.updateTabLayout);
  const livePlans = (plans ?? []).filter((p) => ["approved", "executing", "paused", "stopped"].includes(p.status));
  const planMode = useApp((s) => !!byId(s.chats, chatId)?.planMode);
  const setChatPlanMode = useApp((s) => s.setChatPlanMode);
  const planEntry = useApp((s) => byId(s.chats, chatId)?.planEntry ?? null);
  // What "inherit" means here: the zone's planEntry, else the project's, else Settings — the backend's order.
  const inherited = useApp((s) => {
    const c = s.chats.find((x) => x.id === chatId);
    const own = (raw: string | null | undefined): PlanEntry | undefined => {
      try {
        return JSON.parse(raw ?? "null")?.planEntry ?? undefined;
      } catch {
        return undefined;
      }
    };
    const zone = own(zoneById(s, c?.zoneId)?.approvals);
    const project = own(s.projects.find((p) => p.id === c?.projectId)?.approvals);
    return zone ? `zone:${zone}` : project ? `project:${project}` : `Settings:${s.appSettings.planEntry}`;
  });
  const [inheritedFrom, inheritedEntry] = inherited.split(":") as [string, PlanEntry];
  const setChatPlanEntry = useApp((s) => s.setChatPlanEntry);
  return (
    <>
      <div
        onClick={() => setChatPlanMode(chatId, !planMode).catch(reportError("Couldn't switch plan mode"))}
        className="-mx-1 mb-2 flex cursor-pointer items-center justify-between gap-2 rounded px-1 py-1 coarse:min-h-11 hover:bg-[var(--color-panel-hover)]"
      >
        <span className="min-w-0">
          <span className="font-medium text-[var(--color-text)]">Plan mode</span>
          <span className="ml-1.5 text-2xs text-[var(--color-text-muted)]">
            {planMode
              ? "read-only until you approve a plan"
              : livePlans.some((p) => p.status === "approved" || p.status === "executing")
                ? "your approved plan is running"
                : livePlans.some((p) => p.status === "paused" || p.status === "stopped")
                  ? `your plan ${livePlans.some((p) => p.status === "stopped") ? "stopped" : "paused"} with steps left`
                  : "off · or type /plan"}
          </span>
        </span>
        <Toggle label="Plan mode" checked={planMode} onChange={(on) => setChatPlanMode(chatId, on).catch(reportError("Couldn't switch plan mode"))} />
      </div>
      {/* This chat's own answer to "may the model start planning by itself"
          (0.22.1); Settings → Runs → Plan mode is the default. */}
      <label className="-mx-1 mb-2 flex items-center justify-between gap-2 px-1">
        <span className="text-2xs text-[var(--color-text-muted)]">The model may plan</span>
        <select
          value={planEntry ?? ""}
          onChange={(e) =>
            setChatPlanEntry(chatId, (e.target.value || null) as PlanEntry | null).catch(
              reportError("Couldn't change how this chat plans"),
            )
          }
          className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-1 py-0.5 text-2xs"
        >
          <option value="">As in {inheritedFrom === "Settings" ? "Settings" : `the ${inheritedFrom}`} ({ENTRY_LABEL[inheritedEntry]})</option>
          <option value="auto">{ENTRY_LABEL.auto}</option>
          <option value="ask">{ENTRY_LABEL.ask}</option>
          <option value="manual">{ENTRY_LABEL.manual}</option>
        </select>
      </label>
      {pendingPlan ? (
        <PlanReview
          plan={pendingPlan}
          busy={planBusy}
          onApprove={async (steps, edited) => {
            setPlanBusy(true);
            try {
              // Approval is a decision, not a message: the turn that
              // executes it starts here rather than waiting for the user
              // to also type "go".
              await approveAndRun(chatId, pendingPlan, steps, edited);
            } finally {
              setPlanBusy(false);
            }
          }}
          onKeepPlanning={() => keepPlanning(chatId)}
        />
      ) : null}
      {(pendingPlan || livePlans.length > 0) && (
        <button
          onClick={() => updateTabLayout((l) => openBeside(l, planTab(chatId)))}
          className="mt-1 text-2xs text-[var(--color-accent)] hover:underline"
        >
          Open in a tab
        </button>
      )}
      <div className={pendingPlan ? "mt-2" : ""}>
        <TaskPanel chatId={chatId} streaming={isStreaming} full />
      </div>
      {!pendingPlan && livePlans.length === 0 && (
        <p className="text-2xs text-[var(--color-text-muted)]">
          No plan in progress. Ask for one, or type <span className="font-mono">/plan</span>.
        </p>
      )}
      <PastPlans plans={plans ?? []} chatId={chatId} />
    </>
  );
}

const PAST_LABEL: Record<string, string> = { done: "Finished", superseded: "Replaced", rejected: "Declined", discarded: "Discarded" };

/** Finished, replaced and declined plans stay on view, greyed out, newest
 *  first, so a replacement can be compared with what it replaced (30 Nov
 *  review, BD 5). Read-only: a past plan is a record, not a control. */
export function PastPlans({ plans, chatId, openFirst }: { plans: Plan[]; chatId: string; openFirst?: boolean }) {
  const past = plans
    .filter((p) => p.chatId === chatId && !p.parentPlanId && p.status in PAST_LABEL)
    .sort((a, b) => b.updatedAt - a.updatedAt);
  if (past.length === 0) return null;
  return (
    <section data-past-plans className="mt-3 opacity-60">
      <h4 className="mb-1 text-2xs font-medium text-[var(--color-text-muted)]">Past plans</h4>
      <ul className="flex flex-col gap-1">
        {past.map((p, i) => {
          const steps = parsePlanSteps(p);
          const done = steps.filter((s) => s.status === "done").length;
          const skipped = steps.filter((s) => s.status === "skipped").length;
          return (
            <li key={p.id}>
              <details open={openFirst && i === 0} className="rounded border border-[var(--color-border)] px-2 py-1 text-2xs">
                <summary className="cursor-pointer">
                  <span><CodeSpans text={p.title || "Untitled plan"} /></span>
                  <span className="block pl-3 text-[var(--color-text-muted)]">
                    {PAST_LABEL[p.status]} · {done} of {steps.length} done{skipped ? ` · ${skipped} skipped` : ""} · {new Date(p.updatedAt).toLocaleDateString()}
                  </span>
                </summary>
                <ol className="mt-1 list-decimal pl-5">
                  {steps.map((s) => (
                    <li key={s.id} className={s.status === "skipped" ? "line-through" : ""}>
                      <CodeSpans text={s.step} />
                    </li>
                  ))}
                </ol>
              </details>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
