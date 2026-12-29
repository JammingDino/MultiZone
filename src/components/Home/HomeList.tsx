import { goneChats, liveProjects } from "@/lib/archive";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowRight, AudioLines, Columns2, Flag, GraduationCap, MessageSquare, MoreHorizontal, Paperclip, PenLine, Plug, SplitSquareHorizontal, SquarePlus, Telescope, Zap } from "lucide-react";
import { useApp } from "@/store/app";
import { phoneNow } from "@/lib/mobileLayout";
import { whenSeen } from "@/lib/appActivity";
import { usePoll } from "@/lib/usePoll";
import { useToday } from "@/lib/today";
import * as api from "@/lib/tauri";
import { lockRoot } from "@/lib/chatLock";
import { getZoneIcon } from "@/lib/zoneIcons";
import { useZoneById } from "@/lib/zoneById";
import { familyOf, plainly, wantsTo } from "@/components/Message/visuals/families";
import { openEverything } from "@/lib/everything";
import { openAutomation } from "@/lib/openAutomation";
import { openConnections } from "@/lib/connections";
import { openGoals } from "@/components/Goals/openGoals";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { ContextMenu } from "@/components/Sidebar/rows";
import { reportError } from "@/lib/reportError";
import { cardOpen, type GoalSummary } from "@/lib/goals";
import { keptSteps } from "@/lib/errorCards";
import { dayLog, homeRows, planWaits, relTime, type DayEvent, type HomeRow, type TryKind, stoppedAs } from "@/lib/homeFeed";
import { useAutomationRuns } from "@/lib/automationRuns";
import { studyReviewTab } from "@/lib/tabLayout";
import type { PendingQuestion } from "@/lib/types";

