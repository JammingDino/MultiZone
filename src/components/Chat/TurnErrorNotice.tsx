import { useState } from "react";
import { AlertCircle, AlertTriangle, ChevronDown, ChevronRight, Hourglass, PauseCircle, Play, RotateCw, Settings as SettingsIcon, X } from "lucide-react";
import { useApp } from "@/store/app";
import { CHROME_QUIET } from "@/lib/chrome";
import { friendlyError } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { laneZone } from "@/lib/grouping";
import type { InterruptedRun } from "@/lib/types";

/** A provider error nothing recognised: say what failed rather than "something". */
const TURN_FAILED = {
  headline: "The response failed",
  hint: "The provider returned an error instead of a reply.",
  action: "retry" as const,
};

/**
 * What went wrong with the last turn (1.0).
 *
 * A failed provider call — bad key, no credit, rate limit, model that doesn't
 * exist, host unreachable — never produces an assistant message, so before this
 * the turn rendered as nothing at all: you sent a message and the app just sat
 * there. The backend has always reported these; they were being dropped on the
 * floor by the store. Now each one lands here.
 *
 * Provider errors are long and JSON-ish, so the headline is a short plain-English
 * reading of it and the raw text is one click away. The offered action follows
 * the cause: a key or model problem is fixed in Settings, a network blip is
 * usually fixed by trying again.
 */
export function TurnErrorNotice({ chatId }: { chatId: string }) {
  const errors = useApp((s) => s.errorsByChat[chatId]);
  const zones = useApp((s) => s.zones);
  const dismiss = useApp((s) => s.dismissChatErrors);
  const openSettings = useApp((s) => s.openSettings);
  const interrupted = useApp((s) => s.interruptedByChat[chatId]);
  const limit = useApp((s) => s.limitResumeByChat[chatId]);

  if ((!errors || errors.length === 0) && !interrupted && !limit) return null;

  return (
    <div className="flex flex-col gap-2">
      {(errors ?? []).map((e, i) =>
        e.kind === "runaway" ? (
          <RunawayCard
            key={i}
            message={e.message}
            zoneName={e.zoneId ? zones.find((z) => z.id === laneZone(e.zoneId!))?.name ?? "A zone" : null}
            onDismiss={() => dismiss(chatId)}
          />
        ) : (
          <ErrorCard
            key={i}
            message={e.message}
            zoneName={e.zoneId ? zones.find((z) => z.id === laneZone(e.zoneId!))?.name ?? "A zone" : null}
            onDismiss={() => dismiss(chatId)}
            onOpenSettings={openSettings}
          />
        ),
      )}
      {interrupted && <InterruptedCard chatId={chatId} reason={interrupted.reason} error={interrupted.error} />}
      {limit && <LimitResumeCard chatId={chatId} at={limit.resetsAt + 60_000} attempts={limit.attempts} />}
    </div>
  );
}

/** "9:01 pm" today, "Thu 9:01 pm" any other day. */
function whenLocal(ms: number): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? time : `${d.toLocaleDateString([], { weekday: "short" })} ${time}`;
}

/**
 * A turn refused at the plan's usage limit (0.23.0). At the reset the app
 * sends a continue message, so the model carries on from what is above.
 */
