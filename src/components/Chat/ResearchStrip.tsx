import { useEffect, useState } from "react";
import { Telescope, Square } from "lucide-react";
import type { ResearchRun } from "@/lib/types";
import { reportError } from "@/lib/reportError";
import { CHROME_QUIET } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";

/** "searches 3/8 · pages 2/6", the same line the run's tool results carry. */
export const budgetLine = (r: ResearchRun) =>
  `searches ${r.searches}/${r.maxSearches} · pages ${r.fetches}/${r.maxFetches}`;

/**
 * A research run's budget as it is spent (0.22.x), above the composer while
 * the run is armed or running. The answer carries the sources, so a finished
 * run shows nothing here.
 */
export function ResearchStrip({ chatId }: { chatId: string }) {
  const [run, setRun] = useState<ResearchRun | null>(null);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  // Read at load rather than heard from a turn: only then can it be left over from a quit.
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let live = true;
    setRun(null);
    api.listResearch(chatId).then((runs) => {
      if (!live) return;
      setRun(runs[0] ?? null);
      setLoaded(true);
    }, () => {});
    const off = api.onStream((env) => {
      if (env.chatId !== chatId || env.event.type !== "research") return;
      setRun(env.event.run);
      setLoaded(false);
    });
    return () => {
      live = false;
      void off.then((u) => u());
    };
  }, [chatId]);

  if (!run || (run.status !== "queued" && run.status !== "running")) return null;
  // Running with no turn going: the app quit mid-run. Close closes it (the backend's "interrupted").
  const orphan = loaded && run.status === "running" && !streaming;
  const spent = run.stopReason === "budget" && !orphan;
  const status =
    run.status === "queued" ? "Starts with your message" : orphan ? "Interrupted" : spent ? "Writing the answer" : "Researching";
  return (
    <div
      data-testid="research-strip"
      className="mx-auto mb-2 flex max-w-3xl items-center gap-2 rounded-lg border border-[var(--color-accent)]/35 bg-[var(--color-panel)] px-2.5 py-1.5 text-xs"
    >
      <Telescope size={13} className="shrink-0 text-[var(--color-accent)]" />
      <span className="min-w-0 max-w-[16rem] truncate font-medium" title={run.question}>
        {run.question}
      </span>
      <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-muted)]">
        {status}
      </span>
      <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]" data-testid="research-budget">
        {budgetLine(run)}
      </span>
      {run.notes.length > 0 && (
        <span className="hidden shrink-0 text-[var(--color-text-muted)] sm:inline">
          · {run.notes.length} {run.notes.length === 1 ? "note" : "notes"}
        </span>
      )}
      {!spent && (
        <button
          onClick={() => void api.stopResearch(run.id).then(setRun, reportError("Couldn't stop the research"))}
          className={`ml-auto flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
          title={run.status === "queued" ? "Don't research the next message" : orphan ? "Close this run" : "Stop searching and answer from what it has"}
        >
          <Square size={10} /> {run.status === "queued" ? "Cancel" : orphan ? "Close" : "Answer now"}
        </button>
      )}
    </div>
  );
}
