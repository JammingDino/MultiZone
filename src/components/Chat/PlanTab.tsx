import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import { planOf } from "@/lib/tabLayout";
import { PlanReview } from "./PlanReview";
import { TaskPanel } from "./TaskPanel";
import { approveAndRun } from "./PlanStrip";

/**
 * A chat's plan in a tab of its own (30 Nov review, BD 7): the waiting plan with
 * every step's full detail in one column, editable and approvable as in the
 * Plan panel; once it runs, the task list with its controls.
 */
export function PlanTab({ tab }: { tab: string }) {
  const chatId = planOf(tab)!;
  const pending = useApp((s) => s.pendingPlanByChat[chatId] ?? null);
  const streaming = useApp((s) => Boolean(s.streamingByChat[chatId]));
  const loadPendingPlan = useApp((s) => s.loadPendingPlan);
  const loadPlanTree = useApp((s) => s.loadPlanTree);
  const rejectPlan = useApp((s) => s.rejectPlan);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void loadPendingPlan(chatId);
    void loadPlanTree(chatId);
  }, [chatId, loadPendingPlan, loadPlanTree]);

  const run = (f: () => Promise<void>) => async () => {
    setBusy(true);
    try {
      await f();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div data-plan-tab className="mz-view-in mx-auto flex min-h-0 w-full max-w-3xl flex-1 flex-col gap-3 overflow-y-auto p-4">
      {pending ? (
        <PlanReview
          full
          plan={pending}
          busy={busy}
          onApprove={(steps, edited) => void run(() => approveAndRun(chatId, pending, steps, edited))()}
          onReject={() => void run(() => rejectPlan(chatId, pending.id))()}
        />
      ) : (
        <TaskPanel chatId={chatId} streaming={streaming} full />
      )}
    </div>
  );
}
