/**
 * Everything waiting on a human, wherever you are (0.17.2).
 *
 * The desktop shows an approval inside the chat that raised it, which works
 * because you are looking at that chat. From a phone you are not: a sub-agent
 * three chats over asks to run something, and the run stalls for five minutes
 * at a prompt nobody can see, then denies itself. That reads like a bug and is
 * really an absence — there was no way to find out something was waiting.
 *
 * So: one bar, above everything, listing the queue with a countdown. Answering
 * goes through the same route the desktop's own dialog uses.
 *
 * The countdown is the part that must not be dropped. "Denied because nobody
 * answered in time" is a real outcome, and without a visible clock it is
 * indistinguishable from the model having decided not to.
 */

import { focusBack } from "@/lib/keyboard";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronDown, ChevronUp, ShieldQuestion, X } from "lucide-react";
import { PRIMARY_ACTION } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { goneIsDone } from "@/lib/goneIsDone";
import { reportError } from "@/lib/reportError";
import { useApp } from "@/store/app";
import type { PendingApproval } from "@/lib/types";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import { adoptQueuedApprovals } from "@/lib/chatMaps";
import { ToolChanged } from "@/components/Chat/ToolChanged";
import { askedOf, askTitle, OUTWARD, wantsTo } from "@/components/Message/visuals/families";
import { PlainWords } from "@/components/Message/visuals/PlainWords";
import { ScrollBox, WholeText } from "@/components/Message/visuals/WholeText";
import { approvalsHere, dueNow, queueForBar, setChatsInBar } from "@/lib/approvalHere";
import { formatRemaining, recordDeadlines, useJustShown } from "@/lib/approvalClock";
import { usePoll } from "@/lib/usePoll";
import { connection, onConnectionChange } from "@/lib/remote/transport";

import { isolated } from "@/lib/scripts";
/** How often the queue is re-read when something is waiting.
 *
 *  Polled rather than driven purely by events because an approval that expires
 *  emits nothing — the engine simply stops waiting — and a row that sits at
 *  "0s left" forever is worse than no row. */
const POLL_MS = 2000;
/** While a turn runs with nothing waiting, its event says when something does: this only covers one that was missed. */
const BACKSTOP_MS = 15_000;

/** A question is out of sight this long before the bar has it. One's card is drawn a frame or two after the queue is read, and
 *  goes that much before the queue does: the bar came for as long, and pushed the whole app down and up again. */
const MOMENT_MS = 200;

