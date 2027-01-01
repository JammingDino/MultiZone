import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, Square, Swords, X } from "lucide-react";
import type { CompeteCandidate, CompeteRun } from "@/lib/types";
import { reportError } from "@/lib/reportError";
import { CHROME_ACTIVE, CHROME_OUTLINED, CHROME_QUIET } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { competeShown } from "@/lib/competeShown";
import { usePoll } from "@/lib/usePoll";
import { useApp } from "@/store/app";
import { replyWords } from "@/lib/errors";

const open = (r: CompeteRun) => r.status === "armed" || r.status === "running" || r.status === "ranked";

const STATUS: Record<CompeteRun["status"], string> = {
  armed: "Starts with your message",
  running: "Candidates working",
  ranked: "Picking the best",
  applied: "Applied",
  stopped: "Stopped",
  failed: "Failed",
};

/** "16.4k tokens · $0.12": what the run (or a candidate) cost so far. */
export const costLine = (tokens: number, usd: number | null) =>
  `${tokens >= 1000 ? `${(tokens / 1000).toFixed(1)}k` : tokens} tokens${usd != null ? ` · $${usd.toFixed(2)}` : ""}`;

/** A chat's compete runs, newest first, kept current from the `compete` stream event. */
function useCompeteRuns(chatId: string) {
  const [runs, setRuns] = useState<CompeteRun[]>([]);
  const [heard, setHeard] = useState<Set<string>>(new Set());
  useEffect(() => {
    let on = true;
    setRuns([]);
    setHeard(new Set());
    api.listCompete(chatId).then((rs) => on && setRuns(rs), () => {});
    const off = api.onStream((env) => {
      if (env.chatId !== chatId || env.event.type !== "compete") return;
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

/** "4m 05s": a candidate's time so far, or its turn's length once it ended. */
const elapsed = (c: CompeteCandidate, now: number) => {
  if (!c.startedAt) return null;
  const s = Math.max(0, Math.round(((c.endedAt ?? now) - c.startedAt) / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
};

/** The test result a row shows: regressions in red, else whether the command passes. */
function Tests({ c }: { c: CompeteCandidate }) {
  if (!c.tests) return <span className="text-[var(--color-text-muted)]">{c.status === "testing" ? "testing…" : "—"}</span>;
  const r = c.tests.regressions.length;
  if (r > 0) {
    return (
      <span className="text-[var(--color-danger-ink)]" title={`Newly failing: ${c.tests.regressions.join(", ")}`}>
        {r} {r === 1 ? "test" : "tests"} broken
      </span>
    );
  }
  return c.tests.passed ? (
    <span className="text-green-500" title={c.tests.fixed.length ? `Fixed: ${c.tests.fixed.join(", ")}` : "The test command passes"}>passes</span>
  ) : (
    <span className="text-[var(--color-text-muted)]" title={c.testTail}>fails, as before</span>
  );
}

/** A unified diff, its added and removed lines coloured. */
function DiffView({ runId, k }: { runId: string; k: number }) {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    api.competeDiff(runId, k).then(setText, (e) => setText(`Couldn't load its changes: ${String(e)}`));
  }, [runId, k]);
  if (text === null) return <div className="text-[var(--color-text-muted)]">Loading its changes…</div>;
  if (!text.trim()) return <div className="text-[var(--color-text-muted)]">This candidate changed nothing.</div>;
  return (
    <pre className="max-h-72 overflow-auto rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-1.5 text-2xs leading-snug" data-testid="compete-diff">
      {text.split("\n").map((l, i) => (
        <div
          key={i}
          className={
            l.startsWith("+") && !l.startsWith("+++")
              ? "text-green-500"
              : l.startsWith("-") && !l.startsWith("---")
                ? "text-[var(--color-danger-ink)]"
                : l.startsWith("@@") || l.startsWith("diff ")
                  ? "text-[var(--color-accent)]"
                  : "text-[var(--color-text-muted)]"
          }
        >
          {l || " "}
        </div>
      ))}
    </pre>
  );
}

function Row({ run, c, rank, lead, now }: { run: CompeteRun; c: CompeteCandidate; rank: number | null; lead: boolean; now: number }) {
  const setActiveChat = useApp((s) => s.setActiveChat);
  const time = elapsed(c, run.status === "running" ? now : run.updatedAt); // a stopped run's clock stands still
  const [diff, setDiff] = useState(false);
  const winner = run.winner === c.k;
  // The lead picks while its turn runs; afterwards (or after an apply) the user may.
  const canPick = !winner && !lead && (run.status === "ranked" || run.status === "applied");
  const title = c.diagnosis?.title || "Another cause";
  return (
    <li
      className="border-t border-[var(--color-border)] py-2 first:border-t-0"
      data-testid="compete-candidate"
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
        <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]" title={rank ? `Ranked ${rank}` : undefined}>
          {c.k}.
        </span>
        <span className="min-w-0 flex-1 truncate font-medium" title={c.diagnosis ? `${c.diagnosis.title}: ${c.diagnosis.hypothesis}` : "Told to find a cause no other candidate had"}>
          {title}
        </span>
        {winner && <span className="shrink-0 rounded bg-[var(--color-accent)]/15 px-1.5 text-xs text-[var(--color-accent)]">Picked</span>}
        {!winner && rank === 1 && run.status === "ranked" && (
          <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1.5 text-xs text-[var(--color-text-muted)]">Best ranked</span>
        )}
        <span className="shrink-0 text-xs text-[var(--color-text-muted)]">{c.status === "done" || c.status === "failed" || run.status !== "running" ? "" : c.stoppedByLead ? "stopped by the lead" : c.status}</span>
        {time && (
          <span className="shrink-0 tabular-nums text-xs text-[var(--color-text-muted)]" title={`${c.steps ?? 0} tool calls`} data-testid="compete-time">
            {time}
          </span>
        )}
      </div>
      {c.status === "working" && (c.activity || c.repeated) && (
        <div className="mt-0.5 truncate pl-4 font-mono text-xs text-[var(--color-text-muted)]" data-testid="compete-activity" title={c.activity}>
          {c.steps ?? 0} steps · {c.activity}
          {c.repeated && <span className="text-[var(--color-danger-ink)]"> · repeated ×{c.repeated[1]}: {c.repeated[0]}</span>}
        </div>
      )}
      <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 pl-4 text-xs">
        <Tests c={c} />
        {c.tests && (
          <span className="text-[var(--color-text-muted)]" title="Each candidate writes a test that shows the bug. Whether this one passes its own, and how many of the others' it passes">
            {c.reproCommand && c.reproFiles.length ? `own test ${c.ownRepro ? "passes" : "fails"}` : "wrote no test"} · passes {c.crossPassed} of the others’
          </span>
        )}
        <span className="tabular-nums" title={c.diffStat.files.join("\n")}>
          <span className="text-green-500">+{c.diffStat.added}</span> <span className="text-[var(--color-danger-ink)]">−{c.diffStat.removed}</span>
        </span>
        <span className="hidden tabular-nums text-[var(--color-text-muted)] sm:inline">{costLine(c.tokens, c.costUsd)}</span>
        <span className="ml-auto" />
        <button onClick={() => void setActiveChat(c.subchatId, "right")} className={`shrink-0 rounded px-1.5 py-0.5 ${CHROME_QUIET}`} title="Open this candidate's chat beside this one">
          Open
        </button>
        <button onClick={() => setDiff((d) => !d)} aria-expanded={diff} className={`shrink-0 rounded px-1.5 py-0.5 ${CHROME_QUIET}`} title="This candidate's change">
          {diff ? "Hide changes" : "See changes"}
        </button>
        {canPick && (
          <button
            onClick={() => void api.pickCompete(run.id, c.k).catch(reportError("Couldn't apply that candidate"))}
            className={`shrink-0 rounded px-2 py-0.5 ${rank === 1 && run.status === "ranked" ? CHROME_ACTIVE : CHROME_OUTLINED}`}
            title={run.status === "applied" ? "Take the applied change off and put this one on. Restore undoes it" : "Apply this candidate's change to the project. Restore undoes it"}
          >
            {run.status === "applied" ? "Use this one instead" : "Use this one"}
          </button>
        )}
      </div>
      {winner && run.reason && <div className="mt-0.5 pl-4 text-xs text-[var(--color-text-muted)]">{run.reason === "picked by the user" ? "Your pick" : `Why: ${run.reason}`}</div>}
      {diff && <div className="mt-1"><DiffView runId={run.id} k={c.k} /></div>}
    </li>
  );
}

/** The time, each second while `on`, for the candidates' clocks. */
function useNow(on: boolean) {
  const [now, setNow] = useState(Date.now);
  usePoll(() => setNow(Date.now()), 1000, on);
  return now;
}

// Cards hidden this session. shortcut: not stored, so a reload shows an open run's card again; keep it per run if that grates.
const hidden = new Set<string>();
// Shut cards, kept so that a stopped run shut by the user stays shut after a reload.
const CLOSED = "mz.competeClosed";
const closed = (): string[] => { try { return JSON.parse(localStorage.getItem(CLOSED) ?? "[]") as string[]; } catch { return []; } };
const shut = (id: string) => { hidden.add(id); try { localStorage.setItem(CLOSED, JSON.stringify([...closed(), id].slice(-200))); } catch { /* storage full or off: shut for this session */ } };

/**
 * The chat's compete run above the composer (0.23.3): the task, where it is,
 * and a row per candidate (diagnosis, tests, repro tests, diff size, cost),
 * best ranked first, with its sub-chat and its diff a click away. Stop ends
 * the run and gives the lead its file tools back.
 */
export function CompeteStrip({ chatId }: { chatId: string }) {
  const { runs, heard } = useCompeteRuns(chatId);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  const [, rerender] = useState(0);
  const run = runs[0];
  // An applied run stays (folded, unless it finished in view) so its pick can still be swapped.
  const [fold, setFold] = useState<{ id: string; open: boolean } | null>(null);
  const now = useNow(run?.status === "running");
  if (!run || hidden.has(run.id) || !competeShown(run, heard.has(run.id), closed().includes(run.id))) return null;
  const expanded = fold?.id === run.id ? fold.open : open(run) || heard.has(run.id);
  const setExpanded = () => setFold({ id: run.id, open: !expanded });
  const Chevron = expanded ? ChevronDown : ChevronRight;
  const order = run.ranking.length ? run.ranking : run.candidates.map((c) => c.k);
  const rows = order.map((k) => run.candidates.find((c) => c.k === k)).filter((c): c is CompeteCandidate => Boolean(c));
  const reviewed = run.review?.findings;
  // Beside the task when folded; open, at the foot, where it takes none of the task's room.
  const cost = run.n != null && (
    <span className="hidden shrink-0 text-xs tabular-nums text-[var(--color-text-muted)] sm:inline">
      {run.n} candidates · {costLine(run.tokens, run.costUsd)}
    </span>
  );
  return (
    <div
      data-testid="compete-strip"
      className="@container mx-auto mb-2 max-w-3xl rounded-lg border border-[var(--color-accent)]/35 bg-[var(--color-panel)] px-3 py-2 text-sm"
    >
      <div className="flex items-center gap-2 narrow:flex-wrap narrow:gap-y-0">
        <button
          onClick={setExpanded}
          aria-expanded={expanded}
          aria-label={expanded ? "Hide the candidates" : "Show the candidates"}
          className={`shrink-0 rounded p-0.5 ${CHROME_QUIET}`}
        >
          <Chevron size={13} />
        </button>
        <Swords size={13} className="shrink-0 text-[var(--color-accent)]" />
        {/* On a phone the task has a line of its own under the buttons. */}
        <span className="min-w-0 truncate font-medium narrow:order-last narrow:line-clamp-2 narrow:basis-full narrow:whitespace-normal narrow:px-1" title={run.task}>
          {run.task || "Compete"}
        </span>
        <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1.5 py-0.5 text-xs text-[var(--color-text-muted)]" data-testid="compete-status">
          {/* The lead has finished without picking: it is the user's turn. */}
          {run.status === "ranked" && !streaming ? "Yours to pick" : STATUS[run.status]}
        </span>
        {!expanded && <span className="@max-[26rem]:hidden">{cost}</span>}
        <span className="ml-auto" />
        {open(run) && (
          <button
            onClick={() => void api.stopCompete(run.id).catch(reportError("Couldn't stop competing"))}
            className={`flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-xs ${CHROME_QUIET}`}
            title={run.status === "armed" ? "Don't compete on the next message" : "End the run: the copies go, and the lead can edit files again"}
          >
            <Square size={10} /> {run.status === "armed" ? "Cancel" : "Stop"}
          </button>
        )}
        <button
          onClick={() => { shut(run.id); rerender((n) => n + 1); }}
          aria-label="Hide the compete card"
          title="Hide this card. The run carries on"
          className={`shrink-0 rounded p-0.5 ${CHROME_QUIET}`}
        >
          <X size={12} />
        </button>
      </div>
      {expanded && (
        <div className="mt-1 space-y-1.5 text-xs">
          {run.status === "armed" && (
            <p className="text-[var(--color-text-muted)]">
              The agent reads the issue, then candidates each fix it in their own copy.
            </p>
          )}
          {run.error && <p className="text-[var(--color-danger-ink)]">{replyWords(run.error)}</p>}
          {rows.length > 0 && (
            <ol className="text-sm" data-testid="compete-candidates">
              {rows.map((c) => (
                <Row key={c.k} run={run} c={c} rank={run.ranking.length ? run.ranking.indexOf(c.k) + 1 : null} lead={streaming} now={now} />
              ))}
            </ol>
          )}
          <div className="flex justify-between gap-3">
            <span className="min-w-0 truncate text-xs text-[var(--color-text-muted)]" title={run.testCommand ?? undefined}>
              {run.testCommand && <>Tests: <code>{run.testCommand}</code></>}
            </span>
            {cost}
          </div>
          {reviewed && (
            <div className="text-xs text-[var(--color-text-muted)]">
              Review: {reviewed.length === 0 ? "nothing found" : `${reviewed.length} ${reviewed.length === 1 ? "finding" : "findings"}${run.review?.fixed ? ", sent to the winner to fix" : ""}`}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
