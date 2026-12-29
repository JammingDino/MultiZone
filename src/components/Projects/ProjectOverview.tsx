import { useEffect, useRef, useState, type ReactNode } from "react";
import { AudioLines, CalendarClock, ChevronRight, Flag, MessageSquare, PenLine, Zap } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { openGoals } from "@/components/Goals/openGoals";
import { relTime } from "@/lib/homeFeed";
import { useMinute } from "@/lib/today";
import { goalStatus, nothingDone, type GoalSummary, waitWord } from "@/lib/goals";
import { drawnAt } from "@/lib/sideList";
import { chatsIn, runsIn } from "@/lib/archive";
import { byGoals } from "@/lib/automationRows";
import { useAutomationRuns } from "@/lib/automationRuns";
import type { Project, Trigger } from "@/lib/types";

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
  const [auto, setAuto] = useState<Trigger[]>([]);
  useEffect(() => {
    api.listGoals().then(setGoals).catch(reportError("Couldn't load the goals"));
    api.listTriggers(true).then((l) => setAuto(l.filter((t) => !byGoals(t)))).catch(reportError("Couldn't load the automations"));
  }, []);
  const { news } = useAutomationRuns();
  const approvals = useApp((s) => s.pendingApprovalByChat);
  const questions = useApp((s) => s.questionsByChat);
  const asksIn = (id: string) => !!approvals[id]?.length || !!questions[id]?.length || news.some((n) => n.what === "waiting" && n.chatId === id);
  // What waits for you comes first, or it is under "Show all".
  const needFirst = (l: Row[]) => [...l.filter((r) => r.need), ...l.filter((r) => !r.need)];
  const nextRun = (at: number | null) => (at ? `Next ${new Date(at).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" })}` : "On");
  useMinute();
  const now = Date.now();
  const go = (f: () => void) => () => { close(); f(); };
  const settings = go(() => { const s = useApp.getState(); s.setSettingsTab("automations"); s.openSettings(); });
  const inProject = new Set(chats.filter((c) => c.projectId === project.id).map((c) => c.id));
  const mine = goals.filter((g) => (g.leadChatId && inProject.has(g.leadChatId)) || (!!project.directory && g.folder === project.directory));
  const goalBoards = new Set(goals.map((g) => g.boardId));
  const newest = <T extends { updatedAt: number }>(l: T[]) => [...l].sort((a, b) => b.updatedAt - a.updatedAt);
  const icon = { size: 14, "aria-hidden": true } as const;

  const chatRows = needFirst(newest(chatsIn(project.id, chats))
    .map((c): Row => ({ key: c.id, icon: <MessageSquare {...icon} />, title: c.title, need: asksIn(c.id), side: asksIn(c.id) ? "Waiting for you" : relTime(c.updatedAt, now), open: go(() => void useApp.getState().setActiveChat(c.id, "tab")) })));
  const boardRows = boards.filter((b) => b.projectId === project.id && !goalBoards.has(b.id)).sort((a, b) => drawnAt(b) - drawnAt(a))
    .map((b): Row => ({ key: b.id, icon: b.notebookId ? <AudioLines {...icon} /> : <PenLine {...icon} />, title: b.title, side: relTime(drawnAt(b), now), open: go(() => openBoard(b.id)), menu: (e) => openBoardMenu(e, b.id) }));
  const goalRows = needFirst(newest(mine)
    .map((g): Row => ({ key: g.id, icon: <Flag {...icon} />, title: g.title, need: g.openCards > 0, side: g.openCards > 0 ? waitWord(g.openCards, g.openQuestions) : g.waiting || nothingDone(g) || !g.itemsTotal ? goalStatus(g) : `${g.itemsMerged} of ${g.itemsTotal} ${g.kind === "general" ? "done" : "merged"}`, open: go(() => openGoals(g.id)) })));
  const autoRows = needFirst(auto.filter((t) => runsIn(t, project.id, inProject)).map((t): Row => {
    const said = news.find((n) => n.triggerId === t.id), Icon = t.kind === "schedule" ? CalendarClock : Zap;
    return { key: t.id, icon: <Icon {...icon} />, title: t.name, need: !!said, side: said ? (said.what === "waiting" ? "Waiting for you" : "Last run failed") : t.enabled ? nextRun(t.nextRunAt) : "Paused", open: settings };
  }));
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
