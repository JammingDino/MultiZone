import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronsLeft } from "lucide-react";
import { whenSeen } from "@/lib/appActivity";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { isNotFound } from "@/lib/goneIsDone";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { cardOpen, readyWord, goalStatus, type GoalDetail } from "@/lib/goals";
import { finishedStatus, subState, type ItemStatus } from "@/lib/gridCards";
import { CardView } from "@/components/Goals/GoalTab";
import { ReviewBody } from "./ReviewCards";
import type { CardRow } from "./chatCards";

/** A screen over the board with a clear way back. */
export function Sheet({ title, sub, onClose, children }: { title: string; sub?: string; onClose: () => void; children: ReactNode }) {
  useBackDismiss(true, onClose);
  const pressed = useRef(false); // the tap that opened this ends in a click on whatever is under the finger now: not ours
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => { if (!box.current?.contains(document.activeElement)) box.current?.focus({ preventScroll: true }); }, []); // so Escape is heard
  return (
    <div ref={box} tabIndex={-1} role="dialog" aria-label={title} className="mz-sheet pointer-events-auto outline-none" onPointerDownCapture={() => { pressed.current = true; }} onClickCapture={(e) => { if (e.detail && !pressed.current) { e.stopPropagation(); e.preventDefault(); } }} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); }}>
      <header>
        <button type="button" onClick={onClose} aria-label="Back to the board"><ChevronsLeft size={18} />Board</button>
        <div><b>{title}</b>{sub && <i>{sub}</i>}</div>
      </header>
      <div className="mz-sheet-body">{children}</div>
    </div>
  );
}

/** A goal frame on a phone: the lead, a row per sub-agent with its state, and one row for what is ready for a look. */
export function GoalSheet({ goal, rows, onOpen, onClose }: { goal: string; rows: CardRow[]; onOpen: (chat: string) => void; onClose: () => void }) {
  const [g, setG] = useState<GoalDetail | null>(null), [look, setLook] = useState(false), [gone, setGone] = useState(false);
  useEffect(() => {
    const read = () => void api.getGoal(goal).then((d) => { setG(d); setGone(false); }, (e) => isNotFound(e) && setGone(true));
    read();
    const again = whenSeen(read), un = api.onGoalsChanged((e) => { if (!e.id || e.id === goal) again(); });
    return () => void un.then((f) => f());
  }, [goal]);
  const stateOf = (chat: string | null) => rows.find((r) => r.chat === chat);
  const ready = (g?.cards ?? []).filter(cardOpen);
  const line = (key: string, name: string, chat: string | null, status: ItemStatus | null, note = "") => {
    const r = stateOf(chat), s = status ? subState(status, { state: r?.state ?? "idle", word: r?.word ?? "" }, note) : { state: r?.state ?? "idle", word: r?.word ?? "Lead" };
    return (
      <button key={key} type="button" className="mz-gc-row" data-state={s.state === "needs" ? "needs" : s.state === "working" ? "working" : status && finishedStatus(status) ? "done" : s.state} disabled={!chat}
        onClick={() => chat && onOpen(chat)}>
        <span aria-hidden className="mz-gc-dot" /><span className="mz-gc-row-title">{name}</span><span className="mz-gc-row-word">{s.word}</span>
      </button>
    );
  };
  return (
    <Sheet title={g?.title ?? "Goal"} sub={g ? goalStatus(g) : gone ? "Can't open this goal here" : "Reading the goal"} onClose={onClose}>
      {g && <>
        {ready.length > 0 && (
          <button type="button" className="mz-gc-row mz-sheet-ready" data-state="needs" aria-expanded={look} onClick={() => setLook((o) => !o)}>
            <span aria-hidden className="mz-gc-dot" /><span className="mz-gc-row-title">{readyWord(ready)}</span><span className="mz-gc-row-word">{look ? "Hide" : "Show"}</span>
          </button>
        )}
        {look && ready.map((c) => <div key={c.id} className="mz-sheet-card"><CardView card={c} onSaved={() => api.getGoal(goal).then(setG, () => {})} /></div>)}
        {g.leadChatId && line("lead", "Lead", g.leadChatId, null)}
        {g.items.map((it) => line(it.id, it.title, it.chatId, it.status, it.note ?? ""))}
        {!g.items.length && <p className="mz-sheet-empty">No steps planned yet.</p>}
      </>}
    </Sheet>
  );
}

/** What a chat waits for, answered with big buttons: its tool approval or question, the chat's own, so answering here is answering there. */
export function NeedsSheet({ chat, title, onOpen, onClose }: { chat: string; title: string; onOpen: () => void; onClose: () => void }) {
  const approvals = useApp((s) => s.pendingApprovalByChat[chat]?.length ?? 0), asks = useApp((s) => s.questionsByChat[chat]?.length ?? 0);
  useEffect(() => { if (!approvals && !asks) onClose(); }, [approvals, asks]); // eslint-disable-line react-hooks/exhaustive-deps -- answered: back to the board
  return (
    <Sheet title={title} sub="Waiting for you" onClose={onClose}>
      {approvals > 0 && <ReviewBody kind="approval" chat={chat} card={null} settled={() => {}} />}
      {asks > 0 && <ReviewBody kind="question" chat={chat} card={null} settled={() => {}} />}
      <button type="button" className="mz-sheet-open" onClick={onOpen}>Open the chat</button>
    </Sheet>
  );
}
