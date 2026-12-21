import { useEffect } from "react";
import { useApp } from "@/store/app";
import { ChatApprovals } from "@/components/Chat/ChatPanel";
import { LockGate } from "@/components/Chat/LockGate";
import { ReviewQueue } from "@/components/Chat/ReviewQueue";
import { AskUserCard } from "@/components/Message/StepBlock";
import { CardView } from "@/components/Goals/GoalTab";
import type { GoalCard } from "@/lib/goals";
import type { ReviewKind } from "@/lib/gridCards";

/**
 * What a review card on a board holds (The Grid, step 5): the chat's own tool approval, question or review queue, or the
 * goal's own review card, with their own buttons and logic, so answering here is answering there. `settled`: it was
 * answered from inside (the board reads again what waits).
 */
export function ReviewBody({ kind, chat, card, settled }: { kind: ReviewKind; chat: string; card: GoalCard | null; settled: () => void }) {
  if (kind === "goal") return card ? <CardView card={card} onSaved={settled} /> : null;
  return (
    <LockGate chatId={chat}>
      {kind === "approval" ? <div className="flex flex-col gap-2"><ChatApprovals chatId={chat} /></div>
        : kind === "question" ? <Question chat={chat} />
        : <ReviewQueue chatId={chat} embedded empty={<Settled run={settled} />} />}
    </LockGate>
  );
}

function Question({ chat }: { chat: string }) {
  const q = useApp((s) => s.questionsByChat[chat]?.[0]);
  return q ? <AskUserCard key={q.id} chatId={q.chatId} questionId={q.id} questions={q.questions} quiet /> : null;
}

/** The review queue emptied: every change was applied or thrown away. */
function Settled({ run }: { run: () => void }) {
  useEffect(() => run(), []); // eslint-disable-line react-hooks/exhaustive-deps -- once, as it empties
  return null;
}
