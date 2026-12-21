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

import { useCallback, useEffect, useState } from "react";
import { Check, ChevronDown, ChevronUp, ShieldQuestion, X } from "lucide-react";
import { PRIMARY_ACTION } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import type { PendingApproval } from "@/lib/types";
import { adoptQueuedApprovals } from "@/lib/chatMaps";
import { queueForBar, reachableApprovals } from "@/lib/approvalHere";
import { formatRemaining, recordDeadlines } from "@/lib/approvalClock";
import { usePoll } from "@/lib/usePoll";
import { humanizeTool, parseMcpName } from "@/lib/useToolName";

/** "enter_plan_mode" reads as "Enter plan mode"; an MCP tool by its own name. */
/** Tools that act in the user's name (Rust `tools::ALWAYS_ASK`). */
const OUTWARD = ["gmail_create_draft", "github_comment", "github_add_label"];

const toolName = (t: string) => humanizeTool(parseMcpName(t)?.tool ?? t);

/** How often the queue is re-read when something is waiting.
 *
 *  Polled rather than driven purely by events because an approval that expires
 *  emits nothing — the engine simply stops waiting — and a row that sits at
 *  "0s left" forever is worse than no row. */
const POLL_MS = 2000;
/** While a turn runs with nothing waiting, its event says when something does: this only covers one that was missed. */
const BACKSTOP_MS = 15_000;

