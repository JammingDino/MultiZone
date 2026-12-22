import { useEffect, useRef, useState, type ReactNode } from "react";
import { AudioLines, CalendarClock, ChevronRight, Flag, MessageSquare, PenLine, Zap } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { openGoals } from "@/components/Goals/openGoals";
import { relTime } from "@/lib/homeFeed";
import { STATUS_LABEL, type GoalSummary } from "@/lib/goals";
import type { Project, ScheduledRun, Trigger } from "@/lib/types";

type Row = { key: string; icon: ReactNode; title: string; side: string; open: () => void; menu?: (e: React.MouseEvent) => void };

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
            <button type="button" onClick={r.open} onContextMenu={r.menu} className="mz-pj-row">{r.icon}<span className="t">{r.title}</span><span className="s">{r.side}</span></button>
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
    api.listGoals().then(setGoals).catch(reportError("Couldn't load the goals"));
    Promise.all([api.listTriggers(), api.listScheduledRuns()]).then(([triggers, runs]) => setAuto({ triggers, runs })).catch(reportError("Couldn't load the automations"));
  }, []);
  const now = Date.now();
  const go = (f: () => void) => () => { close(); f(); };
  const settings = (tab: "automations" | "schedules") => go(() => { const s = useApp.getState(); s.setSettingsTab(tab); s.openSettings(); });
  const leads = new Set(goals.map((g) => g.leadChatId));
  const inProject = new Set(chats.filter((c) => c.projectId === project.id).map((c) => c.id));
  const mine = goals.filter((g) => (g.leadChatId && inProject.has(g.leadChatId)) || (!!project.directory && g.folder === project.directory));
  const checkins = new Set(goals.map((g) => g.scheduleId));
  const goalBoards = new Set(goals.map((g) => g.boardId));
  const newest = <T extends { updatedAt: number }>(l: T[]) => [...l].sort((a, b) => b.updatedAt - a.updatedAt);
  const icon = { size: 14, "aria-hidden": true } as const;

  const chatRows = newest(chats.filter((c) => c.projectId === project.id && !c.initiatedByZoneId && !leads.has(c.id)))
    .map((c): Row => ({ key: c.id, icon: <MessageSquare {...icon} />, title: c.title, side: relTime(c.updatedAt, now), open: go(() => void useApp.getState().setActiveChat(c.id, "tab")) }));
  const boardRows = newest(boards.filter((b) => b.projectId === project.id && !goalBoards.has(b.id)))
    .map((b): Row => ({ key: b.id, icon: b.notebookId ? <AudioLines {...icon} /> : <PenLine {...icon} />, title: b.title, side: relTime(b.updatedAt, now), open: go(() => openBoard(b.id)), menu: (e) => openBoardMenu(e, b.id) }));
  const goalRows = newest(mine)
    .map((g): Row => ({ key: g.id, icon: <Flag {...icon} />, title: g.title, side: g.itemsTotal ? `${g.itemsMerged} of ${g.itemsTotal} done` : STATUS_LABEL[g.status], open: go(() => openGoals(g.id)) }));
  const autoRows: Row[] = [
    ...auto.triggers.filter((t) => t.projectId === project.id).map((t) => ({ key: t.id, icon: <Zap {...icon} />, title: t.name, side: t.enabled ? "On" : "Paused", open: settings("automations") })),
    ...auto.runs.filter((r) => r.projectId === project.id && !checkins.has(r.id)).map((r) => ({ key: r.id, icon: <CalendarClock {...icon} />, title: r.name, side: r.enabled ? "On" : "Paused", open: settings("schedules") })),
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
