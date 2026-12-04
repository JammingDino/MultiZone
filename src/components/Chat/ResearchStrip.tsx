import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, Square, Telescope, X } from "lucide-react";
import type { ResearchRun } from "@/lib/types";
import { teamProgress } from "@/lib/teamProgress";
import { reportError } from "@/lib/reportError";
import { CHROME_QUIET } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";

const live = (r: ResearchRun) => r.status === "queued" || r.status === "running";
const many = (n: number, one: string, other: string) => `${n} ${n === 1 ? one : other}`;

/**
 * Live: "searches 3/8 · pages 2/6", the same line the run's tool results carry. Finished: what it used,
 * "used 2 searches · 5 pages" (3 Dec review): the budget is a cap, so 2/20 on a done run read as unfinished.
 */
export const budgetLine = (r: ResearchRun) => {
  const counts = `searches ${r.searches}/${r.maxSearches} · pages ${r.fetches}/${r.maxFetches}`;
  if (live(r)) return counts;
  const why = r.stopReason && VALVES[r.stopReason];
  return why ? `stopped at ${counts}: ${why}` : `used ${many(r.searches, "search", "searches")} · ${many(r.fetches, "page", "pages")}`;
};

/** Why a run required to spend its budget answered early (`researchRequirement`, 4 Dec review). */
const VALVES: Record<string, string> = {
  dry: "searches stopped finding new pages",
  stuck: "it stopped making progress",
  nudges: "it kept answering after 8 reminders",
  limit: "the turn ran out of steps",
};

/**
 * A chat's research runs, newest first, kept current from the `research`
 * stream event (a stop announces itself there too). `heard` holds the ids that
 * moved while this was mounted: a run that finished then is news, one loaded
 * finished is history.
 */
export function useResearchRuns(chatId: string) {
  const [runs, setRuns] = useState<ResearchRun[]>([]);
  const [heard, setHeard] = useState<Set<string>>(new Set());
  useEffect(() => {
    let on = true;
    setRuns([]);
    setHeard(new Set());
    api.listResearch(chatId).then((rs) => on && setRuns(rs), () => {});
    const off = api.onStream((env) => {
      if (env.chatId !== chatId || env.event.type !== "research") return;
      const run = env.event.run;
      setRuns((cur) => (cur.some((r) => r.id === run.id) ? cur.map((r) => (r.id === run.id ? run : r)) : [run, ...cur]));
      setHeard((h) => new Set(h).add(run.id));
    });
    return () => {
      on = false;
      void off.then((u) => u());
    };
  }, [chatId]);
  return { runs, heard };
}

function statusOf(run: ResearchRun, orphan: boolean): string {
  if (run.status === "queued") return "Starts with your message";
  if (run.status === "done") return "Done";
  // A team lead waiting on its parts, then writing from them (0.23.3).
  if (run.status === "running" && run.parts?.some(live)) return "Parts researching";
  if (run.status === "running" && run.parts?.length && run.stopReason !== "budget") return "Reconciling";
  if (orphan || run.stopReason === "interrupted") return "Interrupted";
  if (run.status === "stopped") return "Stopped";
  return run.stopReason === "budget" ? "Writing the answer" : "Researching";
}

/** A thin bar of `used` out of `max`; `text` replaces the "used/max" figure. */
function Bar({ label, used, max, text }: { label: string; used: number; max: number; text?: string }) {
  return (
    <div className="flex items-center gap-2">
      <span className="w-14 shrink-0 text-[var(--color-text-muted)]">{label}</span>
      <div className="h-1 flex-1 overflow-hidden rounded-full bg-[var(--color-panel-hover)]">
        <div className="h-full rounded-full bg-[var(--color-accent)] transition-[width]" style={{ width: `${max ? Math.min(100, (used / max) * 100) : 0}%` }} />
      </div>
      <span className="shrink-0 text-right tabular-nums text-[var(--color-text-muted)]" style={{ minWidth: "2.5rem" }}>{text ?? `${used}/${max}`}</span>
    </div>
  );
}