export function ApprovalQueue() {
  const [all, setQueue] = useState<PendingApproval[]>([]);
  // The approvals whose own card in a chat is on the page and not covered: that card answers them, so the bar does not repeat them.
  const [here, setHere] = useState("");
  const queue = queueForBar(all, new Set(here.split("\n")));
  const [expanded, setExpanded] = useState(false);
  const [answering, setAnswering] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const q = await api.pendingApprovals();
      setQueue(q);
      recordDeadlines(q);
      // A call asked before this window loaded: its chat gets the card too (and loses it with the queue).
      const adopted = adoptQueuedApprovals(useApp.getState().pendingApprovalByChat, q);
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
  const where = (item: PendingApproval) =>
    item.chatId === activeChatId ? "" : ` in “${chats.find((c) => c.id === item.chatId)?.title ?? "another chat"}”`;

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Checked against the page itself (hidden tab, covered or collapsed pane, a full-screen view): the layout can change with no event of ours.
  useEffect(() => {
    if (all.length === 0) return setHere("");
    const look = () => setHere([...reachableApprovals()].sort().join("\n"));
    look();
    const t = window.setInterval(look, 400);
    window.addEventListener("resize", look);
    return () => { window.clearInterval(t); window.removeEventListener("resize", look); };
  }, [all]);

  // An answer given in a chat shows here at once, rather than at the next poll (else the bar flashes the stale row once the chat's card is gone).
  const asked = useApp((s) => Object.entries(s.pendingApprovalByChat).map(([c, l]) => `${c}:${l?.length ?? 0}`).join());
  useEffect(() => { void refresh(); }, [asked, refresh]);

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

  if (queue.length === 0) return null;

  async function answer(item: PendingApproval, approved: boolean) {
    setAnswering(item.key);
    // Dropped from the list immediately: the answer is final and a row that
    // lingers invites a second tap on a decision already made.
    setQueue((q) => q.filter((i) => i.key !== item.key));
    try {
      await api.respondToolApproval(item.chatId, item.zoneId, approved);
    } catch {
      await refresh();
    } finally {
      setAnswering(null);
    }
  }

  const first = queue[0];

  return (
    <div className="border-b border-[var(--color-accent)]/30 bg-[var(--color-accent)]/10">
      <div className="flex items-center gap-3 px-4 py-3 coarse:py-3.5">
        <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--color-accent)]/15 text-[var(--color-accent)]"><ShieldQuestion size={18} /></span>
        <div className="min-w-0 flex-1 leading-snug">
          <div className="text-[15px] font-semibold">
            {queue.length === 1 ? <>“{toolName(first.tool)}” is waiting for you{where(first)}</> : <>{queue.length} tool calls are waiting for you</>}
          </div>
          {first.expiresInSecs !== null && (
            <div className="mt-0.5 whitespace-nowrap text-[13px] text-[var(--color-text-muted)]">{formatRemaining(first.expiresInSecs)}</div>
          )}
        </div>
        {queue.length > 1 ? (
          <button
            onClick={() => setExpanded((v) => !v)}
            className="shrink-0 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 coarse:flex coarse:size-11 coarse:items-center coarse:justify-center"
            aria-label={expanded ? "Collapse" : "Expand"}
          >
            {expanded ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
          </button>
        ) : (
          <Answer item={first} busy={answering === first.key} onAnswer={answer} />
        )}
      </div>

      {queue.length === 1 && reason(first) && (
        <div data-testid="approval-reason" className="-mt-1 pb-3 pl-16 pr-4 text-[13px] [overflow-wrap:anywhere] narrow:pl-4">{reason(first)}</div>
      )}

      {expanded && (
        <div className="flex flex-col gap-2 px-4 pb-4 coarse:gap-2.5">
          {queue.map((item) => (
            <div
              key={item.key}
              className="flex flex-wrap items-center gap-x-3 gap-y-2.5 rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] px-3.5 py-3 coarse:px-4"
            >
              <div className="min-w-[14rem] flex-1">
                <div className="truncate text-[13px] font-semibold">{toolName(item.tool)}{where(item)}</div>
                {/* The command on its own line, in a box; the countdown below it never truncates. */}
                {reason(item)
                  ? <div data-testid="approval-reason" className="mt-0.5 text-[13px] [overflow-wrap:anywhere]">{reason(item)}</div>
                  : <div className="mt-1 truncate rounded-md bg-[var(--color-bg)] px-2 py-1 font-mono text-xs">{summarize(item)}</div>}
                <div className="mt-1 whitespace-nowrap text-xs text-[var(--color-text-muted)]">{formatRemaining(item.expiresInSecs)}</div>
              </div>
              <Answer item={item} busy={answering === item.key} onAnswer={answer} />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Answer({
  item,
  busy,
  onAnswer,
}: {
  item: PendingApproval;
  busy: boolean;
  onAnswer: (item: PendingApproval, approved: boolean) => void;
}) {
  // A draft, comment or label is approved where its whole text is shown: the chat's card.
  const outward = OUTWARD.includes(item.tool);
  return (
    <div className="flex shrink-0 gap-2">
      <button
        onClick={() => onAnswer(item, false)}
        disabled={busy}
        // Deny is first and plain; approve is the coloured one but not the
        // bigger one. The dangerous tap should not be the easy tap.
        className="flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 text-[13px] font-medium disabled:opacity-50 coarse:min-h-11 coarse:px-4"
        aria-label={`Deny ${item.tool}`}
      >
        <X size={14} />Deny
      </button>
      {outward ? (
        <button
          onClick={() => void useApp.getState().setActiveChat(item.chatId)}
          className={`rounded-lg px-3.5 py-2 text-[13px] font-medium ${PRIMARY_ACTION} coarse:px-4`}
        >
          Read it
        </button>
      ) : (
        <button
          onClick={() => onAnswer(item, true)}
          disabled={busy}
          className={`flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[13px] font-medium coarse:px-4 ${PRIMARY_ACTION}`}
          aria-label={`Approve ${item.tool}`}
        >
          <Check size={14} />Approve
        </button>
      )}
    </div>
  );
}

/** The sentence a call is asked about with (a place with saved keys, a form about to be sent): shown whole, since this bar can approve it. */
function reason(item: PendingApproval): string | null {
  try {
    const said = JSON.parse(item.arguments)?.submits;
    return typeof said === "string" ? said : null;
  } catch {
    return null;
  }
}

/** One line about what the call would do — the file it touches, or the command
 *  it would run. Best-effort: the arguments are the model's JSON and a preview
 *  that cannot be built must not stop the call being answerable. */
function summarize(item: PendingApproval): string {
  if (item.diff?.path) return item.diff.path;
  try {
    const args = JSON.parse(item.arguments);
    const first = args?.command ?? args?.path ?? args?.url ?? args?.query;
    if (typeof first === "string") return first.slice(0, 80);
  } catch {}
  return "no preview";
}
