import { ShieldAlert, X } from "lucide-react";
import type { Review } from "@/lib/types";
import { useApp } from "@/store/app";
import { CHROME_QUIET } from "@/lib/chrome";
import { reportError } from "@/lib/reportError";

const RANK = { high: 0, medium: 1, low: 2 } as const;
const SHOWN = 4;

/**
 * The reviewer's flag under a response (0.24). Shown only when it found
 * something and nobody dismissed it; a clean review leaves no trace. Fix never
 * sends anything: it puts the prompt the reviewer would send in this chat's
 * composer, for the user to read, edit and send.
 */
export function ReviewCard({ chatId, messageIds }: { chatId: string; messageIds: string[] }) {
  const review = useApp((s) =>
    s.reviewsByChat[chatId]?.find((r: Review) => r.status === "issues" && !r.dismissed && !!r.messageId && messageIds.includes(r.messageId)),
  );
  const dismiss = useApp((s) => s.dismissReview);
  const setComposerDraft = useApp((s) => s.setComposerDraft);
  const setActiveChat = useApp((s) => s.setActiveChat);
  if (!review) return null;
  const findings = review.findings.filter((f) => f.severity !== "low").sort((a, b) => RANK[a.severity] - RANK[b.severity]);
  const more = findings.length - SHOWN;
  return (
    <div
      data-testid="review-card"
      className="mt-2 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 text-xs"
    >
      <div className="flex items-center gap-1.5">
        <ShieldAlert size={13} className="shrink-0 text-amber-600 dark:text-amber-400" aria-hidden />
        <span className="font-medium">
          The reviewer found {findings.length === 1 ? "a problem" : `${findings.length} problems`}
        </span>
        <button
          onClick={() => void dismiss(review).catch(reportError("Couldn't dismiss the review"))}
          className={`ml-auto rounded p-0.5 ${CHROME_QUIET}`}
          aria-label="Dismiss the review"
          title="Dismiss"
        >
          <X size={13} />
        </button>
      </div>
      <ul className="mt-1.5 space-y-1">
        {findings.slice(0, SHOWN).map((f, i) => (
          <li key={i} className="flex gap-1.5">
            <span className={`shrink-0 font-medium uppercase ${f.severity === "high" ? "text-red-600 dark:text-red-400" : "text-[var(--color-text-muted)]"}`}>
              {f.severity}
            </span>
            <span className="min-w-0">
              {f.file && (
                <span className="font-mono text-[var(--color-text-muted)]">
                  {f.file}
                  {f.line ? `:${f.line}` : ""}{" "}
                </span>
              )}
              {f.text}
            </span>
          </li>
        ))}
        {more > 0 && <li className="text-[var(--color-text-muted)]">and {more} more</li>}
      </ul>
      <div className="mt-2 flex items-center gap-2">
        <button
          data-testid="review-fix"
          onClick={() => review.fixPrompt && setComposerDraft(review.fixPrompt, "replace", chatId)}
          title="Put the prompt the reviewer would send in the composer, to read and send yourself"
          className="rounded border border-[var(--color-border)] px-2 py-0.5 hover:bg-[var(--color-panel-hover)]"
        >
          Fix
        </button>
        {review.subchatId && (
          <button
            onClick={() => void setActiveChat(review.subchatId, "tab")}
            className={`rounded px-2 py-0.5 ${CHROME_QUIET}`}
          >
            Open the review
          </button>
        )}
      </div>
    </div>
  );
}