/** Everything the list is made from, kept current by events (never a timer). */
export function useHomeFeed(on: boolean) {
  const allChats = useApp((s) => s.chats);
  const boards = useApp((s) => s.boards);
  const projects = useApp((s) => s.projects);
  const approvalsBy = useApp((s) => s.pendingApprovalByChat);
  const questionsBy = useApp((s) => s.questionsByChat);
  const plansBy = useApp((s) => s.pendingPlanByChat);
  // Archived chats leave home, except one that waits for you.
  const chats = useMemo(() => {
    const gone = goneChats(allChats, projects);
    return gone.size ? allChats.filter((c) => !gone.has(c.id) || !!approvalsBy[c.id]?.length || !!questionsBy[c.id]?.length) : allChats;
  }, [allChats, projects, approvalsBy, questionsBy]);
  const interrupted = useApp((s) => s.interruptedByChat);
  const spend = useApp((s) => s.spendLimitByChat);
  const lastLines = useApp((s) => s.appSettings.homeLastLines) !== false;
  const [homeChats, setHomeChats] = useState<{ id: string; line: string | null; at: number }[] | null>(null);
  const [goals, setGoals] = useState<GoalSummary[]>([]);
  const [asked, setAsked] = useState<PendingQuestion[]>([]);
  const [ready, setReady] = useState(false);
  const { news: runs } = useAutomationRuns();
  const [study, setStudy] = useState<{ projectId: string; due: number; at: number }[]>([]);
  // Cards come due on a clock: read on each visit, when a card or deck changes, and now and then while this is in sight.
  const [ticks, setTicks] = useState(0);
  usePoll(() => setTicks((n) => n + 1), 300_000, on);
  useEffect(() => {
    if (!on) return;
    let live = true;
    const load = () => {
      void Promise.all(liveProjects(projects).filter((p) => p.studyMode).map((p) =>
        api.studyOverview(p.id, false).then((o) => ({ projectId: p.id, due: o.dueCount, at: Date.now() }), () => null),
      )).then((l) => { if (live) setStudy(l.filter((x) => x !== null)); });
    };
    load();
    const off = api.onStudyChanged(whenSeen(load));
    return () => { live = false; void off.then((f) => f()); };
  }, [on, projects, ticks]);

  // A turn ending, a rename or a new chat replaces the store's list: read the lines again, once it settles.
  const first = useRef(true), readLines = useCallback(() => { api.homeChats(24).then(setHomeChats, () => setHomeChats(null)).finally(() => setReady(true)); }, []), again = useMemo(() => whenSeen(readLines), [readLines]);
  useEffect(() => {
    if (!on) return;
    const t = first.current ? setTimeout(readLines) : setTimeout(again, 300);
    first.current = false;
    return () => clearTimeout(t);
  }, [on, chats, lastLines, readLines, again]);
  useEffect(() => {
    if (!on) return;
    const load = () => { api.listGoals().then(setGoals, () => setGoals([])); };
    load();
    const off = api.onGoalsChanged(whenSeen(load));
    // Questions asked before this window loaded; the store has the ones asked since.
    api.pendingQuestions().then(setAsked, () => setAsked([]));
    return () => { void off.then((f) => f()); };
  }, [on]);

  // Whether a stopped chat had anything back yet, as its card decides it (keptSteps).
  const [unanswered, setUnanswered] = useState<Set<string>>(new Set());
  useEffect(() => {
    if (!on) return;
    let live = true;
    const ids = Object.entries(interrupted).filter(([, r]) => r.reason !== "stopped").map(([id]) => id);
    void Promise.all(ids.map(async (id) => (keptSteps(useApp.getState().messagesByChat[id] ?? await api.getMessages(id)) ? null : id)).map((p) => p.catch(() => null)))
      .then((r) => live && setUnanswered(new Set(r.filter((id): id is string => !!id))));
    return () => { live = false; };
  }, [on, interrupted]);

  const all = useMemo(() => {
    const approvals: Record<string, string[]> = {};
    for (const [id, list] of Object.entries(approvalsBy)) {
      if (list?.length) approvals[id] = list.map((a) => toolPhrase(a.name, a.arguments));
    }
    const questions: Record<string, string> = {};
    for (const q of asked) questions[q.chatId] = q.questions[0]?.question ?? "";
    for (const [id, list] of Object.entries(questionsBy)) {
      if (list?.length) questions[id] = list[0].questions[0]?.question ?? "";
      else delete questions[id];
    }
    const stopped: Parameters<typeof homeRows>[0]["stopped"] = {};
    for (const [id, r] of Object.entries(interrupted)) if (r.reason !== "stopped") stopped[id] = stoppedAs(r);
    for (const id of Object.keys(spend)) stopped[id] = "limit";
    const names = new Map(projects.map((p) => [p.id, p.name]));
    return homeRows({
      chats, homeChats, approvals, questions, stopped, unanswered, goals, boards, runs, study, lastLines,
      plans: chats.filter((c) => planWaits(plansBy, c)).map((c) => c.id),
      locked: (id) => lockRoot(chats, id) !== null,
      projectName: (id) => (id ? names.get(id) : undefined),
    });
  }, [chats, homeChats, approvalsBy, questionsBy, plansBy, asked, interrupted, unanswered, spend, goals, boards, runs, study, projects, lastLines]);

  return { all, goals, ready };
}

/** What a call wants to do: "run npm test" for a command, the words on its card otherwise. */
function toolPhrase(name: string, args: string): string {
  try {
    const a = JSON.parse(args);
    if (familyOf(name) === "terminal" && typeof a?.command === "string" && a.command.length < 80) return `run ${plainly(a.command)}`;
  } catch { /* not JSON: the words will do */ }
  return wantsTo(name, args, useApp.getState().mcpServers);
}

export function openRow(r: HomeRow, where: "here" | "right" | "tab" = "here") {
  const s = useApp.getState();
  if (r.kind === "chat") {
    if (r.need?.what === "stopped") void s.resumeRun(r.id).catch(reportError("Couldn't resume the run"));
    void s.setActiveChat(r.id, where);
  } else if (r.kind === "goal") openGoals(r.id);
  else if (r.kind === "study") s.openStudyTab(studyReviewTab(r.id), "Review");
  else if (r.kind === "automation") {
    if (r.chatId) void s.setActiveChat(r.chatId, where);
    else openAutomation(r.id);
  }
  else openBoard(r.id);
}

