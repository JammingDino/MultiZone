import { useEffect, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, ChevronsLeft, Maximize2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { cardOpen, STATUS_LABEL, type GoalDetail } from "@/lib/goals";
import { finishedStatus, subState, type ItemStatus } from "@/lib/gridCards";
import { CardView } from "@/components/Goals/GoalTab";
import { ReviewBody } from "./ReviewCards";
import type { CardRow } from "./chatCards";

/** Phone only: hop between the board's chats, goals and widgets one at a time, or back to all of it. Every button 44 px. */
export function PlaceBar({ i, n, name, onHop, onAll }: { i: number; n: number; name: string; onHop: (d: number) => void; onAll: () => void }) {
  return (
    <div role="group" aria-label="Move between the things on this board" className="mz-pb pointer-events-auto">
      <button type="button" aria-label="Previous" onClick={() => onHop(-1)}><ChevronLeft size={20} /></button>
      <span className="mz-pb-name" aria-live="polite"><b>{name}</b><i>{i + 1} of {n}</i></span>
      <button type="button" aria-label="Next" onClick={() => onHop(1)}><ChevronRight size={20} /></button>
      <button type="button" aria-label="Show the whole board" className="mz-pb-all" onClick={onAll}><Maximize2 size={16} />All</button>
    </div>
  );
}

/** A screen over the board with a clear way back. */
export function Sheet({ title, sub, onClose, children }: { title: string; sub?: string; onClose: () => void; children: ReactNode }) {
  useBackDismiss(true, onClose);
  return (
    <div role="dialog" aria-label={title} className="mz-sheet pointer-events-auto" onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); }}>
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
    const read = () => void api.getGoal(goal).then((d) => { setG(d); setGone(false); }, () => setGone(true));
    read();
    const un = api.onGoalsChanged((e) => { if (e.id === goal) read(); });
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
    <Sheet title={g?.title ?? "Goal"} sub={g ? STATUS_LABEL[g.status] : gone ? "Can't open this goal here" : "Reading the goal"} onClose={onClose}>
      {g && <>
        {ready.length > 0 && (
          <button type="button" className="mz-gc-row mz-sheet-ready" data-state="needs" aria-expanded={look} onClick={() => setLook((o) => !o)}>
            <span aria-hidden className="mz-gc-dot" /><span className="mz-gc-row-title">{ready.length} ready for your look</span><span className="mz-gc-row-word">{look ? "Hide" : "Show"}</span>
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