export function ApprovalQueue() {
  const [all, setQueue] = useState<PendingApproval[]>([]);
  // The approvals whose own card in a chat is on the page and not covered: that card answers them, so the bar does not repeat them.
  const [here, setHere] = useState("");
  const waiting = queueForBar(all, new Set(here.split("\n"))), keys = waiting.map((i) => i.key).join("\n");
  const [due, setDue] = useState<string[]>([]);
  const now = useRef(keys);
  now.current = keys;
  // What was waiting a moment ago. Never cancelled: with agents asking in quick turns, a wait that began again at each change never ended.
  useEffect(() => { setTimeout(() => setDue((shown) => dueNow(keys.split("\n"), shown, now.current.split("\n"))), MOMENT_MS); }, [keys]);
  const queue = waiting.filter((i) => due.includes(i.key));
  const [expanded, setExpanded] = useState(false);
  const [answering, setAnswering] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const before = useApp.getState().pendingApprovalByChat;
      const q = await api.pendingApprovals();
      setQueue(q);
      recordDeadlines(q);
      // A call asked before this window loaded: its chat gets the card too (and loses it with the queue).
      const adopted = adoptQueuedApprovals(useApp.getState().pendingApprovalByChat, q, before);
      if (adopted) useApp.setState({ pendingApprovalByChat: adopted });
    } catch {
      // A desktop that cannot be reached is the connection banner's story to
      // tell, not this component's.
    }
  }, []);

  // A new approval is announced by its stream event below; the poll is only for
  // expiry and for answers given elsewhere, so it runs while there is something to expire.
  const anyLive = useApp((s) => Object.keys(s.streamingByChat).length > 0);
  // Over another chat, the bar says whose question it is.
  const activeChatId = useApp((s) => s.activeChatId);
  const chats = useApp((s) => s.chats);
  const servers = useApp((s) => s.mcpServers);
  const unlocked = useChatLocks((s) => s.unlocked);
  const shut = (item: PendingApproval) => isLockedNow(chats, item.chatId, unlocked);
  const where = (item: PendingApproval) =>
    item.chatId === activeChatId ? "" : ` in “${isolated(chats.find((c) => c.id === item.chatId)?.title ?? "another chat")}”`;

  const glimpsed = useRef(new Set<string>());
  const look = useCallback(() => setHere([...approvalsHere(glimpsed.current)].sort().join("\n")), []);
  // Checked against the page itself (hidden tab, covered or collapsed pane, a full-screen view): the layout can change with no event of ours.
  // Before the paint, so the bar doesn't flash over a card that is in sight.
  useLayoutEffect(() => {
    if (all.length === 0) { glimpsed.current.clear(); return setHere(""); }
    look();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, [all, look]);
  usePoll(look, 400, all.length > 0);

  // An answer given in a chat shows here at once, rather than at the next poll (else the bar flashes the stale row once the chat's card is gone).
  const asked = useApp((s) => Object.entries(s.pendingApprovalByChat).flatMap(([c, l]) => (l?.length ? `${c}:${l.map((a) => a.requestedAt)}` : [])).join());
  useEffect(() => { void refresh(); }, [asked, refresh]);
  // One asked while the link was down had its event then.
  useEffect(() => {
    let was = connection(); // told of at once as well, though the read above has just asked
    return onConnectionChange((state) => { if (state === "live" && was !== "live") void refresh(); was = state; });
  }, [refresh]);

  usePoll(refresh, all.length ? POLL_MS : BACKSTOP_MS, anyLive || all.length > 0);

  // The stream is what makes the first appearance immediate rather than up to
  // two seconds late — the poll is the backstop for expiry, not the mechanism.
  useEffect(() => {
    const un = api.onStream((env) => {
      if (env.event?.type === "tool_approval_required") void refresh();
    });
    return () => {
      void un.then((f) => f());
    };
  }, [refresh]);

  const inBar = queue.map((i) => i.chatId).join("\n");
  useEffect(() => { setChatsInBar(inBar ? inBar.split("\n") : []); }, [inBar]);
  useEffect(() => () => setChatsInBar([]), []);

  if (queue.length === 0) return null;

  async function answer(item: PendingApproval, approved: boolean) {
    setAnswering(item.key);
    // Dropped from the list immediately: the answer is final and a row that
    // lingers invites a second tap on a decision already made.
    setQueue((q) => q.filter((i) => i.key !== item.key));
    focusBack('[data-approval-queue] button:not([aria-label^="Approve"]), textarea[data-composer]'); // the pressed button goes with its row; never onto the next one's Approve
    try {
      await goneIsDone(api.respondToolApproval(item.chatId, item.zoneId, approved, undefined, item.requestedAt));
    } catch (e) {
      reportError("Couldn't answer that")(e);
      setQueue((q) => (q.some((i) => i.key === item.key) ? q : [item, ...q])); // still waiting, as far as we know
    } finally {
      setAnswering(null);
      void refresh(); // the same chat may already ask the next thing
    }
  }

  const first = queue[0];
  const open = expanded && queue.length > 1; // one left: the bar itself has all of it

  return (
    // Opened on a phone it is the whole page (TopBars, App.tsx): the strip of chat left under it had half a composer in it.
    <div data-approval-queue={open ? "open" : ""} role="region" aria-label="Waiting for your approval" className="border-b border-[var(--color-accent)]/30 bg-[var(--color-accent)]/10 narrow:data-[approval-queue=open]:min-h-full">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3 coarse:py-3.5">
        <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--color-accent)]/15 text-[var(--color-accent)]"><ShieldQuestion size={18} /></span>
        <div className="min-w-0 flex-1 leading-snug">
          <div className="text-[15px] font-semibold [overflow-wrap:anywhere]">
            {queue.length === 1 ? <>An agent{where(first)} {shut(first) ? "needs your approval" : `wants to ${wantsTo(first.tool, first.arguments, servers)}`}</> : <>{queue.length} approvals are waiting for you</>}
          </div>
          {first.expiresInSecs !== null && !open && ( // opened, each card says its own
            <div className="mt-0.5 whitespace-nowrap text-[13px] text-[var(--color-text-muted)]">{formatRemaining(first.expiresInSecs)}</div>
          )}
        </div>
        {queue.length > 1 ? (
          <button
            onClick={() => setExpanded((v) => !v)}
            className="shrink-0 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 coarse:flex coarse:size-11 coarse:items-center coarse:justify-center"
            aria-label={expanded ? "Hide the waiting approvals" : "Show the waiting approvals"}
            aria-expanded={expanded}
          >
            {expanded ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
          </button>
        ) : (
          <Answer item={first} shut={shut(first)} busy={answering === first.key} onAnswer={answer} className="narrow:order-last" />
        )}
        {queue.length === 1 && !shut(first) && <div className="basis-full pl-12 narrow:pl-0"><Asked item={first} /></div>}
      </div>

      {open && (
        <div className="flex flex-col gap-2 px-4 pb-4 coarse:gap-2.5">
          {queue.map((item) => (
            <div
              key={item.key}
              className="flex flex-wrap items-center gap-x-3 gap-y-2.5 rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] px-3.5 py-3"
            >
              <div className="min-w-[14rem] flex-1">
                <div className="text-sm font-semibold leading-snug [overflow-wrap:anywhere]">{shut(item) ? "Needs your approval" : askTitle(item.tool, item.arguments, servers)}</div>
                <div className="text-xs text-[var(--color-text-muted)]">{[`Asked${where(item) || " in this chat"}`, item.expiresInSecs !== null && formatRemaining(item.expiresInSecs)].filter(Boolean).join(" · ")}</div>
                {!shut(item) && <Asked item={item} />}
              </div>
              <Answer item={item} shut={shut(item)} busy={answering === item.key} onAnswer={answer} />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Answer({
  item,
  shut,
  busy,
  onAnswer,
  className = "",
}: {
  item: PendingApproval;
  /** Its chat is locked: what it asks is read, and answered, once that is open. */
  shut: boolean;
  busy: boolean;
  onAnswer: (item: PendingApproval, approved: boolean) => void;
  className?: string;
}) {
  // A draft, comment or label is approved where its whole text is shown: the chat's card.
  const outward = OUTWARD.includes(item.tool);
  const justShown = useJustShown(`${item.key} ${item.requestedAt}`);
  const answer = (yes: boolean) => { if (!justShown()) onAnswer(item, yes); };
  return (
    <div className={`flex shrink-0 gap-2 ${className}`}>
      {/* Approve, then Deny, as on the chat's own card: a hand that knows one place must not press the other answer here. */}
      {outward || shut ? (
        <button
          onClick={() => void useApp.getState().setActiveChat(item.chatId)}
          className={`rounded-lg px-3.5 py-2 text-[13px] font-medium ${PRIMARY_ACTION} coarse:px-4`}
        >
          {shut ? "Open the chat" : "Read it"}
        </button>
      ) : (
        <button
          onClick={() => answer(true)}
          disabled={busy}
          className={`flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[13px] font-medium coarse:px-4 ${PRIMARY_ACTION}`}
          aria-label={`Approve ${askTitle(item.tool, item.arguments, useApp.getState().mcpServers)}`}
        >
          <Check size={14} />Approve
        </button>
      )}
      {!shut && <button
        onClick={() => answer(false)}
        disabled={busy}
        className="flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 text-[13px] font-medium disabled:opacity-50 coarse:min-h-11 coarse:px-4"
        aria-label={`Deny ${askTitle(item.tool, item.arguments, useApp.getState().mcpServers)}`}
      >
        <X size={14} />Deny
      </button>}
    </div>
  );
}

/** What Approve here would run: the app's own reason for asking (a place with saved keys, a form about to be sent), then the call itself,
 *  whole, since this bar can approve it. */
function Asked({ item }: { item: PendingApproval }) {
  const zones = useApp((s) => s.zones);
  const { said, call, extra, does, sent } = askedOf(item.tool, item.arguments, zones);
  return (
    <>
      {said && <div data-testid="approval-reason" className="mt-0.5 text-[0.8125rem] [overflow-wrap:anywhere]">{said}</div>}
      <ToolChanged tool={item.tool} />
      {does && sent ? <div className="mt-1.5 text-[0.8125rem]"><PlainWords words={does} sent={sent} className="max-h-40" /></div> : <div className="mt-1.5"><WholeText testid="approval-call" text={call} className="max-h-24 text-xs" /></div>}
      {extra && <div className="mt-1 text-xs text-[var(--color-text-muted)] [overflow-wrap:anywhere]"><ScrollBox testid="approval-extra" className="max-h-9">The agent also wrote: {extra}</ScrollBox></div>}
    </>
  );
}