const TRIES: Record<TryKind, { title: string; detail: string; Icon: typeof Flag }> = {
  side: { title: "Ask two models the same thing", detail: "Both answer, side by side", Icon: SplitSquareHorizontal },
  file: { title: "Ask about a file", detail: "Pick or drop a PDF, a photo or a spreadsheet", Icon: Paperclip },
  research: { title: "Research a question", detail: "Searches the web and answers with its sources", Icon: Telescope },
  board: { title: "Sketch on a board", detail: "Draw, plan a layout, or mark up a PDF", Icon: PenLine },
  meeting: { title: "Record a meeting", detail: "Get the transcript, the decisions and the to-dos", Icon: AudioLines },
  goal: { title: "Hand over something big", detail: "A goal that takes days: it plans, works, and asks you when it must", Icon: Flag },
};

const ROW = "flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left outline-none transition-[background-color,opacity] group-hover/row:bg-[var(--color-panel-hover)] focus-visible:bg-[var(--color-panel-hover)] focus-visible:ring-1 focus-visible:ring-[var(--color-accent)] coarse:min-h-[3.75rem]";
const NEED_BTN = "shrink-0 rounded-full border border-amber-500/60 px-3 py-1 text-xs font-medium text-amber-600 dark:text-amber-400 hover:bg-amber-500/10 coarse:py-2";

/**
 * The list under the box: what needs you, then your latest work; a new user's
 * "Try one of these" in the rows their own work has not filled yet.
 */
