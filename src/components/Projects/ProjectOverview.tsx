import { useEffect, useRef, useState, type ReactNode } from "react";
import { AudioLines, CalendarClock, ChevronRight, Flag, MessageSquare, PenLine, Zap } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { openGoals } from "@/components/Goals/openGoals";
import { relTime } from "@/lib/homeFeed";
import { goalStatus, nothingDone, type GoalSummary, waitWord } from "@/lib/goals";
import { drawnAt } from "@/lib/sideList";
import { chatsIn, runsIn } from "@/lib/archive";
import { useAutomationRuns } from "@/lib/automationRuns";
import type { Project, ScheduledRun, Trigger } from "@/lib/types";

type Row = { key: string; icon: ReactNode; title: string; side: string; need?: boolean; open: () => void; menu?: (e: React.MouseEvent) => void };

function Part({ title, rows, empty }: { title: string; rows: Row[]; empty?: string }) {
  const [all, setAll] = useState(false);
  if (!rows.length && !empty) return null;
  return (
    <section aria-label={title}>
      <h3>{title}{rows.length > 0 && <span className="n">{rows.length}</span>}</h3>
      {!rows.length && <p>{empty}</p>}
      <ul>
        {(all ? rows : rows.slice(0, 6)).map((r) => (
          <li key={r.key}>
            <button type="button" onClick={r.open} onContextMenu={r.menu} className="mz-pj-row">{r.icon}<span className="t">{r.title}</span><span className={r.need ? "s !text-amber-700 dark:!text-amber-400" : "s"}>{r.side}</span></button>
          </li>
        ))}
      </ul>
      {rows.length > 6 && <button type="button" className="mz-pj-all" onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${rows.length}`}</button>}
    </section>
  );
}

/** What is in a project: its chats, its boards, its goals and what runs by itself. */
export function ProjectWork({ project }: { project: Project }) {
  const chats = useApp((s) => s.chats);
  const boards = useApp((s) => s.boards);
  const close = useApp((s) => s.closeProjectsPanel);
  const [goals, setGoals] = useState<GoalSummary[]>([]);
  const [auto, setAuto] = useState<{ triggers: Trigger[]; runs: ScheduledRun[] }>({ triggers: [], runs: [] });
  useEffect(() => {
    const known = api.listGoals().then(setGoals).catch(reportError("Couldn't load the goals"));
    Promise.all([api.listTriggers(), api.listScheduledRuns(), known]) /* a goal's check-ins are known by their goal */
      .then(([triggers, runs]) => setAuto({ triggers, runs })).catch(reportError("Couldn't load the automations"));
  }, []);
  const { news } = useAutomationRuns();
  const approvals = useApp((s) => s.pendingApprovalByChat);
  const questions = useApp((s) => s.questionsByChat);
  const asksIn = (id: string) => !!approvals[id]?.length || !!questions[id]?.length || news.some((n) => n.what === "waiting" && n.chatId === id);
  // What waits for you comes first, or it is under "Show all".
  const needFirst = (l: Row[]) => [...l.filter((r) => r.need), ...l.filter((r) => !r.need)];
  const nextRun = (at: number | null) => (at ? `Next ${new Date(at).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" })}` : "On");
  const now = Date.now();
  const go = (f: () => void) => () => { close(); f(); };
  const settings = (tab: "automations" | "schedules") => go(() => { const s = useApp.getState(); s.setSettingsTab(tab); s.openSettings(); });
  const inProject = new Set(chats.filter((c) => c.projectId === project.id).map((c) => c.id));
  const mine = goals.filter((g) => (g.leadChatId && inProject.has(g.leadChatId)) || (!!project.directory && g.folder === project.directory));
  const checkins = new Set(goals.map((g) => g.scheduleId));
  const goalBoards = new Set(goals.map((g) => g.boardId));
  const newest = <T extends { updatedAt: number }>(l: T[]) => [...l].sort((a, b) => b.updatedAt - a.updatedAt);
  const icon = { size: 14, "aria-hidden": true } as const;

  const chatRows = needFirst(newest(chatsIn(project.id, chats))
    .map((c): Row => ({ key: c.id, icon: <MessageSquare {...icon} />, title: c.title, need: asksIn(c.id), side: asksIn(c.id) ? "Waiting for you" : relTime(c.updatedAt, now), open: go(() => void useApp.getState().setActiveChat(c.id, "tab")) })));
  const boardRows = boards.filter((b) => b.projectId === project.id && !goalBoards.has(b.id)).sort((a, b) => drawnAt(b) - drawnAt(a))
    .map((b): Row => ({ key: b.id, icon: b.notebookId ? <AudioLines {...icon} /> : <PenLine {...icon} />, title: b.title, side: relTime(drawnAt(b), now), open: go(() => openBoard(b.id)), menu: (e) => openBoardMenu(e, b.id) }));
  const goalRows = needFirst(newest(mine)
    .map((g): Row => ({ key: g.id, icon: <Flag {...icon} />, title: g.title, need: g.openCards > 0, side: g.openCards > 0 ? waitWord(g.openCards, g.openQuestions) : nothingDone(g) || !g.itemsTotal ? goalStatus(g) : `${g.itemsMerged} of ${g.itemsTotal} done`, open: go(() => openGoals(g.id)) })));
  const autoRows: Row[] = [
    ...auto.triggers.filter((t) => runsIn(t, project.id, inProject)).map((t) => {
      const said = news.find((n) => n.triggerId === t.id);
      return { key: t.id, icon: <Zap {...icon} />, title: t.name, need: !!said, side: said ? (said.what === "waiting" ? "Waiting for you" : "Last run failed") : t.enabled ? nextRun(t.nextRunAt) : "Paused", open: settings("automations") };
    }),
    ...auto.runs.filter((r) => runsIn(r, project.id, inProject) && !checkins.has(r.id)).map((r) => ({ key: r.id, icon: <CalendarClock {...icon} />, title: r.name, side: r.enabled ? nextRun(r.nextRunAt) : "Paused", open: settings("schedules") })),
  ];
  return (
    <div className="mz-pj-work" data-testid="project-work">
      <Part title="Chats" rows={chatRows} empty="None yet. New chat starts the first one." />
      {boardRows.length + goalRows.length + autoRows.length > 0 && (
        <div>
          <Part title="Boards" rows={boardRows} />
          <Part title="Goals" rows={goalRows} />
          <Part title="Automations" rows={autoRows} />
        </div>
      )}
    </div>
  );
}

/** One group of a project's settings: closed, it says how it stands now. */
export function Fold({ id, title, now, open, children }: { id: string; title: string; now: string; open?: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDetailsElement>(null);
  // Set once: from here on it is the reader's.
  useEffect(() => { if (open && ref.current) ref.current.open = true; }, [open]);
  return (
    <details ref={ref} className="mz-pj-fold" data-fold={id}>
      <summary><ChevronRight size={14} aria-hidden /><span className="t">{title}</span><span className="now">{now}</span></summary>
      <div className="in">{children}</div>
    </details>
  );
}

/** Open a group and go to it (the overview's "Add a folder" and the like). */
export function openFold(id: string) {
  const d = document.querySelector<HTMLDetailsElement>(`[data-fold="${id}"]`);
  if (!d) return;
  d.open = true;
  d.scrollIntoView({ block: "nearest" });
  d.querySelector<HTMLElement>("[data-first]")?.focus();
}
