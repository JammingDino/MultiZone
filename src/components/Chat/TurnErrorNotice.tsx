import { useEffect, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { AlertCircle, AlertTriangle, Hourglass, PauseCircle, Play, RotateCw, Settings as SettingsIcon, X } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { openConnections } from "@/lib/connections";
import { HELD_TOO_LONG_MS, useApp } from "@/store/app";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { backToComposer } from "@/lib/keyboard";
import { failedAnswer, midLine } from "@/lib/errors";
import { cannotResume, goOnWords, keptSteps, turnCards } from "@/lib/errorCards";
import { reportError } from "@/lib/reportError";
import { laneZone } from "@/lib/grouping";
import type { Chat, InterruptedRun } from "@/lib/types";
import { classifyUnreachable, unreachableText } from "@/lib/unreachable";
import { activeConnection } from "@/lib/remote/connections";
import { isPhoneApp, phoneStandalone, wakeComputer } from "@/lib/remote/phone";
import { goneZoneName, useZoneById, zoneGone } from "@/lib/zoneById";
import { useShare } from "./ShareChat";

const CARD_BUTTON = "mz-tap flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 coarse:min-h-11 coarse:px-3.5 text-[0.8125rem] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

const CARD_PRIMARY = "mz-tap flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 coarse:min-h-11 coarse:px-4 text-[0.8125rem] font-medium " + PRIMARY_ACTION;

/** Icon in a soft tile, as the update prompt does. */
function Tile({ tone, children }: { tone: "danger" | "amber"; children: React.ReactNode }) {
  return <span className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-xl ${tone === "danger" ? "bg-[var(--color-danger)]/15 text-[var(--color-danger-ink)]" : "bg-amber-400/15 text-amber-400"}`}>{children}</span>;
}

/** Run `fn` when the network comes back or the app returns to the front. */
function useWhenBackOnline(fn: () => void) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    const go = () => { if (document.visibilityState !== "hidden" && navigator.onLine !== false) ref.current(); };
    window.addEventListener("online", go);
    document.addEventListener("visibilitychange", go);
    return () => { window.removeEventListener("online", go); document.removeEventListener("visibilitychange", go); };
  }, []);
}

/**
 * The model could not be reached (a phone out of Tailscale range, a Mac that
 * slept). The user's message is already in the chat, so Retry resumes the run
 * rather than sending it again, and so does the automatic retry.
 */
function ModelDownCard({ chatId, message, lane, kept, onDismiss }: { chatId: string; message: string; lane?: string; kept: boolean; onDismiss: () => void }) {
  const resume = useApp((s) => s.resumeRun);
  const retryAnswer = useApp((s) => s.retryAnswer);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const u = classifyUnreachable(message)!;
  const { headline, hint } = unreachableText(u);
  const retry = () => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    void (lane ? retryAnswer(chatId, lane) : resume(chatId)).finally(() => { busyRef.current = false; setBusy(false); });
  };
  useWhenBackOnline(retry);
  return (
    <div className="rounded-xl border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/5 p-3.5" data-testid="model-unreachable">
      <div className="flex items-start gap-3">
        <Tile tone="danger"><AlertCircle size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">{headline}</div>
          <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{kept ? hint.replace(/\bRetry\b/, "Resume") : hint}</div>
          <div className="mt-3">
            <button disabled={busy} onClick={retry} className={CARD_PRIMARY}><RotateCw size={12} />{busy ? (u.cutOff ? "Continuing…" : kept ? "Resuming…" : "Retrying…") : u.cutOff ? "Continue" : kept ? "Resume" : "Retry"}</button>
          </div>
        </div>
        <button onClick={onDismiss} aria-label="Dismiss" className={`shrink-0 rounded p-1 coarse:p-3 ${CHROME_QUIET}`}><X size={13} /></button>
      </div>
    </div>
  );
}

/** A message the phone could not hand to its computer, waiting for the connection (the store sends it, `heldSender`). */
function UnsentCard({ chatId }: { chatId: string }) {
  const unsent = useApp((s) => s.unsentByChat[chatId]);
  const flush = useApp((s) => s.flushUnsent);
  const drop = useApp((s) => s.dropUnsent);
  const setDraft = useApp((s) => s.setComposerDraft);
  const [woke, setWoke] = useState<"idle" | "sent" | "failed">("idle");
  const { sending, why } = useApp((s) => s.unsentNow[chatId]) ?? { sending: false, why: "" };
  const send = () => void flush(chatId).catch(() => {}); // `why` says it
  if (!unsent) return null;
  const text = unsent.map((m) => m.text).filter((t) => t !== "(attachment)").join("\n");
  const old = Date.now() - unsent[0].at > HELD_TOO_LONG_MS;
  const mac = isPhoneApp() ? activeConnection()?.mac : undefined;
  const { hint } = unreachableText({ kind: "computer", host: null, tailscale: false });
  return (
    <div className="rounded-xl border border-amber-400/40 bg-amber-400/5 p-3.5" data-testid="unsent-message">
      <div className="flex items-start gap-3">
        <Tile tone="amber"><Hourglass size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">{sending ? "Sending…" : old ? "Not sent" : "Will send when connected"}</div>
          <div className="mt-2 line-clamp-3 whitespace-pre-wrap break-words rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] px-3 py-2 text-[0.8125rem] leading-snug">{text || "(attachment)"}</div>
          {!sending && <div className="mt-2 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{why || (old ? `Written ${new Date(unsent[0].at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}. It waits for you to send it.` : hint)}</div>}
          {unsent.some((m) => m.filesGone) && <div className="mt-1 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">It is sent with its files. They couldn't be kept for editing, so Edit instead brings back only the words: attach them again.</div>}
          <div className="mt-3 flex flex-wrap gap-2">
            <button onClick={send} disabled={sending} className={CARD_PRIMARY}><RotateCw size={12} className={sending ? "animate-spin" : ""} />{sending ? "Sending…" : "Send now"}</button>
            {mac && (
              <button
                onClick={() => wakeComputer(mac).then(() => setWoke("sent"), () => setWoke("failed"))}
                className={CARD_BUTTON}
                title="Same network only; needs Wake-on-LAN"
              >
                {woke === "sent" ? "Wake sent" : woke === "failed" ? "Wake failed" : "Wake computer"}
              </button>
            )}
            <button
              onClick={() => { drop(chatId); setDraft(text, "append", chatId, unsent.flatMap((m) => m.attachments ?? [])); }}
              disabled={sending}
              className={CARD_BUTTON}
            >
              <X size={12} />Edit instead
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** A provider error nothing recognised: say what failed rather than "something". */
export const TURN_FAILED = {
  headline: "No answer came back",
  hint: "The provider sent an error instead. Try again; if it happens again, try another model.",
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
  const zoneOf = useZoneById();
  const gone = useApp(useShallow((s) => (errors ?? []).flatMap((e) => (e.zoneId && zoneGone(s, laneZone(e.zoneId)) ? [e.zoneId] : []))));
  const nameOf = (lane?: string) => (lane ? zoneOf(laneZone(lane))?.name ?? (gone.includes(lane) ? goneZoneName() : "A zone") : null);
  const interrupted = useApp((s) => s.interruptedByChat[chatId]);
  const limit = useApp((s) => s.limitResumeByChat[chatId]);
  const unsent = useApp((s) => s.unsentByChat[chatId]);
  const messages = useApp((s) => s.messagesByChat[chatId]) ?? [];
  const waiting = useApp(useShallow((s) => Object.keys(s.limitResumeByChat).filter((id) => helps(s.chats, id, chatId))));

  if ((!errors || errors.length === 0) && !interrupted && !limit && !unsent && !waiting.length) return null;
  const cards = turnCards(errors ?? [], interrupted, !!limit);
  // Both, or the stored outage draws the card again as soon as the live one is gone. A run you stopped has a card, and a ✕, of its own.
  const dismiss = () => { useApp.getState().dismissChatErrors(chatId); if (cards.outage) useApp.getState().dismissInterrupted(chatId); };

  return (
    // Its buttons take the card away: someone moving by keyboard goes on in the message box.
    <div className="flex flex-col gap-2" onClick={() => backToComposer(chatId)}>
      {unsent && <UnsentCard chatId={chatId} />}
      {cards.errors.map((e, i) =>
        e.kind === "notice" ? (
          <div key={i} className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            <span className="min-w-0 flex-1">{e.message}.</span>
            <button onClick={dismiss} aria-label="Dismiss" className={`shrink-0 rounded p-1 coarse:p-3 ${CHROME_QUIET}`}>
              <X size={12} />
            </button>
          </div>
        ) : e.kind !== "runaway" && !gone.includes(e.zoneId ?? "") && classifyUnreachable(e.message)?.kind === "model" ? (
          <ModelDownCard key={i} chatId={chatId} message={e.message} lane={e.zoneId} kept={keptSteps(messages, e.zoneId)} onDismiss={dismiss} />
        ) : e.kind === "runaway" ? (
          <RunawayCard
            key={i}
            message={e.message}
            zoneName={nameOf(e.zoneId)}
            onDismiss={dismiss}
          />
        ) : (
          <ErrorCard
            key={i}
            chatId={chatId}
            message={e.message}
            lane={e.zoneId}
            zoneName={nameOf(e.zoneId)}
            kept={keptSteps(messages, e.zoneId)}
            stuck={!e.zoneId && !cards.outage && cannotResume(messages)}
            resumable={!e.zoneId && cards.outage}
            gone={gone.includes(e.zoneId ?? "")}
            onDismiss={dismiss}
            onOpenSettings={() => openConnections()}
          />
        ),
      )}
      {cards.paused && interrupted && <InterruptedCard chatId={chatId} reason={interrupted.reason} why={interrupted.error} kept={keptSteps(messages)} />}
      {limit && <LimitResumeCard chatId={chatId} at={limit.resetsAt + 60_000} attempts={limit.attempts} error={errors?.find((e) => !e.zoneId && !e.kind)?.message} />}
      {waiting.map((id) => <HelperWaitLine key={id} chatId={id} />)}
    </div>
  );
}

/** Chat `id` is a helper of `lead`, or a helper's helper. */
function helps(chats: Chat[], id: string, lead: string): boolean {
  const c = chats.find((x) => x.id === id);
  return !!c?.initiatedByZoneId && !!c.parentChatId && (c.parentChatId === lead || helps(chats, c.parentChatId, lead));
}

/** A helper's wait for the plan limit, said in its lead's chat. */
function HelperWaitLine({ chatId }: { chatId: string }) {
  const at = useApp((s) => s.limitResumeByChat[chatId]?.resetsAt);
  const title = useApp((s) => s.chats.find((c) => c.id === chatId)?.title ?? "A helper").replace(/^↳ /, "");
  const cancel = useApp((s) => s.cancelLimitResume);
  const [busy, setBusy] = useState(false);
  if (at === undefined) return null;
  return (
    // Its own clicks: Open goes to the helper, not back to this chat's message box.
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-[var(--color-text-muted)]" data-testid="helper-limit" onClick={(e) => e.stopPropagation()}>
      <Hourglass size={13} className="shrink-0 text-amber-500" />
      <span className="min-w-0 flex-1 basis-40 [overflow-wrap:anywhere]">{title} waits for the plan limit until <span className="whitespace-nowrap">{whenLocal(at + 60_000)}</span></span>
      <span className="ml-auto flex gap-2">
        <button onClick={() => void useApp.getState().setActiveChat(chatId)} className={CARD_BUTTON}>Open</button>
        <button
          disabled={busy}
          onClick={() => { setBusy(true); void cancel(chatId).catch(reportError("Couldn't change the usage-limit wait")).finally(() => setBusy(false)); }}
          aria-label={`Cancel the wait of ${title}`}
          className={CARD_BUTTON}
        >
          <X size={12} />
          Cancel
        </button>
      </span>
    </div>
  );
}

/** The provider's own words, one click away. */
function useDetails(message: string | undefined) {
  const [open, setOpen] = useState(false);
  if (!message) return { toggle: null, text: null };
  return {
    toggle: (
      <button
        onClick={() => setOpen((v) => !v)}
        className="mz-tap flex items-center gap-1 text-xs coarse:-ml-2 coarse:min-h-10 coarse:px-2 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      >
        <Disclosure open={open} size={12} />
        {open ? "Hide details" : "Show details"}
      </button>
    ),
    text: open && (
      <pre className="mt-3 max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5 text-2xs text-[var(--color-text-muted)]">
        {message}
      </pre>
    ),
  };
}

/** Why this chat asks though its zone allows it: an automation you ran once set it going (docs/TRIGGERS.md, Run once). */
export function AsksFirstLine({ chatId }: { chatId: string }) {
  const asks = useApp((s) => s.asksFirstByChat[chatId]);
  return asks ? (
    <p className="text-xs text-[var(--color-text-muted)]">
      {asks === "always"
        ? "This chat always asks before it sends, writes or runs anything, whatever its zone allows: an automation you ran once made it."
        : "Until your next message, this chat asks before it sends, writes or runs anything: it works on what an automation you ran once gave it."}
    </p>
  ) : null;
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
function LimitResumeCard({ chatId, at, attempts, error }: { chatId: string; at: number; attempts: number; error?: string }) {
  const details = useDetails(error);
  const runNow = useApp((s) => s.runLimitResumeNow);
  const cancel = useApp((s) => s.cancelLimitResume);
  const [busy, setBusy] = useState(false);
  const act = (f: (id: string) => Promise<void>) => () => {
    setBusy(true);
    void f(chatId).catch(reportError("Couldn't change the usage-limit wait")).finally(() => setBusy(false));
  };
  const button = CARD_BUTTON;
  return (
    <div className="rounded-xl border border-amber-400/40 bg-amber-400/5 p-3.5" data-testid="limit-resume">
      <div className="flex items-start gap-3">
        <Tile tone="amber"><Hourglass size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">Usage limit reached. Carries on at {whenLocal(at)}</div>
          <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">
            MultiZone then asks the model to carry on
            {attempts > 0 ? ` (still limited after ${attempts} ${attempts === 1 ? "try" : "tries"}; ${3 - attempts} left)` : ""}.
          </div>
          <div className="mt-3 flex gap-2">
            <button disabled={busy} onClick={act(runNow)} className={CARD_PRIMARY}>
              <Play size={12} />
              Run now
            </button>
            <button disabled={busy} onClick={act(cancel)} className={button}>
              <X size={12} />
              Cancel
            </button>
            {details.toggle}
          </div>
          {details.text}
        </div>
      </div>
    </div>
  );
}

/**
 * A run that stopped without an error (0.22.0): MultiZone closed while it
 * ran, or the user stopped it. Every step that completed is in the
 * transcript above; Resume carries on from there.
 */
function InterruptedCard({ chatId, reason, why, kept }: { chatId: string; reason: InterruptedRun["reason"]; why: string | null; kept: boolean }) {
  const resume = useApp((s) => s.resumeRun);
  const dismiss = useApp((s) => s.dismissInterrupted);
  const [busy, setBusy] = useState(false);
  const words = goOnWords(reason, kept);
  return (
    <div className="rounded-xl border border-amber-400/40 bg-amber-400/5 p-3.5" data-testid="interrupted-run">
      <div className="flex items-start gap-3">
        <Tile tone="amber"><PauseCircle size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">
            {reason === "stopped" ? "You stopped this run" : reason === "gave_up" ? "Stopped waiting for the usage limit" : "This run was interrupted when MultiZone closed"}
          </div>
          <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">
            {reason === "gave_up" ? why : words.text}
          </div>
          <div className="mt-3">
            <button
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void resume(chatId).finally(() => setBusy(false));
              }}
              className={CARD_PRIMARY}
            >
              <Play size={12} />
              {words.button}
            </button>
          </div>
        </div>
        {/* The provider's error is hidden behind this card: it goes with it. */}
        <button onClick={() => { if (reason === "gave_up") useApp.getState().dismissChatErrors(chatId); dismiss(chatId); }} aria-label="Dismiss" className={`shrink-0 rounded p-1 coarse:p-3 ${CHROME_QUIET}`}>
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
    <div className="rounded-xl border border-amber-400/40 bg-amber-400/5 p-3.5">
      <div className="flex items-start gap-3">
        <Tile tone="amber"><AlertTriangle size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">
            {zoneName ? `${zoneName} was going in circles` : "This run was going in circles"}
          </div>
          <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{message}.</div>
          <div className="mt-1 text-xs text-[var(--color-text-muted)]">
            Tools were withdrawn for the rest of the answer.
          </div>
        </div>
        <button
          onClick={onDismiss}
          aria-label="Dismiss"
          className={`shrink-0 rounded p-1 coarse:p-3 ${CHROME_QUIET}`}
        >
          <X size={13} />
        </button>
      </div>
    </div>
  );
}

function ErrorCard({
  chatId, message, lane, zoneName, kept, stuck, resumable, gone, onDismiss, onOpenSettings,
}: {
  chatId: string;
  message: string;
  /** The side answer it is about; none for the chat's own. */
  lane?: string;
  zoneName: string | null;
  /** Part of this answer is saved: the button goes on from it. */
  kept: boolean;
  /** The host has nothing it would resume (`cannotResume`). */
  stuck: boolean;
  /** The run stopped on an outage: it can go on, whatever else the error asks for. */
  resumable: boolean;
  /** Its zone was deleted: nothing can answer again, and no setting changes that. */
  gone: boolean;
  onDismiss: () => void;
  onOpenSettings: () => void;
}) {
  const details = useDetails(message);
  const resume = useApp((s) => s.resumeRun);
  const retryAnswer = useApp((s) => s.retryAnswer);
  const [share] = useShare(chatId);
  const [busy, setBusy] = useState(false);
  const retry = () => { setBusy(true); void (lane ? retryAnswer(chatId, lane) : resume(chatId)).finally(() => setBusy(false)); };
  const f = failedAnswer(message, TURN_FAILED, lane, share?.active, kept);
  const headline = f.headline, action = gone ? null : f.action;
  // Something to put right in Settings first: that button leads, and Retry is there for after.
  const fixFirst = action === "settings" && !resumable;
  const go = !stuck && (resumable || action !== null);
  const hint = gone ? `Its zone ${phoneStandalone() ? "is on your computer" : "was deleted"}, so it can't answer again.${kept ? " What had arrived is kept above." : ""}` : stuck ? "What had arrived is kept above. Send a message to carry on." : kept && go ? `${f.hint} What's above is kept.` : f.hint;
  const settings = (
    <button onClick={onOpenSettings} className={fixFirst ? CARD_PRIMARY : CARD_BUTTON}>
      <SettingsIcon size={12} />
      Open Connections
    </button>
  );

  return (
    <div className="rounded-xl border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/5 p-3.5">
      <div className="flex items-start gap-3">
        <Tile tone="danger"><AlertCircle size={18} /></Tile>
        <div className="min-w-0 flex-1">
          <div className="text-[0.9375rem] font-semibold leading-snug text-[var(--color-text)]">
            {zoneName ? `${zoneName}: ${midLine(headline)}` : headline}
          </div>
          <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{hint}</div>

          <div className="mt-3 flex flex-wrap items-center gap-3">
            {fixFirst && settings}
            {go && (
              <button disabled={busy} onClick={retry} className={fixFirst ? CARD_BUTTON : CARD_PRIMARY}>
                <RotateCw size={12} />
                {busy ? (kept ? "Resuming…" : "Retrying…") : kept ? "Resume" : "Retry"}
              </button>
            )}
            {action === "settings" && !fixFirst && settings}
            {details.toggle}
          </div>

          {details.text}
        </div>
        <button
          onClick={onDismiss}
          aria-label="Dismiss"
          className={`shrink-0 rounded p-1 coarse:p-3 ${CHROME_QUIET}`}
        >
          <X size={13} />
        </button>
      </div>
    </div>
  );
}
