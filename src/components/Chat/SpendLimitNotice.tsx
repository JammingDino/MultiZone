import { useEffect, useState } from "react";
import { CircleSlash, Settings as SettingsIcon } from "lucide-react";
import { landOn } from "@/lib/landOn";
import { openSettingAt } from "@/components/Settings/SettingsSearch";
import { useApp } from "@/store/app";
import { limitChat, tokenLimit } from "@/lib/tokenLimit";
import { formatTokens } from "@/lib/format";
import { PRIMARY_ACTION } from "@/lib/chrome";

/**
 * The session spend limit stopped this run (0.14.3).
 *
 * Deliberately not an error card and not dismissable. Every other notice in the
 * thread reports something that happened; this one is a **question**, and until
 * it is answered nothing else will run in this session — not this chat, not a
 * sub-agent, not another chat in the same tree.
 *
 * The limit is a number the user set to mean "do not spend more than this". So
 * the app does not carry on quietly with tools switched off, and it does not
 * spend one more paid request writing an apology. It stops, says how far over
 * it went, and offers the only three answers there are: a bigger number, no
 * number, or nothing.
 */
export function SpendLimitNotice({ chatId }: { chatId: string }) {
  const limit = useApp((s) => s.spendLimitByChat[chatId]);
  const raiseSpendLimit = useApp((s) => s.raiseSpendLimit);
  const [busy, setBusy] = useState(false);
  // The limit was changed somewhere else (the chat, its project, Settings): ask whether it still stops the chat.
  const own = useApp((s) => limitChat(s.chats, chatId)?.spendLimit);
  // A sub-agent's choice lands on the chat it works for.
  const forLead = useApp((s) => !!limitChat(s.chats, chatId) && limitChat(s.chats, chatId)!.id !== chatId);
  const projectId = useApp((s) => limitChat(s.chats, chatId)?.projectId);
  const project = useApp((s) => s.projects.find((p) => p.id === projectId)?.spendLimit);
  const global = useApp((s) => s.appSettings.maxSessionTokens);
  useEffect(() => {
    if (useApp.getState().spendLimitByChat[chatId]) void useApp.getState().refreshTurnState(chatId);
  }, [chatId, own, project, global]);

  if (!limit) return null;

  const { spent, cap, midTurn } = limit;
  const { from } = tokenLimit(own, project, global);
  const over = spent - cap;

  // Offers, not a text box. Both are computed from what has actually been
  // spent rather than from the old limit: a session already 26% past a 100k
  // ceiling is not helped by being offered 110k, and being asked to do the
  // arithmetic while a run sits stopped is how a limit becomes something people
  // switch off permanently.
  const nextUp = roundUp(spent * 1.5);
  const nextUpFar = roundUp(spent * 3);

  async function choose(newCap: number) {
    setBusy(true);
    try {
      await raiseSpendLimit(chatId, newCap);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="rounded-lg border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/5 p-3">
      <div className="flex items-start gap-2.5">
        <CircleSlash size={16} className="mt-px shrink-0 text-[var(--color-danger-ink)]" />
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-[var(--color-danger-ink)]">
            This chat has reached its token limit
          </div>
          <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">
            It has used <strong>{formatTokens(spent)}</strong> tokens; the
            limit is <strong>{formatTokens(cap)}</strong>
            {over > 0 && <> — {formatTokens(over)} over</>}.{" "}
            {midTurn
              ? "The answer stopped part-way; what it finished is above."
              : "Nothing ran for this message."}{" "}
            Nothing more runs in it, sub-agents included, until you choose.
          </div>
          <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
            This counts every request in the chat. Each step sends the conversation again, so it is more than the figure at the top.
          </div>
          <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
            What you choose applies to <strong>{forLead ? "the chat this one works for and all its sub-agents" : "this chat and its sub-agents only"}</strong> — every
            other chat keeps {project != null ? "its own limit, or its project's" : "the default from Settings → Runs"}.
          </div>

          <div className="mt-2 flex flex-wrap items-center gap-2">
            <button
              onClick={() => choose(nextUp)}
              disabled={busy}
              className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION} disabled:opacity-50`}
            >
              Raise to {formatTokens(nextUp)} and continue
            </button>
            <button
              onClick={() => choose(nextUpFar)}
              disabled={busy}
              className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
            >
              {formatTokens(nextUpFar)}
            </button>
            <button
              onClick={() => choose(0)}
              disabled={busy}
              title="Removes the limit for this chat"
              className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
            >
              No limit
            </button>
            {/* A chat with its own limit isn't moved by either of these. */}
            {from !== "chat" && (
              <button
                onClick={() => {
                  const s = useApp.getState();
                  if (from !== "project") return openSettingAt({ tab: "agents", heading: "Chat token limit" });
                  s.openProjectsPanel(projectId!);
                  // The limit is in a folded group, which is drawn once the panel is.
                  const show = (el: HTMLElement) => el.scrollIntoView({ block: "center" });
                  landOn("body", (root) => root.querySelector('[data-fold="approvals"]'), (el) => { (el as HTMLDetailsElement).open = true; show(el); }, show);
                }}
                className="flex items-center gap-1.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11"
              >
                <SettingsIcon size={12} />
                {from === "project" ? "Change the project's limit" : "Change the default"}
              </button>
            )}
          </div>
          <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
            If you do nothing it stays stopped, and nothing more is spent.
          </p>
        </div>
      </div>
    </div>
  );
}

/** Round to something a person would have typed: 2 significant figures. */
function roundUp(n: number): number {
  if (n <= 0) return 0;
  const mag = Math.pow(10, Math.floor(Math.log10(n)) - 1);
  return Math.ceil(n / mag) * mag;
}