/** A team lead's parts (0.23.3): one row each, with its own bars and a way to its sub-chat. */
function Parts({ parts }: { parts: ResearchRun[] }) {
  const setActiveChat = useApp((s) => s.setActiveChat);
  return (
    <ol className="space-y-1" data-testid="research-parts">
      {parts.map((p, i) => (
        <li key={p.id} className="rounded border border-[var(--color-border)] px-1.5 py-1" data-testid="research-part">
          <div className="flex items-center gap-1.5">
            <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">{i + 1}.</span>
            <span className="min-w-0 flex-1 truncate" title={p.question}>{p.question}</span>
            <span className="shrink-0 text-[10px] text-[var(--color-text-muted)]">{statusOf(p, false)}</span>
            {p.subchatId && (
              <button
                onClick={() => void setActiveChat(p.subchatId!, "right")}
                className={`shrink-0 rounded px-1 ${CHROME_QUIET}`}
                title="Open this part's sub-chat"
              >
                Open
              </button>
            )}
          </div>
          <div className="mt-1 space-y-0.5">
            <Bar label="Searches" used={p.searches} max={p.maxSearches} />
            <Bar label="Pages" used={p.fetches} max={p.maxFetches} />
          </div>
        </li>
      ))}
    </ol>
  );
}

/**
 * What a run has so far: its bars, sub-questions, pages read and the way to its answer.
 * A team run is one merged "Research" bar with no per-part rows and no page list (BN 6):
 * in the chat's card always (the answer carries the merged list), elsewhere while it runs.
 */
function RunDetail({ run, compact = false }: { run: ResearchRun; compact?: boolean }) {
  const jumpToMessage = useApp((s) => s.jumpToMessage);
  const team = run.parts && run.parts.length > 0 ? run.parts : null;
  const merged = team && (compact || live(run));
  return (
    <div className="mt-1.5 space-y-1.5 text-[11px]">
      {merged ? (
        <Bar
          label="Research"
          used={run.status === "done" ? 100 : Math.round(teamProgress(team) * 100)}
          max={100}
          text={`${team.filter((p) => p.status === "done").length}/${team.length} parts`}
        />
      ) : (
        <>
          {/* Bars against the cap only while it runs: a finished run's header line says what it used. */}
          {live(run) && <Bar label="Searches" used={run.searches} max={run.maxSearches} />}
          {live(run) && <Bar label="Pages" used={run.fetches} max={run.maxFetches} />}
          {team && <Parts parts={team} />}
        </>
      )}
      {run.subQuestions.length > 0 && (
        <ul className="list-disc space-y-0.5 pl-4 text-[var(--color-text-muted)]">
          {run.subQuestions.map((q, i) => <li key={i}>{q}</li>)}
        </ul>
      )}
      {run.sources.length > 0 && !merged && (
        <ol className="space-y-0.5">
          {run.sources.map((s) => (
            <li key={s.n} className="truncate">
              <span className="tabular-nums text-[var(--color-text-muted)]">[{s.n}] </span>
              <a href={s.url} target="_blank" rel="noreferrer" title={s.url} className="text-[var(--color-accent)] hover:underline">
                {s.title || s.url}
              </a>
            </li>
          ))}
        </ol>
      )}
      {run.notes.length > 0 && (
        <div className="text-[var(--color-text-muted)]">{run.notes.length} {run.notes.length === 1 ? "note" : "notes"}</div>
      )}
      {run.answerMessageId && (
        <button
          onClick={() => void jumpToMessage(run.chatId, run.answerMessageId!)}
          className={`rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
          title="Scroll to the answer this run wrote"
        >
          Open the answer
        </button>
      )}
    </div>
  );
}

function StopButton({ run, orphan }: { run: ResearchRun; orphan: boolean }) {
  if (!live(run) || (run.stopReason === "budget" && !orphan)) return null;
  return (
    <button
      onClick={() => void api.stopResearch(run.id).catch(reportError("Couldn't stop the research"))}
      className={`flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
      title={run.status === "queued" ? "Don't research the next message" : orphan ? "Close this run" : "Stop searching and answer from what it has"}
    >
      <Square size={10} /> {run.status === "queued" ? "Cancel" : orphan ? "Close" : "Answer now"}
    </button>
  );
}

// Cards hidden this session. shortcut: not stored, so a reload shows a live run's card again; keep it per run if that grates.
const hidden = new Set<string>();

/**
 * The chat's research run above the composer (0.22.x; a card since 0.23.x):
 * the question, where it is, and its budget as it is spent, with the details
 * a click away. A run that finishes while the chat is open stays until hidden;
 * every run, hidden or not, is listed in the workspace's Research section.
 */
export function ResearchStrip({ chatId }: { chatId: string }) {
  const { runs, heard } = useResearchRuns(chatId);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  const [open, setOpen] = useState(true);
  const [, rerender] = useState(0);
  const run = runs[0];
  if (!run || hidden.has(run.id) || (!live(run) && !heard.has(run.id))) return null;
  // Running with no turn going, as loaded: the app quit mid-run. Close closes it (the backend's "interrupted").
  const orphan = !heard.has(run.id) && run.status === "running" && !streaming;
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <div
      data-testid="research-strip"
      className="mx-auto mb-2 max-w-3xl rounded-lg border border-[var(--color-accent)]/35 bg-[var(--color-panel)] px-2.5 py-1.5 text-xs"
    >
      <div className="flex items-center gap-2">
        <button
          onClick={() => setOpen((o) => !o)}
          aria-expanded={open}
          aria-label={open ? "Hide the research details" : "Show the research details"}
          className={`shrink-0 rounded p-0.5 ${CHROME_QUIET}`}
        >
          <Chevron size={12} />
        </button>
        <Telescope size={13} className="shrink-0 text-[var(--color-accent)]" />
        <span className="min-w-0 truncate font-medium" title={run.question}>
          {run.question}
        </span>
        <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-muted)]">
          {statusOf(run, orphan)}
        </span>
        {/* A running team's own counters aren't its progress: the merged bar below is (BN 6). */}
        {!(live(run) && run.parts?.length) && (
          <span className="hidden shrink-0 tabular-nums text-[var(--color-text-muted)] sm:inline" data-testid="research-budget">
            {budgetLine(run)}
          </span>
        )}
        <span className="ml-auto" />
        <StopButton run={run} orphan={orphan} />
        <button
          onClick={() => focusWorkspace("research")}
          className={`hidden shrink-0 rounded px-1.5 py-0.5 sm:block ${CHROME_QUIET}`}
          title="Every research run in this chat, in the workspace's Research section"
        >
          All research
        </button>
        <button
          onClick={() => { hidden.add(run.id); rerender((n) => n + 1); }}
          aria-label="Hide the research card"
          title="Hide this card. The run carries on, and stays in the Research section"
          className={`shrink-0 rounded p-0.5 ${CHROME_QUIET}`}
        >
          <X size={12} />
        </button>
      </div>
      {open && <RunDetail run={run} compact />}
    </div>
  );
}

