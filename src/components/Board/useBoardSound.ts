import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import type { RecEvent } from "@/lib/boardPages";

/** Bytes of sound before a recording stops itself: the app keeps 24 MB of it, as base64 text (a third longer). About 50 minutes. */
const SOUND_MAX = 17_500_000;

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
  useEffect(() => () => { halt(); stopRef.current(); replay.current = null; }, [halt, replay]);

  const start = async () => {
    let full = false;
    try {
      if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") throw new Error("This window cannot record sound.");
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const type = ["audio/webm;codecs=opus", "audio/webm", "audio/mp4"].find((t) => MediaRecorder.isTypeSupported(t));
      const r = new MediaRecorder(stream, { ...(type ? { mimeType: type } : {}), audioBitsPerSecond: 48_000 }); // speech and a room; at the browser's own rate 20 minutes would fill a board
      const chunks: Blob[] = [];
      let size = 0;
      r.ondataavailable = (e) => {
        if (e.data.size) chunks.push(e.data);
        if ((size += e.data.size) > SOUND_MAX && r.state === "recording") { full = true; stopRef.current(); } // what there is so far is kept, not refused at the end
      };
      r.onstop = () => {
        stream.getTracks().forEach((t) => t.stop());
        const len = Math.max(1, rec.current?.len ?? 1);
        rec.current = null;
        const fr = new FileReader();
        fr.onload = () => {
          save();
          api.setBoardAudio(boardId, String(fr.result), len, source, events.current).then(() => { setMs(len); say(full ? "The recording reached the most a board holds, so it stopped there and was saved." : "The sound is saved with the board. Press play to hear it with the drawing."); }).catch((e) => say(plainError(e)));
        };
        fr.readAsDataURL(new Blob(chunks, { type: r.mimeType || "audio/webm" }));
      };
      events.current = [];
      rec.current = { r, stream, len: 0 };
      r.start(5000);
      recAt.current = performance.now();
      setMode("recording");
    } catch (e) { say(plainError(e)); }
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
    try {
      if (!audio.current) {
        const got = await api.getBoardAudio(boardId);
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
      raf.current = requestAnimationFrame(tick);
    } catch (e) { say(plainError(e)); }
  };
  const pause = () => { halt(); setMode("paused"); };
  const seek = (t: number) => { if (audio.current) { audio.current.currentTime = t / 1000; replay.current = t; setPos(t); redraw(); } };
  const remove = () => api.deleteBoardAudio(boardId).then(() => { finish(); setMs(null); say("The recording is gone; the strokes stay."); }).catch((e) => say(plainError(e)));
  return { ms, setMs, mode, pos, start, stop, play, pause, finish, seek, remove };
}