export function HomeList({ rows, tries, noModel, typing, onTry, onLeave }: {
  rows: HomeRow[];
  tries: TryKind[];
  noModel: boolean;
  /** Something is typed: rows that don't need you fade back. */
  typing: boolean;
  onTry: (k: TryKind) => void;
  /** A key that is not for the list: give it back to the box. */
  onLeave: (key: string | null) => void;
}) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => setNow(Date.now()), [rows]);
  usePoll(() => setNow(Date.now()), 60_000); // left open, "5 min" stood there for hours
  const [menu, setMenu] = useState<{ x: number; y: number; row: HomeRow } | null>(null);
  const listRef = useRef<HTMLUListElement>(null);

  const onMenu = (e: React.MouseEvent, r: HomeRow) => {
    if (r.kind === "board" || r.kind === "notebook") return openBoardMenu(e, r.id);
    if (r.kind !== "chat") return;
    e.preventDefault();
    setMenu({ x: e.clientX, y: e.clientY, row: r });
  };
  const onKey = (e: React.KeyboardEvent) => {
    const items = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-home-row]") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = i + (e.key === "ArrowDown" ? 1 : -1);
      if (next < 0) onLeave(null);
      else items[Math.min(next, items.length - 1)]?.focus();
    } else if (e.key === "Escape") onLeave(null);
    else if (e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); onLeave(e.key); }
  };

  const own = rows.length > 0;
  return (
    <div className="mt-7 @[87rem]:mt-9" onKeyDown={onKey}>
      <ul ref={listRef} data-home-list="" aria-label={own ? "Carry on" : noModel ? "Connect a model" : "Try one of these"} className="flex flex-col">
        {own && <Header label="Carry on" />}
        {noModel && (
          <li className="group/row">
            <button type="button" data-home-row="" onClick={() => openConnections("models")} className={ROW}>
              <Tile><Plug size={18} className="text-amber-500" /></Tile>
              <Text title="Connect a model" detail="Nothing can answer until one is connected" need wrap />
              <span className={NEED_BTN}>Connect</span>
            </button>
          </li>
        )}
        {rows.map((r) => (
          <li key={r.key} className={typing && !r.need ? "opacity-35 transition-opacity" : "transition-opacity"}>
            <div className="group/row relative">
              <button type="button" data-home-row="" onClick={() => openRow(r)} onContextMenu={(e) => onMenu(e, r)} className={ROW}
                aria-label={r.need ? `${r.title}: ${r.need.text}. ${r.need.action}` : undefined}>
                <RowIcon row={r} />
                <Text title={r.title} detail={r.need?.text ?? r.detail} need={!!r.need} />
                {r.need ? (
                  <span className={NEED_BTN}>{r.need.action}</span>
                ) : r.kind === "study" ? null : (
                  <span className="shrink-0 text-xs tabular-nums text-[var(--color-text-muted)] group-hover/row:invisible coarse:!visible">
                    {relTime(r.at, now)}
                  </span>
                )}
              </button>
              {/* On hover the time gives way to "open beside" and the row's menu (not on touch: long press is the menu). */}
              {!r.need && r.kind !== "study" && (
                <span className="pointer-events-none absolute inset-y-0 right-1.5 flex items-center gap-0.5 opacity-0 group-hover/row:pointer-events-auto group-hover/row:opacity-100 coarse:hidden">
                  {r.kind === "chat" && !phoneNow() && (
                    <button type="button" tabIndex={-1} title="Open beside" aria-label="Open beside" onClick={() => openRow(r, "right")}
                      className="rounded-md p-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-border)] hover:text-[var(--color-text)]">
                      <Columns2 size={14} />
                    </button>
                  )}
                  {r.kind !== "goal" && r.kind !== "automation" && (
                    <button type="button" tabIndex={-1} title="More" aria-label="More" onClick={(e) => onMenu(e, r)}
                      className="rounded-md p-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-border)] hover:text-[var(--color-text)]">
                      <MoreHorizontal size={14} />
                    </button>
                  )}
                </span>
              )}
            </div>
          </li>
        ))}
        {tries.length > 0 && <Header label="Try one of these" everything={false} />}
        {tries.map((k) => {
          const t = TRIES[k];
          return (
            <li key={k} className={`group/row transition-opacity ${typing ? "opacity-35" : ""}`}>
              <button type="button" data-home-row="" onClick={() => onTry(k)} className={ROW}>
                <Tile><t.Icon size={18} className="text-[var(--color-accent)]" /></Tile>
                <Text title={t.title} detail={t.detail} />
              </button>
            </li>
          );
        })}
      </ul>
      {menu && (
        <ContextMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={[
          ...(phoneNow() ? [] : [{ label: "Open beside", icon: <Columns2 size={14} />, onClick: () => { setMenu(null); openRow(menu.row, "right"); } }]),
          { label: "Open in new tab", icon: <SquarePlus size={14} />, onClick: () => { setMenu(null); openRow(menu.row, "tab"); } },
        ]} />
      )}
    </div>
  );
}

function Header({ label, everything = true }: { label: string; everything?: boolean }) {
  return (
    <li className="flex items-center justify-between px-2.5 pb-1.5 pt-1 text-xs text-[var(--color-text-muted)] first:pt-0 [&:not(:first-child)]:mt-4">
      <span>{label}</span>
      {everything && (
        <button type="button" onClick={() => openEverything()} title="Search and ask across your chats, boards, memories and files"
          className="flex items-center gap-1 rounded px-1 py-0.5 hover:text-[var(--color-text)] coarse:min-h-10">
          Everything <ArrowRight size={12} />
        </button>
      )}
    </li>
  );
}

function Tile({ children, color }: { children: React.ReactNode; color?: string | null }) {
  return (
    <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg @[87rem]:h-10 @[87rem]:w-10"
      style={{ background: color ? `color-mix(in srgb, ${color} 18%, transparent)` : "var(--color-panel-hover)" }}>
      {children}
    </span>
  );
}

function Text({ title, detail, need, wrap }: { title: string; detail: string | null; need?: boolean; wrap?: boolean }) {
  return (
    <span className="min-w-0 flex-1">
      <span className="block truncate text-sm font-medium text-[var(--color-text)] @[87rem]:text-[0.9375rem]">{title}</span>
      {detail && (
        <span className={`block ${wrap ? "" : "truncate "}text-xs @[87rem]:text-[0.8125rem] ${need ? "text-amber-600 dark:text-amber-400" : "text-[var(--color-text-muted)]"}`}>{detail}</span>
      )}
    </span>
  );
}

