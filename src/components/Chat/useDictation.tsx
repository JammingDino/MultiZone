import { useEffect, useRef, useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { Loader2, Mic, X } from "lucide-react";
import * as api from "@/lib/tauri";
// `dictationApi`, not `dictation`: `DictationMeter` takes a prop by that
// name, and a module shadowed by a prop is a bug that typechecks in one scope
// and not the other.
import * as dictationApi from "@/lib/dictation";
import { useApp } from "@/store/app";
import { useTts } from "@/store/tts";
import { CHROME_QUIET } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { draftOf } from "@/lib/drafts";
import { reportError } from "@/lib/reportError";

/**
 * Shared dictation controller for a text composer (0.8.0). Wires the mic
 * button's toggle/hold gesture to the store's capture session and splices the
 * final transcript into `setText` per the user's sttInsertionMode. Both the
 * in-chat InputBar and the new-chat HomeScreen composer use this so dictation
 * behaves identically wherever a message is typed — including over a selection,
 * which the transcript replaces exactly as typed characters would.
 *
 * Transcription runs when recording stops: the recording is uploaded to the
 * configured provider and the returned transcript is committed in one shot.
 * With `sttLivePartialMs` set (0.11.5) the recording so far is *also*
 * re-transcribed on that interval and spliced in provisionally, so words appear
 * while the user is still speaking; the transcript from `stopDictation` still
 * has the final say and overwrites whatever the last partial left behind.
 *
 * `cancelKey` cancels any in-progress recording when it changes — InputBar
 * passes the chat id so switching chats stops a recording left running — while
 * omitting it (HomeScreen) cancels only on unmount. When `cardIn` names that chat, an
 * approval or a question took the box's place: what was said is kept for the box's return.
 *
 * `taRef` is any text field, not only a textarea: the ask_user card (0.9.13)
 * dictates into a single-line `<input>`, and only `selectionStart`/`value` are
 * read from it.
 */
export function useDictation({
  taRef,
  setText,
  cancelKey,
  cardIn,
  onCommit,
}: {
  taRef: RefObject<HTMLTextAreaElement | HTMLInputElement | null>;
  setText: Dispatch<SetStateAction<string>>;
  cancelKey?: string;
  cardIn?: RefObject<string | null>;
  /** Fired once a recording is transcribed, with what the box then reads. Used by
   *  conversation mode (0.8.2) to auto-send the utterance. */
  onCommit?: (composed: string) => void;
}) {
  const sttActivationMode = useApp((s) => s.appSettings.sttActivationMode);
  const sttInsertionMode = useApp((s) => s.appSettings.sttInsertionMode);
  const sttLivePartialMs = useApp((s) => s.appSettings.sttLivePartialMs);
  const voiceSessionId = useApp((s) => s.voiceSessionId);
  // The recording this box started. Every open chat has a mic, and one taking another's for its own wrote those words
  // over what was typed in it, or stopped it.
  const [mine, setMine] = useState<string | null>(null);
  const mineRef = useRef<string | null>(null);
  const voiceRecording = useApp((s) => s.voiceRecording) && mine !== null && mine === voiceSessionId;
  const startingRef = useRef(false);
  const heldRef = useRef(false);
  /** Changes when the box goes or shows another chat: a microphone that opens after that is let go. */
  const placeRef = useRef(0);
  const startDictation = useApp((s) => s.startDictation);
  const stopDictationAction = useApp((s) => s.stopDictation);
  const cancelDictationAction = useApp((s) => s.cancelDictation);
  const [transcribing, setTranscribing] = useState(false);
  const [voiceError, setVoiceError] = useState<string | null>(null);
  // A recording failed to transcribe and is kept for one retry (until the next).
  const [canRetry, setCanRetry] = useState(false);
  // Nowhere to send a recording yet: the mic opens the setup instead of recording.
  const sttReady = useApp((s) => !!s.appSettings.sttProviderId && !!s.appSettings.sttModel);
  // Where the transcript is spliced in — captured at record start so later
  // typing/selection changes don't move the insertion point. A range rather than
  // a caret (0.11.3): text selected when recording began is *replaced* by what
  // was said, which is what typing over a selection does and therefore what the
  // gesture already means to everyone using it.
  const dictationRangeRef = useRef<{ start: number; end: number } | null>(null);
  // Where the text *after* the dictated span currently resumes. It starts at
  // the end of the captured range and then tracks the end of whatever was last
  // spliced in, so a provisional transcript is replaced by the next one (and
  // finally by the real one) instead of each being appended to the last.
  const dictationTailRef = useRef<number | null>(null);
  // Set while a stop is in flight, so a partial that resolves during the
  // handover can't land on top of the final transcript.
  const stoppingRef = useRef(false);
  /** A card has the box's place, and what the box read then. */
  const coveredRef = useRef<{ chatId: string; text: string } | null>(null);

  /**
   * What the composer reads once `next` replaces whatever the dictation last
   * wrote into `prev`. Separate from the splice below because sending mid-
   * dictation needs this string *without* it being written to the field.
   */
  function composeWith(prev: string, next: string): string {
    const range = dictationRangeRef.current;
    if (sttInsertionMode === "replace" || range == null) return next;
    const tail = dictationTailRef.current ?? range.end;
    return prev.slice(0, range.start) + next + prev.slice(tail);
  }

  /** Splices `next` into the field over whatever the dictation last wrote. */
  function spliceTranscript(next: string, final: boolean) {
    const range = dictationRangeRef.current;
    if (sttInsertionMode === "replace" || range == null) {
      setText(next);
      return;
    }
    setText((prev) => composeWith(prev, next));
    dictationTailRef.current = range.start + next.length;
    if (!final) return;
    // Leave the caret after the words just spoken, collapsed — again, where
    // typing would have left it. The field re-renders with the new value
    // first, so the move waits a frame.
    const el = taRef.current;
    if (el) {
      const caret = range.start + next.length;
      requestAnimationFrame(() => {
        try {
          el.setSelectionRange(caret, caret);
        } catch {
          // Not every field supports a selection range (a number input, say);
          // the text landed either way.
        }
      });
    }
  }

  function commitTranscript(finalText: string) {
    // An empty final transcript with partials already on screen still has to be
    // applied — it clears text the provider has since decided wasn't speech.
    if (!finalText && dictationTailRef.current == null) return;
    spliceTranscript(finalText, true);
  }

  /** Leaves the words for the box to take when the card has gone. */
  function keepForReturn({ chatId, text }: { chatId: string; text: string }, final: string) {
    if (!final) return;
    const untouched = draftOf(chatId) === text;
    useApp.getState().setComposerDraft(untouched ? composeWith(text, final) : final, untouched ? "replace" : "append", chatId);
  }

  async function beginDictation(hold = false) {
    if (startingRef.current) return;
    if (!sttReady) {
      useApp.getState().setSettingsTab("voice");
      useApp.getState().openSettings();
      return;
    }
    // Barge-in (0.8.2): starting to speak stops any in-progress spoken response
    // so the user isn't talking over the assistant.
    useTts.getState().stop();
    const el = taRef.current;
    const end = el?.value.length ?? 0;
    dictationRangeRef.current = {
      start: el?.selectionStart ?? end,
      // A collapsed caret has start === end, so the ordinary insert falls out of
      // the same expression with nothing selected to remove.
      end: el?.selectionEnd ?? el?.selectionStart ?? end,
    };
    dictationTailRef.current = null;
    stoppingRef.current = false;
    setVoiceError(null);
    setCanRetry(false);
    startingRef.current = true;
    const place = placeRef.current;
    try {
      await startDictation();
      mineRef.current = useApp.getState().voiceSessionId;
      setMine(mineRef.current);
      // Let go before the microphone opened: nothing was said, and nobody is left to stop it.
      if (place !== placeRef.current || (hold && !heldRef.current)) await cancelDictationAction();
    } catch (e) {
      setVoiceError(errorText(e));
    } finally {
      startingRef.current = false;
    }
  }

  /**
   * The one stop, shared by the mic button and by sending mid-dictation.
   *
   * A second caller arriving while a stop is already in flight joins it rather
   * than starting another — pressing Send a beat after the mic must not race
   * the transcript it is waiting for. Resolves with both the raw transcript
   * (what `onCommit` is told) and the composer text it produces.
   */
  const stopRef = useRef<Promise<{ composed: string; final: string }> | null>(null);
  // The stop whose transcript a send has already taken. Whoever else is waiting
  // on it must not also write those words into the composer.
  const claimedRef = useRef<Promise<{ composed: string; final: string }> | null>(null);

  function runStop(): Promise<{ composed: string; final: string }> | null {
    if (stopRef.current) return stopRef.current;
    const now = useApp.getState();
    if (!now.voiceRecording || now.voiceSessionId !== mineRef.current) return null;
    stoppingRef.current = true;
    setTranscribing(true);
    const p = (async () => {
      try {
        const final = await stopDictationAction();
        // Read off the field rather than the `text` state: this resolves an
        // await later, and the field is the value that is actually on screen.
        return { composed: composeWith(taRef.current?.value ?? coveredRef.current?.text ?? "", final), final };
      } finally {
        setTranscribing(false);
        stopRef.current = null;
      }
    })();
    stopRef.current = p;
    return p;
  }

  async function endDictation() {
    const p = runStop();
    if (!p) return;
    try {
      const { composed, final } = await p;
      // A send claimed this transcript while it was in flight — it is going out
      // in the message, so putting it in the composer too is the bug.
      if (claimedRef.current === p) return;
      if (coveredRef.current) return keepForReturn(coveredRef.current, final);
      commitTranscript(final);
      if (final && onCommit) onCommit(composed);
    } catch (e) {
      if (coveredRef.current) return reportError("Couldn't turn what you said into text")(e);
      setVoiceError(errorText(e));
      setCanRetry(true);
    }
  }

  /** Sends the kept recording again and lands its words where it was going. */
  async function retryTranscript() {
    setVoiceError(null);
    setTranscribing(true);
    try {
      const final = await dictationApi.retry();
      setCanRetry(false);
      const composed = composeWith(taRef.current?.value ?? "", final);
      commitTranscript(final);
      if (final && onCommit) onCommit(composed);
    } catch (e) {
      setVoiceError(errorText(e));
    } finally {
      setTranscribing(false);
    }
  }

  /**
   * Stop dictating because the message is being sent: wait for the transcript
   * and hand back the text to send, without writing it into the composer.
   *
   * Pressing Send mid-dictation used to send whatever partial had landed and
   * then let the final transcript splice itself into the composer the send had
   * just emptied — the message went out short, and the words the user had
   * already said were sitting in the box afterwards as if they had typed them
   * again. Returns null when nothing was being recorded, in which case the
   * caller sends what it already had; false when the words couldn't be read: the caller
   * sends nothing, as the recording is kept in this box for Retry.
   */
  async function finishForSend(): Promise<string | null | false> {
    const p = runStop();
    if (!p) return null;
    // Claimed synchronously, so a stop started by the mic button a moment
    // earlier knows not to commit once it resolves.
    claimedRef.current = p;
    try {
      const { composed } = await p;
      // The words are going out in the message. Forgetting the splice range
      // stops a late partial, or a `commitTranscript` racing this one, from
      // putting them back into the emptied composer.
      dictationRangeRef.current = null;
      dictationTailRef.current = null;
      return composed;
    } catch (e) {
      setVoiceError(errorText(e));
      setCanRetry(true);
      return false;
    }
  }

  /**
   * Live partials: re-transcribe the recording so far on an interval and splice
   * the result in provisionally. Off unless the user sets an interval, since
   * every pass is a full transcription request — free against a local server,
   * billed per call against a hosted one.
   *
   * Only one request is ever in flight: a provider slower than the interval
   * (or a long recording that grows slower to transcribe) skips ticks rather
   * than queueing up requests behind itself, so the partials simply refresh
   * less often instead of falling further and further behind.
   */
  useEffect(() => {
    if (!sttLivePartialMs || !voiceRecording || !voiceSessionId) return;
    let stopped = false;
    let inFlight = false;
    const id = setInterval(async () => {
      if (inFlight || stopped) return;
      inFlight = true;
      try {
        const partial = await dictationApi.partial(voiceSessionId);
        if (!stopped && !stoppingRef.current && partial) spliceTranscript(partial, false);
      } catch {
        // A failed partial is not worth surfacing — the final transcript is the
        // authority and reports its own errors.
      } finally {
        inFlight = false;
      }
    }, sttLivePartialMs);
    return () => {
      stopped = true;
      clearInterval(id);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sttLivePartialMs, voiceRecording, voiceSessionId]);

  function handleMicClick(e: { detail: number }) {
    // Held down with a pointer instead. A key press has no pointer (detail 0): it starts and stops, as holding a key would not.
    if (sttActivationMode === "hold" && e.detail > 0) return;
    if (voiceRecording) endDictation();
    else beginDictation();
  }

  function handleMicPressStart() {
    if (sttActivationMode !== "hold" || voiceRecording) return;
    heldRef.current = true;
    beginDictation(true);
  }

  function handleMicPressEnd() {
    if (!heldRef.current) return;
    heldRef.current = false;
    endDictation();
  }

  // Push-to-talk safety net: letting go after the pointer left the button still
  // stops the recording rather than leaving it stuck on.
  useEffect(() => {
    if (sttActivationMode !== "hold" || !voiceRecording) return;
    const onUp = () => handleMicPressEnd();
    window.addEventListener("pointerup", onUp);
    return () => window.removeEventListener("pointerup", onUp);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sttActivationMode, voiceRecording]);

  // Cancel an in-progress recording if the composer unmounts or cancelKey
  // changes — read via a ref so cleanup sees the latest recording state.
  const voiceRecordingRef = useRef(voiceRecording);
  useEffect(() => { voiceRecordingRef.current = voiceRecording; }, [voiceRecording]);
  useEffect(() => {
    coveredRef.current = null;
    return () => {
      placeRef.current++;
      if (cancelKey && cardIn?.current === cancelKey) {
        coveredRef.current = { chatId: cancelKey, text: draftOf(cancelKey) };
        void endDictation();
      } else if (voiceRecordingRef.current) cancelDictationAction().catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cancelKey]);

  return {
    voiceRecording,
    transcribing,
    voiceError,
    dismissVoiceError: () => setVoiceError(null),
    canRetry,
    retryTranscript,
    sttReady,
    sttActivationMode,
    handleMicClick,
    handleMicPressStart,
    handleMicPressEnd,
    // Programmatic controls for conversation mode (0.8.2).
    startListening: () => beginDictation(),
    stopListening: endDictation,
    finishForSend,
    cancelListening: () => {
      if (!voiceRecording) return;
      stoppingRef.current = true;
      cancelDictationAction().catch(() => {});
      // Cancelling throws the recording away, so any provisional words it put
      // in the field go with it — otherwise a cancel would leave behind text
      // the user never chose to keep.
      if (dictationTailRef.current != null) spliceTranscript("", true);
    },
  };
}

export type DictationController = ReturnType<typeof useDictation>;

/** Bars in the level meter, and how often a new one is sampled. ~14Hz is fast
 *  enough to look like a waveform and slow enough that the poll is free. */
const METER_BARS = 32;
const METER_INTERVAL_MS = 70;

function formatElapsed(ms: number): string {
  const total = Math.floor(ms / 1000);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/**
 * The "something is happening" strip for dictation (0.9.12), shown above the
 * composer while the mic is live and while the recording is being transcribed.
 * Once it ends it carries the dictation's error, with Retry when the recording is kept.
 *
 * With live partials off, transcription only runs once the user stops speaking,
 * so there is nothing to show in the meantime except proof the microphone is
 * working: this scrolls a real level meter, each bar one peak sample polled from
 * the live capture session, newest on the right. A dead or muted device reads as
 * a flat line, which is itself the answer. (With partials on, the words are
 * already landing in the composer and the meter is just the mic check.)
 *
 * It polls inside this component rather than in `useDictation` so a 14Hz sample
 * re-renders thirty-two divs and not the whole composer.
 */
export function DictationMeter({ dictation }: { dictation: DictationController }) {
  const { voiceRecording, transcribing } = dictation;
  const sessionId = useApp((s) => s.voiceSessionId);
  const [levels, setLevels] = useState<number[]>([]);
  const [elapsed, setElapsed] = useState(0);

  useEffect(() => {
    if (!voiceRecording || !sessionId) return;
    setLevels([]);
    const startedAt = Date.now();
    let cancelled = false;
    const id = setInterval(async () => {
      let level = 0;
      try {
        level = await dictationApi.level(sessionId);
      } catch {
        // The session ended between the poll and the read — the effect's
        // cleanup is about to run anyway.
      }
      if (cancelled) return;
      setLevels((prev) => [...prev, level].slice(-METER_BARS));
      setElapsed(Date.now() - startedAt);
    }, METER_INTERVAL_MS);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [voiceRecording, sessionId]);

  if (!voiceRecording && !transcribing) {
    if (!dictation.voiceError) return null;
    return (
      <div className="mb-2 flex w-fit items-center gap-1.5 rounded-full border border-red-500/40 bg-red-500/10 px-2.5 py-1 text-xs text-red-600 dark:text-red-400">
        <span>{dictation.voiceError}</span>
        {dictation.canRetry && (
          <button onClick={dictation.retryTranscript} className="mz-hit px-1.5 font-medium underline hover:text-[var(--color-text)]" title="Send the same recording again">
            Retry
          </button>
        )}
        <button onClick={dictation.dismissVoiceError} className="mz-hit coarse:px-3 hover:text-[var(--color-text)]" title="Dismiss">
          <X size={11} />
        </button>
      </div>
    );
  }

  return (
    <div
      className={`mb-2 flex w-fit max-w-full items-center gap-2.5 rounded-full border px-3 py-1 text-xs ${
        voiceRecording
          ? "border-red-500/40 bg-red-500/10 text-red-600 dark:text-red-400"
          : "border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 text-[var(--color-accent)]"
      }`}
    >
      {voiceRecording ? (
        <>
          <span className="h-2 w-2 shrink-0 animate-pulse rounded-full bg-red-500" />
          <span className="flex h-4 shrink-0 items-end gap-[2px]" aria-hidden>
            {Array.from({ length: METER_BARS }, (_, i) => {
              // Right-aligned: the newest sample is the last bar, and an empty
              // meter fills in from the right as the first samples arrive.
              const level = levels[i - (METER_BARS - levels.length)] ?? 0;
              // Speech sits low in a linear scale — the square root spreads a
              // quiet voice across the meter instead of pinning it to the floor.
              const height = Math.min(1, Math.sqrt(level) * 1.6);
              return (
                <span
                  key={i}
                  className="w-[2px] shrink-0 rounded-full bg-current transition-[height] duration-75"
                  style={{ height: `${2 + height * 14}px`, opacity: 0.45 + height * 0.55 }}
                />
              );
            })}
          </span>
          <span className="shrink-0 tabular-nums">Listening… {formatElapsed(elapsed)}</span>
        </>
      ) : (
        <>
          <Loader2 size={12} className="shrink-0 animate-spin" />
          <span className="shrink-0">Transcribing…</span>
        </>
      )}
    </div>
  );
}

/** The mic button, driven by a `useDictation` controller. */
export function MicButton({
  dictation,
  disabled,
  size = 16,
}: {
  dictation: DictationController;
  disabled?: boolean;
  size?: number;
}) {
  const {
    voiceRecording,
    transcribing,
    sttActivationMode,
    sttReady,
    handleMicClick,
    handleMicPressStart,
    handleMicPressEnd,
  } = dictation;
  return (
    <button
      onClick={handleMicClick}
      onPointerDown={handleMicPressStart}
      onPointerUp={handleMicPressEnd}
      onPointerLeave={handleMicPressEnd}
      onPointerCancel={handleMicPressEnd}
      style={sttActivationMode === "hold" ? { touchAction: "none" } : undefined}
      disabled={disabled || transcribing}
      title={
        transcribing
          ? "Transcribing…"
          : !sttReady
            ? "Set up speech to text first"
            : voiceRecording
            ? "Stop dictation"
            : sttActivationMode === "hold"
              ? "Hold to dictate"
              : "Start dictation"
      }
      // Recording keeps its red — that one is a state, not chrome, and it has
      // to stay legible as "live" rather than as "hovered".
      className={`rounded p-1.5 disabled:opacity-40 ${
        voiceRecording ? "mz-tap border border-red-500 text-red-500 transition" : CHROME_QUIET
      }`}
    >
      {transcribing ? (
        <Loader2 size={size} className="animate-spin" />
      ) : (
        <Mic size={size} className={voiceRecording ? "animate-pulse" : ""} />
      )}
    </button>
  );
}