/** The workspace's Research section (0.23.x): every run in the chat, newest first. */
export function ResearchSection({ chatId }: { chatId: string }) {
  const { runs } = useResearchRuns(chatId);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  const [open, setOpen] = useState<string | null>(null);
  if (runs.length === 0) {
    return (
      <p className="text-[11px] text-[var(--color-text-muted)]">
        No research in this chat yet. Press the telescope in the composer, or type /research and a question: the agent
        searches and reads pages on a budget, then answers with its sources.
      </p>
    );
  }
  return (
    <ul className="space-y-1.5" data-testid="research-section">
      {runs.map((r) => {
        // The newest is open until another is picked; "" closes every one.
        const isOpen = open === r.id || (open === null && r === runs[0]);
        const orphan = r.status === "running" && !streaming;
        const Chevron = isOpen ? ChevronDown : ChevronRight;
        return (
          <li key={r.id} className="rounded-md border border-[var(--color-border)] px-2 py-1.5">
            <button onClick={() => setOpen(isOpen ? "" : r.id)} aria-expanded={isOpen} className="flex w-full items-start gap-1.5 text-left">
              <Chevron size={12} className="mt-0.5 shrink-0 text-[var(--color-text-muted)]" />
              <span className="line-clamp-3 min-w-0 flex-1 font-medium" title={r.question}>{r.question}</span>
              <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-muted)]">
                {statusOf(r, orphan)}
              </span>
            </button>
            <div className="mt-0.5 flex items-center gap-2 pl-[18px] text-[10px] text-[var(--color-text-muted)]">
              {live(r) && r.parts?.length ? (
                <span>team of {r.parts.length}</span>
              ) : (
                <>
                  <span className="tabular-nums">{budgetLine(r)}</span>
                  <span>· {r.sources.length} {r.sources.length === 1 ? "source" : "sources"}</span>
                  {r.parts && r.parts.length > 0 && <span>· team of {r.parts.length}</span>}
                </>
              )}
              <span className="ml-auto" />
              <StopButton run={r} orphan={orphan} />
            </div>
            {isOpen && <div className="pl-[18px]"><RunDetail run={r} /></div>}
          </li>
        );
      })}
    </ul>
  );
}