function LimitResumeCard({ chatId, at, attempts }: { chatId: string; at: number; attempts: number }) {
  const runNow = useApp((s) => s.runLimitResumeNow);
  const cancel = useApp((s) => s.cancelLimitResume);
  const [busy, setBusy] = useState(false);
  const act = (f: (id: string) => Promise<void>) => () => {
    setBusy(true);
    void f(chatId).catch(reportError("Couldn't change the usage-limit wait")).finally(() => setBusy(false));
  };
  const button =
    "flex items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 coarse:min-h-10 coarse:px-3 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";
  return (
    <div className="rounded-lg border border-amber-400/40 bg-amber-400/5 p-3" data-testid="limit-resume">
      <div className="flex items-start gap-2.5">
        <Hourglass size={16} className="mt-px shrink-0 text-amber-400" />
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-amber-400">Usage limit reached — continues at {whenLocal(at)}</div>
          <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">
            At the reset MultiZone sends a continue message, so the model carries on from what is above
            {attempts > 0 ? ` (still limited after ${attempts} ${attempts === 1 ? "try" : "tries"}; ${3 - attempts} left)` : ""}.
          </div>
          <div className="mt-2 flex gap-2">
            <button disabled={busy} onClick={act(runNow)} className={button}>
              <Play size={12} />
              Run now
            </button>
            <button disabled={busy} onClick={act(cancel)} className={button}>
              <X size={12} />
              Cancel
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/**
 * A run the app did not finish (0.22.0): MultiZone closed while it ran, or
 * the provider stopped answering. Every step that completed is in the
 * transcript above; Resume carries on from there.
 */
function InterruptedCard({ chatId, reason, error }: { chatId: string; reason: InterruptedRun["reason"]; error: string | null }) {
  const resume = useApp((s) => s.resumeRun);
  const dismiss = useApp((s) => s.dismissInterrupted);
  const [busy, setBusy] = useState(false);
  return (
    <div className="rounded-lg border border-amber-400/40 bg-amber-400/5 p-3" data-testid="interrupted-run">
      <div className="flex items-start gap-2.5">
        <PauseCircle size={16} className="mt-px shrink-0 text-amber-400" />
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-amber-400">
            {reason === "stopped"
              ? "You stopped this run"
              : reason === "outage" ? "The run stopped when the provider went away" : "This run was interrupted when MultiZone closed"}
          </div>
          <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">
            {reason === "stopped"
              ? "Continue picks it up from what is above, including what a stopped command had printed."
              : `Every step that finished is above. Resume carries on from the last one${reason === "outage" && error ? ` (${friendlyError(error, TURN_FAILED).headline.toLowerCase()})` : ""}.`}
          </div>
          <div className="mt-2">
            <button
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void resume(chatId).finally(() => setBusy(false));
              }}
              className="flex items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 coarse:min-h-10 coarse:px-3 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
            >
              <Play size={12} />
              {reason === "stopped" ? "Continue" : "Resume"}
            </button>
          </div>
        </div>
        <button onClick={() => dismiss(chatId)} aria-label="Dismiss" className={`shrink-0 rounded p-1 ${CHROME_QUIET}`}>
          <X size={13} />
        </button>
      </div>
    </div>
  );
}

/**
 * A run loop detection stopped (0.14.1).
 *
 * Amber rather than red, and no action offered: nothing failed, and the two
 * things an error card suggests — open settings, send it again — are both wrong
 * here. The model is still writing its account of what happened, which arrives
 * as the next message, so this card says what was noticed and gets out of the
 * way.
 */
function RunawayCard({
  message, zoneName, onDismiss,
}: {
  message: string;
  zoneName: string | null;
  onDismiss: () => void;
}) {
  return (
    <div className="rounded-lg border border-amber-400/40 bg-amber-400/5 p-3">
      <div className="flex items-start gap-2.5">
        <AlertTriangle size={16} className="mt-px shrink-0 text-amber-400" />
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-amber-400">
            {zoneName ? `${zoneName} was going in circles` : "This run was going in circles"}
          </div>
          <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{message}.</div>
          <div className="mt-1 text-xs text-[var(--color-text-muted)]">
            Tools were withdrawn for the rest of the turn — the reply below is what it made of it.
          </div>
        </div>
        <button
          onClick={onDismiss}
          aria-label="Dismiss"
          className={`shrink-0 rounded p-1 ${CHROME_QUIET}`}
        >
          <X size={13} />
        </button>
      </div>
    </div>
  );
}

function ErrorCard({
  message, zoneName, onDismiss, onOpenSettings,
}: {
  message: string;
  zoneName: string | null;
  onDismiss: () => void;
  onOpenSettings: () => void;
}) {
  const [showRaw, setShowRaw] = useState(false);
  const { headline, hint, action } = friendlyError(message, TURN_FAILED);

  return (
    <div className="rounded-lg border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/5 p-3">
      <div className="flex items-start gap-2.5">
        <AlertCircle size={16} className="mt-px shrink-0 text-[var(--color-danger)]" />
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-[var(--color-danger)]">
            {zoneName ? `${zoneName}: ${headline.charAt(0).toLowerCase()}${headline.slice(1)}` : headline}
          </div>
          <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{hint}</div>

          <div className="mt-2 flex flex-wrap items-center gap-3">
            {action === "settings" && (
              <button
                onClick={onOpenSettings}
                className="flex items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 coarse:min-h-10 coarse:px-3 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                <SettingsIcon size={12} />
                Open settings
              </button>
            )}
            {action === "retry" && (
              <span className="flex items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
                <RotateCw size={12} />
                Send the message again to retry
              </span>
            )}
            <button
              onClick={() => setShowRaw((v) => !v)}
              className="flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
            >
              {showRaw ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
              {showRaw ? "Hide details" : "Show details"}
            </button>
          </div>

          {showRaw && (
            <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--color-bg)] p-2 text-[11px] text-[var(--color-text-muted)]">
              {message}
            </pre>
          )}
        </div>
        <button
          onClick={onDismiss}
          aria-label="Dismiss"
          className={`shrink-0 rounded p-1 ${CHROME_QUIET}`}
        >
          <X size={13} />
        </button>
      </div>
    </div>
  );
}