function RowIcon({ row }: { row: HomeRow }) {
  const zoneOf = useZoneById();
  if (row.kind === "study") return <Tile><GraduationCap size={17} className="text-[var(--color-accent)]" /></Tile>;
  if (row.kind === "goal") return <Tile>{row.progress?.[1] ? <Ring done={row.progress[0]} total={row.progress[1]} /> : <Flag size={17} className="text-[var(--color-accent)]" />}</Tile>;
  if (row.kind === "board") return <Tile><PenLine size={17} className="text-[var(--color-accent)]" /></Tile>;
  if (row.kind === "automation") return <Tile><Zap size={17} className="text-[var(--color-accent)]" /></Tile>;
  if (row.kind === "notebook") return <Tile><AudioLines size={18} className="text-[var(--color-accent)]" /></Tile>;
  const z = zoneOf(row.zoneId);
  if (!z) return <Tile><MessageSquare size={16} className="text-[var(--color-text-muted)]" /></Tile>;
  const Icon = getZoneIcon(z.icon);
  return <Tile color={z.accentColor ?? "var(--color-accent)"}><Icon size={17} style={{ color: z.accentColor ?? "var(--color-accent)" }} /></Tile>;
}

/** A goal's progress ring: items done of all. */
function Ring({ done, total }: { done: number; total: number }) {
  const r = 14, c = 2 * Math.PI * r, f = done / total;
  return (
    <svg width="34" height="34" viewBox="0 0 34 34" aria-hidden className="text-[var(--color-accent)]">
      <circle cx="17" cy="17" r={r} fill="none" stroke="var(--color-border)" strokeWidth="2.5" />
      <circle cx="17" cy="17" r={r} fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round"
        strokeDasharray={`${c * f} ${c}`} transform="rotate(-90 17 17)" />
      <text x="17" y="17" textAnchor="middle" dominantBaseline="central" fontSize="9" fill="var(--color-text)">{`${done}/${total}`}</text>
    </svg>
  );
}

/**
 * The day so far, under the box while Goal is picked: what happened today and
 * lately, goals' questions and cards with them, so a goal is started with the
 * rest of the day in view.
 */
export function DaySoFar({ all, goals }: { all: { needs: HomeRow[]; rest: HomeRow[] }; goals: GoalSummary[] }) {
  const [cards, setCards] = useState<Parameters<typeof dayLog>[1]>([]);
  const today = useToday(), now = useMemo(() => Date.now(), [all, today]);
  useEffect(() => {
    let live = true;
    const recent = goals.filter((g) => g.openCards > 0 || now - g.updatedAt < 3 * 86_400_000).slice(0, 4);
    Promise.all(recent.map((g) => api.getGoal(g.id).catch(() => null))).then((ds) => {
      if (!live) return;
      setCards(ds.flatMap((d) => d ? d.cards.filter((c) => c.kind !== "note").map((c) => ({
        id: c.id, at: c.createdAt, goalId: d.id, goalTitle: d.title, kind: c.kind, title: c.title, question: c.question, open: cardOpen(c),
      })) : []));
    });
    return () => { live = false; };
  }, [goals, now]);
  // A goal's cards say more than its "2 waiting for you" row.
  const rows = useMemo(() => [...all.needs, ...all.rest].filter((r) => r.kind !== "study" && !(r.kind === "goal" && cards.some((c) => c.goalId === r.id))), [all, cards]);
  const groups = useMemo(() => dayLog(rows, cards, now), [rows, cards, now]);
  const waiting = all.needs.filter((n) => !(n.kind === "goal" && cards.some((c) => c.goalId === n.id))).length + cards.filter((c) => c.open).length;
  const working = goals.filter((g) => !g.waiting && (g.status === "running" || g.status === "planning")).length;
  const summary = [
    waiting ? `${waiting} ${waiting === 1 ? "thing needs" : "things need"} you` : "Nothing needs you",
    working ? `${working} ${working === 1 ? "goal is" : "goals are"} working` : null,
  ].filter(Boolean).join(" · ");
  return (
    <section aria-label="The day so far" className="mt-7">
      <div className="flex items-baseline gap-2 px-2.5 pb-2">
        <h2 className="text-sm font-semibold text-[var(--color-text)]">The day so far</h2>
        <span className="text-xs text-[var(--color-text-muted)]">{summary}</span>
      </div>
      {groups.length === 0 && <p className="px-2.5 text-xs text-[var(--color-text-muted)]">Nothing yet today. A goal you start shows its plan, questions and finished work here.</p>}
      {groups.map((g) => (
        <div key={g.label} className="mb-3">
          {g.label !== "Today" && <div className="px-2.5 pb-1 pt-2 pl-[4.25rem] text-xs font-medium text-[var(--color-text)]">{g.label}</div>}
          <ol className="relative">
            <span aria-hidden className="absolute bottom-3 left-[3.6rem] top-3 w-px bg-[var(--color-border)]" />
            {g.events.map((e) => <DayItem key={e.key} e={e} now={now} />)}
          </ol>
        </div>
      ))}
    </section>
  );
}

