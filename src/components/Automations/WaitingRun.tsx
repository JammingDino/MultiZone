import { Check, ExternalLink, Play, RotateCcw, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useAutomationRuns } from "@/lib/automationRuns";
import { waitingChat, wentOnIn } from "@/lib/runNews";
import { reportError } from "@/lib/reportError";
import { BTN } from "@/components/Settings/AutomationSource";
import { PRIMARY_ACTION } from "@/lib/chrome";
import type { TriggerRun } from "@/lib/types";

const YES = `flex items-center gap-1 rounded px-3 py-1 text-sm coarse:min-h-11 ${PRIMARY_ACTION}`;

/** What a run asks and its answers: in Settings, Automations, and in the run's own chat (there with only that chat's steps). */
export function RunAsks({ run: r, chatId, openChat }: { run: TriggerRun; chatId?: string; openChat?: (id: string | null) => void }) {
  return (r.waiting ?? []).filter((w) => !chatId || waitingChat(r, w.step) === chatId).map((w) => { // two paths can wait at once, each for its own answer
    const answer = (approve: boolean, again: boolean, failed: string) => (e: React.MouseEvent) => { if (e.detail < 2) void api.answerTriggerApproval(r.id, approve, undefined, again, w.step).catch(reportError(failed)); };
    return (
      <div key={w.step} data-waiting-step={w.step}>
        <div className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-xs">{w.message}</div>
        <div className="mt-2 flex flex-wrap gap-2">
          {/* locked: opened first, then answered */}
          {r.locked ? null : w.cutOff ? (
            <>
              <button className={YES} onClick={answer(true, false, "Couldn't carry on")}><Play size={14} /> {w.canRepeat ? "Carry on without repeating it" : "Carry on"}</button>
              {w.canRepeat && <button className={BTN} onClick={answer(true, true, "Couldn't run it again")}><RotateCcw size={14} /> Run it again</button>}
            </>
          ) : (
            <button className={YES} onClick={answer(true, false, "Couldn't approve")}><Check size={14} /> Approve</button>
          )}
          {!r.locked && <button className={BTN} onClick={answer(false, false, "Couldn't stop the run")}><X size={14} /> Stop here</button>}
          {openChat && waitingChat(r, w.step) && <button className={BTN} onClick={() => openChat(waitingChat(r, w.step))}><ExternalLink size={14} /> Open the chat</button>}
        </div>
      </div>
    );
  });
}

/** An automation's run in this chat that wants you: one stopped to ask is answered here, where what it is asking about is; one that failed is tried again. */
export function WaitingRun({ chatId }: { chatId: string }) {
  const { runs, news } = useAutomationRuns();
  const next = wentOnIn(runs, chatId);
  const here = news.filter((n) => n.what === "failed" ? n.chatId === chatId : runs.some((r) => r.id === n.runId && r.waiting?.some((w) => waitingChat(r, w.step) === chatId))).map((n) => (
    <section key={n.runId} aria-label={n.name} className={`rounded-lg border p-3 ${n.what === "waiting" ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`}>
      {n.what === "waiting" ? (
        <>
          <h3 className="text-sm font-medium">{n.name} is waiting for you</h3>
          <RunAsks run={runs.find((r) => r.id === n.runId)!} chatId={chatId} />
        </>
      ) : (
        <div className="flex flex-wrap items-center gap-3">
          <h3 className="min-w-0 flex-1 text-sm">This run of {n.name} failed.</h3>
          <button className={BTN} title="Goes on from the step that failed" onClick={(e) => e.detail < 2 && void api.retryTriggerRun(n.runId).catch(reportError("Couldn't start the run"))}><RotateCcw size={14} /> Try again</button>
        </div>
      )}
    </section>
  ));
  if (here.length || !next) return here;
  return (
    <p className="text-xs text-[var(--color-text-muted)]">
      This run went on in another chat. <button type="button" className="underline hover:text-[var(--color-text)] coarse:min-h-11" onClick={() => void useApp.getState().setActiveChat(next)}>Open it</button>
    </p>
  );
}
