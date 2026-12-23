import { Check, ExternalLink, Play, RotateCcw, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useAutomationRuns } from "@/lib/automationRuns";
import { waitingChat } from "@/lib/runNews";
import { reportError } from "@/lib/reportError";
import { BTN } from "@/components/Settings/AutomationSource";
import { PRIMARY_ACTION } from "@/lib/chrome";
import type { TriggerRun } from "@/lib/types";

const YES = `flex items-center gap-1 rounded px-3 py-1 text-sm coarse:min-h-11 ${PRIMARY_ACTION}`;

/** What a run asks and its answers: in Settings, Automations, and in the run's own chat (there with only that chat's steps). */
export function RunAsks({ run: r, chatId, openChat }: { run: TriggerRun; chatId?: string; openChat?: (id: string | null) => void }) {
  return (r.waiting ?? []).filter((w) => !chatId || waitingChat(r, w.step) === chatId).map((w) => { // two paths can wait at once, each for its own answer
    const answer = (approve: boolean, again: boolean, failed: string) => () => void api.answerTriggerApproval(r.id, approve, undefined, again, w.step).catch(reportError(failed));
    return (
      <div key={w.step} data-waiting-step={w.step}>
        <div className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-xs">{w.message}</div>
        <div className="mt-2 flex flex-wrap gap-2">
          {w.cutOff ? (
            <>
              <button className={YES} onClick={answer(true, false, "Couldn't carry on")}><Play size={14} /> {w.canRepeat ? "Carry on without repeating it" : "Carry on"}</button>
              {w.canRepeat && <button className={BTN} onClick={answer(true, true, "Couldn't run it again")}><RotateCcw size={14} /> Run it again</button>}
            </>
          ) : (
            <button className={YES} onClick={answer(true, false, "Couldn't approve")}><Check size={14} /> Approve</button>
          )}
          <button className={BTN} onClick={answer(false, false, "Couldn't stop the run")}><X size={14} /> Stop here</button>
          {openChat && waitingChat(r, w.step) && <button className={BTN} onClick={() => openChat(waitingChat(r, w.step))}><ExternalLink size={14} /> Open the chat</button>}
        </div>
      </div>
    );
  });
}

/** An automation stopped in this chat to ask you: answered here, where what it is asking about is. */
export function WaitingRun({ chatId }: { chatId: string }) {
  const { runs } = useAutomationRuns();
  return runs.filter((r) => r.status === "waiting" && r.waiting?.some((w) => waitingChat(r, w.step) === chatId)).map((r) => (
    <section key={r.id} aria-label={`${r.triggerName} is waiting for you`} className="rounded-lg border border-[var(--color-accent)] p-3">
      <h3 className="text-sm font-medium">{r.triggerName} is waiting for you</h3>
      <RunAsks run={r} chatId={chatId} />
    </section>
  ));
}