const short = (t: string) => (t.length > 48 ? `${t.slice(0, 46).trimEnd()}…` : t);

function DayItem({ e, now }: { e: DayEvent; now: number }) {
  const time = new Date(e.at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const needs = !!e.row?.need || !!e.card?.open;
  const dot = needs ? "bg-amber-500" : e.at > now - 86_400_000 ? "bg-[var(--color-accent)]" : "border border-[var(--color-text-muted)] bg-[var(--color-panel)]";
  const open = () => (e.card ? openGoals(e.card.goalId) : e.row && openRow(e.row));
  let body: React.ReactNode;
  let action: string | null = null;
  if (e.card) {
    const c = { ...e.card, goalTitle: short(e.card.goalTitle) };
    body = c.kind === "question" ? <><b className="font-medium">{c.goalTitle}</b> asks: {c.question ?? c.title}</>
      : c.kind === "item" ? <><b className="font-medium">{c.goalTitle}</b> finished: {c.title.replace(/^Done: /, "")}</>
      : <><b className="font-medium">{c.goalTitle}</b> checked in</>;
    action = c.open ? (c.kind === "question" ? "Answer" : "Review") : null;
  } else if (e.row) {
    const r = e.row;
    action = r.need?.action ?? null;
    body = r.need ? <><b className="font-medium">{r.title}</b>: {r.need.text.charAt(0).toLowerCase() + r.need.text.slice(1)}</>
      : r.kind === "chat" ? <>You worked on <b className="font-medium">{r.title}</b>{r.detail ? <span className="text-[var(--color-text-muted)]">. {r.detail}</span> : null}</>
      : r.kind === "board" ? <>You drew on <b className="font-medium">{r.title}</b></>
      : r.kind === "notebook" ? <><b className="font-medium">{r.title}</b>, a meeting notebook</>
      : <><b className="font-medium">{r.title}</b> <span className="text-[var(--color-text-muted)]">{r.detail}</span></>;
  }
  return (
    <li className="relative flex items-start gap-3 px-2.5 py-1.5">
      <span className="w-10 shrink-0 pt-px text-right text-xs tabular-nums text-[var(--color-text-muted)]">{time}</span>
      <span aria-hidden className={`relative z-[1] mt-1.5 h-2 w-2 shrink-0 rounded-full ${dot}`} />
      <div className="min-w-0 flex-1 text-sm text-[var(--color-text)]">
        <button type="button" data-home-row="" onClick={open} className="text-left hover:underline focus-visible:underline outline-none">{body}</button>
        {action && (
          <div className="mt-1.5"><button type="button" onClick={open} className={NEED_BTN}>{action}</button></div>
        )}
      </div>
    </li>
  );
}
