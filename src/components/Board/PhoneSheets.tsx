import { useEffect, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, ChevronsLeft, Maximize2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { cardOpen, STATUS_LABEL, type GoalDetail } from "@/lib/goals";
import { finishedStatus, subState, type ItemStatus } from "@/lib/gridCards";
import { CardView } from "@/components/Goals/GoalTab";
import { ReviewBody } from "./ReviewCards";
import { autoFor, autoWatch, inputOf, readAutos, RUN_WORD, type CardRow } from "./chatCards";
import { autoNodes, autoStates, money, withNodeText, type AutoNode } from "@/lib/gridCards";
import { phoneStandalone } from "@/lib/remote/phone";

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
function Sheet({ title, sub, onClose, children }: { title: string; sub?: string; onClose: () => void; children: ReactNode }) {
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

/** An automation frame on a phone: what sets it off, each step in order with its last run, and On/Off, Run now and Edit. The same actions as the frame, so the same safety: nothing here turns one on or runs it but your tap. */
export function AutoSheet({ id, onOpen, onClose }: { id: string; onOpen: (chat: string) => void; onClose: () => void }) {
  const [, tick] = useState(0), [edit, setEdit] = useState<string | null>(null), [draft, setDraft] = useState(""), [zone, setZone] = useState(""), [err, setErr] = useState(""), [busy, setBusy] = useState(false), [read, setRead] = useState(false);
  const zones = useApp((s) => s.zones);
  useEffect(() => {
    const f = () => { setRead(true); tick((n) => n + 1); };
    autoWatch.add(f); readAutos([id]);
    return () => void autoWatch.delete(f);
  }, [id]);
  const { t, gone, runs } = phoneStandalone() ? { t: null, gone: true, runs: [] } : autoFor(id);
  const run = runs[0] ?? null, nodes = t ? autoNodes(t) : [], states = t ? autoStates(nodes, run) : {};
  const act = (go: () => Promise<unknown>) => { setBusy(true); setErr(""); go().catch((e) => setErr(String(e instanceof Error ? e.message : e))).finally(() => setBusy(false)); };
  const save = (n: AutoNode) => act(async () => { await api.upsertTrigger({ ...inputOf(t!), ...withNodeText(t!, n, draft, zone) }); setEdit(null); readAutos([id]); });
  const sub = t ? `${t.enabled ? "On" : "Off"} · ${money(t.spentTodayUsd)} today${t.dailyCapUsd != null ? ` of ${money(t.dailyCapUsd)}` : ""} · ${t.maxPerHour} runs an hour at most` : gone ? (phoneStandalone() ? "On your computer" : "This automation was deleted") : read ? "Can't open this automation here" : "Reading the automation";
  return (
    <Sheet title={t?.name || "Automation"} sub={sub} onClose={onClose}>
      {t && <>
        <div className="mz-sheet-actions">
          <button type="button" aria-pressed={t.enabled} disabled={busy} onClick={() => act(() => api.setTriggerEnabled(t.id, !t.enabled).then(() => readAutos([id])))}>{t.enabled ? "On: pause it" : "Off: turn it on"}</button>
          <button type="button" disabled={busy} onClick={() => act(() => api.fireTrigger(t.id).then(() => readAutos([id])))}>Run now</button>
        </div>
        {run && <p className="mz-sheet-empty">Last run: {RUN_WORD[run.status] ?? run.status}</p>}
        {err && <p role="alert" className="mz-sheet-empty">{err}</p>}
        {nodes.map((n) => {
          const s = states[n.key]!, zn = n.zoneId ? zones.find((z) => z.id === n.zoneId)?.name ?? "A deleted zone" : "", editable = n.kind === "run" || n.kind === "ok";
          return (
            <div key={n.key} className="mz-sheet-card mz-sheet-step" data-state={s.state}>
              <b>{n.title}{zn ? ` · ${zn}` : ""}</b>
              {edit === n.key ? <>
                {n.kind === "run" && <select aria-label="Zone" value={zone} onChange={(e) => setZone(e.target.value)}>{!zones.some((z) => z.id === zone) && <option value={zone}>{zone ? "A deleted zone" : "No zone chosen"}</option>}{zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}</select>}
                <textarea aria-label={n.kind === "run" ? "Prompt" : "What it asks"} value={draft} onChange={(e) => setDraft(e.target.value)} rows={5} autoFocus />
                <div className="mz-sheet-actions"><button type="button" disabled={busy} onClick={() => save(n)}>Save</button><button type="button" onClick={() => setEdit(null)}>Cancel</button></div>
              </> : <>
                {n.body && <p>{n.body}</p>}
                {s.word && <i>{s.word}</i>}
                <div className="mz-sheet-actions">
                  {s.chat && <button type="button" onClick={() => onOpen(s.chat!)}>Open chat</button>}
                  {editable && <button type="button" onClick={() => { setEdit(n.key); setDraft(n.body); setZone(n.zoneId ?? ""); }}>Edit</button>}
                  {run && s.state === "failed" && run.status === "failed" && <button type="button" disabled={busy} onClick={() => act(() => api.retryTriggerRun(run.id).then(() => readAutos([id])))}>Retry</button>}
                  {run && s.state === "waiting" && run.status === "waiting" && n.kind === "ok" && <>
                    <button type="button" disabled={busy} onClick={() => act(() => api.answerTriggerApproval(run.id, true).then(() => readAutos([id])))}>Tick</button>
                    <button type="button" disabled={busy} onClick={() => act(() => api.answerTriggerApproval(run.id, false).then(() => readAutos([id])))}>Turn down</button>
                  </>}
                </div>
              </>}
            </div>
          );
        })}
      </>}
    </Sheet>
  );
}
