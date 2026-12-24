import { noMicrophone } from "@/lib/plainHttp";
import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import type { RecEvent } from "@/lib/boardPages";
import { heldSound, keepSound, recordSound, trySound, watchSound } from "@/lib/boardSound";

type Opts = {
  boardId: string;
  /** This window's name in `boards-changed`, so saving the sound does not reload the board. */
  source: string;
  /** While playing: how far the sound has got in ms (the canvas draws what existed by then); null otherwise. */
  replay: MutableRefObject<number | null>;
  /** While recording: `performance.now()` when it began; null otherwise. New strokes carry the time since. */
  recAt: MutableRefObject<number | null>;
  /** Page changes and erasing while recording (kept with the sound); what was loaded while playing. */
  events: MutableRefObject<RecEvent[]>;
  redraw: () => void;
  /** Saves the board now, so its strokes (with their times) are stored before the sound is. */
  save: () => void;
  say: (s: string | null) => void;
};

/**
 * The sound of a board (Workings phase 6): record while drawing, then play it back with the strokes
 * appearing in time. One recording a board; delete it to record again.
 * shortcut: it uses MediaRecorder directly. The dictation recorder (`lib/dictation.ts`) hands the audio to a
 * transcriber and keeps none of it, so there was nothing to reuse but the mime-type list.
 */
export function useBoardSound(o: Opts) {
  const [ms, setMs] = useState<number | null>(null);
  const [mode, setMode] = useState<"idle" | "recording" | "playing" | "paused">("idle");
  const [pos, setPos] = useState(0);
  const rec = useRef<{ r: MediaRecorder; stream: MediaStream; len: number } | null>(null);
  const audio = useRef<HTMLAudioElement | null>(null);
  const raf = useRef(0);
  const lastPos = useRef(0);
  const stopRef = useRef(() => {});
  const asking = useRef(false), gone = useRef(false); // the microphone or the sound is on its way; the tab is closed
  const { replay, recAt, events, redraw, save, say, boardId, source } = o;

  const halt = useCallback(() => {
    cancelAnimationFrame(raf.current);
    audio.current?.pause();
  }, []);
  const finish = useCallback(() => {
    halt();
    if (audio.current) audio.current.currentTime = 0;
    replay.current = null;
    setMode("idle");
    setPos(0);
    redraw();
  }, [halt, replay, redraw]);

  // A new or removed recording means the cached audio is stale.
  useEffect(() => { audio.current = null; }, [ms, boardId]);
  // The tab closed while it records: the sound so far is kept (the recorder's own stop saves it and lets the microphone go).
  useEffect(() => { gone.current = false; return () => { gone.current = true; halt(); stopRef.current(); replay.current = null; }; }, [halt, replay]);

  // One not saved yet outlives the tab: say so when the board is opened again, and when it lands.
  const heard = useRef(say);
  heard.current = say;
  useEffect(() => {
    const waits = heldSound(boardId);
    if (waits) heard.current(waits);
    return watchSound(boardId, (said, len) => { heard.current(said); if (len !== undefined) setMs(len); });
  }, [boardId]);

  const start = async () => {
    if (asking.current || rec.current) return; // pressed again while the microphone is asked for: a second one would never be let go
    let full = false;
    const waits = heldSound(boardId);
    if (waits) { say(waits); void trySound(boardId); return; }
    asking.current = true;
    try {
      if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") throw noMicrophone();
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      if (gone.current) { stream.getTracks().forEach((t) => t.stop()); return; }
      const r = recordSound(stream, () => { full = true; stopRef.current(); }, (sound) => {
        const lost = recAt.current; // it stopped by itself: the microphone was unplugged, or taken away
        const len = Math.max(1, lost !== null ? Math.round(performance.now() - lost) : rec.current?.len ?? 1);
        rec.current = recAt.current = null;
        setMode("idle");
        const marks = events.current;
        const src = new Promise<string>((ok, no) => {
          const fr = new FileReader();
          fr.onload = () => ok(String(fr.result));
          fr.onerror = () => no(fr.error);
          fr.readAsDataURL(sound);
        });
        save();
        void keepSound(boardId, async () => api.setBoardAudio(boardId, await src, len, source, marks), len,
          lost !== null ? "The microphone went away, so the recording stopped there and was saved." : full ? "The recording reached the most a board holds, so it stopped there and was saved." : "The sound is saved with the board. Press play to hear it with the drawing.");
      });
      events.current = [];
      rec.current = { r, stream, len: 0 };
      recAt.current = performance.now();
      setMode("recording");
    } catch (e) { say(plainError(e)); } finally { asking.current = false; }
  };
  const stop = () => {
    if (!rec.current || recAt.current === null) return;
    rec.current.len = Math.round(performance.now() - recAt.current);
    recAt.current = null;
    setMode("idle");
    rec.current.r.stop();
  };
  stopRef.current = stop;
  const tick = useCallback(() => {
    const a = audio.current;
    if (!a) return;
    replay.current = a.currentTime * 1000;
    if (Math.abs(replay.current - lastPos.current) > 200) { lastPos.current = replay.current; setPos(replay.current); }
    redraw();
    raf.current = requestAnimationFrame(tick);
  }, [redraw, replay]);
  /** Play from the start, from where it was paused, or from `from` ms in (the original's Play from here). */
  const play = async (from?: number) => {
    if (asking.current) return;
    asking.current = true;
    try {
      if (!audio.current) {
        const got = await api.getBoardAudio(boardId);
        if (gone.current) return;
        events.current = got.events ?? [];
        const a = new Audio(got.src);
        a.onended = finish;
        audio.current = a;
      }
      const a = audio.current;
      if (from !== undefined) a.currentTime = from / 1000;
      else if (replay.current === null) a.currentTime = 0;
      replay.current = a.currentTime * 1000;
      await a.play();
      setMode("playing");
      cancelAnimationFrame(raf.current);
      raf.current = requestAnimationFrame(tick);
    } catch (e) { say(plainError(e)); } finally { asking.current = false; }
  };
  const pause = () => { halt(); setMode("paused"); };
  const seek = (t: number) => { if (audio.current) { audio.current.currentTime = t / 1000; replay.current = t; setPos(t); redraw(); } };
  const remove = () => api.deleteBoardAudio(boardId).then(() => { finish(); setMs(null); say("The recording is gone; the strokes stay."); }).catch((e) => say(plainError(e)));
  return { ms, setMs, mode, pos, start, stop, play, pause, finish, seek, remove };
}
