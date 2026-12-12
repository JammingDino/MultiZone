import { useCallback, useEffect, useRef, useState } from "react";
import { Circle, FileAudio, Mic, Pencil, RotateCw, Square, Trash2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { isRemote } from "@/lib/remote/transport";
import { isPhoneApp } from "@/lib/remote/phone";
import type { Notebook, Reminder } from "@/lib/types";
import { recordWav, type WavRecording } from "@/lib/wavRecorder";

const clock = (ms: number) => { const s = Math.floor(ms / 1000); return s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
const STATUS: Record<Notebook["status"], string> = { new: "Record, or bring in an audio file.", recording: "Recording", transcribing: "Transcribing", summarising: "Writing it up", ready: "Ready", failed: "Failed" };
const busy = (s: Notebook["status"]) => s === "transcribing" || s === "summarising";
/** A phone or a browser records in the page; the computer's window records with the computer's microphone. */
const recordsHere = () => isRemote() || isPhoneApp();
const asLocal = (ms: number) => { const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60000); return d.toISOString().slice(0, 16); };
const CONSENT_KEY = "mz.notebook.consentShown";

/** A board's meeting notebook: record or import, the transcript with speakers (tap a line to hear it), names, the to-dos as reminders, and "delete audio, keep notes". */
export function NotebookPanel({ notebookId }: { notebookId: string }) {
  const [nb, setNb] = useState<Notebook | null>(null);
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [audio, setAudio] = useState<string | null>(null);
  const [naming, setNaming] = useState<{ speaker: number; value: string } | null>(null);
  const [page, setPage] = useState<WavRecording | null>(null);
  const [elapsed, setElapsed] = useState(0);
  const [consent, setConsent] = useState(false);
  const player = useRef<HTMLAudioElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const fail = (e: unknown) => setError(plainError(e));

  const load = useCallback(() => api.getNotebook(notebookId).then(setNb).catch(fail), [notebookId]);
  const loadReminders = useCallback(() => api.listReminders({ notebookId }).then(setReminders).catch(fail), [notebookId]);
  useEffect(() => {
    void load(); void loadReminders();
    const offs = [
      api.onNotebooksChanged((e) => { if (e.id === notebookId) void load(); }),
      api.onRemindersChanged(() => void loadReminders()),
    ];
    return () => { offs.forEach((p) => void p.then((off) => off())); };
  }, [notebookId, load, loadReminders]);

  // The player loads the kept audio once there is some; a new recording reloads it.
  const audioKey = nb?.hasAudio && !busy(nb.status) ? `${nb.audioMs}` : "";
  useEffect(() => {
    if (!audioKey) { setAudio(null); return; }
    let url: string | null = null, stop = false;
    api.getNotebookAudio(notebookId).then((a) => fetch(a.src)).then((r) => r.blob()).then((b) => { if (!stop) { url = URL.createObjectURL(b); setAudio(url); } }).catch(() => setAudio(null));
    return () => { stop = true; if (url) URL.revokeObjectURL(url); };
  }, [notebookId, audioKey]);

  const recording = nb?.status === "recording" || page !== null;
  useEffect(() => {
    if (!recording) { setElapsed(0); return; }
    const t0 = Date.now(), t = window.setInterval(() => setElapsed(Date.now() - t0), 500);
    return () => window.clearInterval(t);
  }, [recording]);

  const replaces = () => !nb?.segments.length || window.confirm("Replace this notebook's recording and transcript? The board keeps anything you added.");
  const record = async () => {
    setError(null);
    try { if (!localStorage.getItem(CONSENT_KEY)) { setConsent(true); return; } } catch { /* private window */ }
    if (!replaces()) return;
    try {
      if (recordsHere()) setPage(await recordWav());
      else setNb(await api.startNotebookRecording(notebookId));
    } catch (e) { fail(e); }
  };
  const stop = async () => {
    try {
      if (page) { const src = await page.stop(); setPage(null); setNb(await api.setNotebookAudio(notebookId, { src, name: "recording.wav" })); }
      else setNb(await api.stopNotebookRecording(notebookId));
    } catch (e) { setPage(null); fail(e); }
  };
  const importFile = (f: File | undefined) => {
    if (!f || !replaces()) return;
    const fr = new FileReader();
    fr.onload = () => void api.setNotebookAudio(notebookId, { src: String(fr.result), name: f.name }).then(setNb).catch(fail);
    fr.readAsDataURL(f);
  };
  const hear = (ms: number) => { const a = player.current; if (!a) return; a.currentTime = ms / 1000; void a.play().catch(() => {}); };
  const rename = () => {
    if (!naming) return;
    void api.updateNotebook(notebookId, { speakers: { [String(naming.speaker)]: naming.value.trim() } }).then(setNb).catch(fail);
    setNaming(null);
  };
  const dropAudio = () => { if (window.confirm("Delete the audio? The transcript, write-up, board and reminders stay.")) void api.deleteNotebookAudio(notebookId).then(setNb).catch(fail); };

  if (!nb) return <div className="pointer-events-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs shadow-md">{error ?? "Loading the notebook…"}</div>;
  const names = Array.from({ length: nb.speakerCount }, (_, i) => nb.speakers[String(i)] || `Speaker ${i + 1}`);
  return (
    <div role="group" aria-label="Notebook" className="pointer-events-auto flex max-h-[70vh] w-96 max-w-full flex-col gap-2 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs shadow-md">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium">{nb.title}</span>
        {recording
          ? <span role="status" className="flex items-center gap-1 rounded-full bg-[var(--color-danger,#e5484d)] px-2 py-0.5 text-white"><Circle size={8} fill="currentColor" className="animate-pulse" />Recording {clock(elapsed)}</span>
          : <span role="status" className="text-[var(--color-text-muted)]">{STATUS[nb.status]}{nb.progress ? `: ${nb.progress}` : ""}{busy(nb.status) ? "…" : ""}</span>}
      </div>
      {consent && (
        <div role="alertdialog" aria-label="Ask first" className="flex flex-col gap-1.5 rounded border border-[var(--color-border)] p-2">
          <p>Recording people needs their agreement: ask everyone first. A red badge shows while it records.</p>
          <div className="flex gap-1.5">
            <button type="button" onClick={() => { try { localStorage.setItem(CONSENT_KEY, "1"); } catch { /* private window */ } setConsent(false); void record(); }} className="rounded bg-[var(--color-accent)] px-2 py-0.5 text-[var(--color-accent-text,#fff)]">Everyone agreed, record</button>
            <button type="button" onClick={() => setConsent(false)} className="rounded border border-[var(--color-border)] px-2 py-0.5">Not now</button>
          </div>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-1.5">
        {recording
          ? <button type="button" onClick={() => void stop()} className="flex items-center gap-1 rounded bg-[var(--color-danger,#e5484d)] px-2 py-1 text-white"><Square size={12} fill="currentColor" />Stop</button>
          : <button type="button" disabled={busy(nb.status)} onClick={() => void record()} className="flex items-center gap-1 rounded bg-[var(--color-accent)] px-2 py-1 text-[var(--color-accent-text,#fff)] disabled:opacity-50"><Mic size={13} />Record</button>}
        <button type="button" disabled={recording || busy(nb.status)} onClick={() => fileRef.current?.click()} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] disabled:opacity-50"><FileAudio size={13} />Audio file…</button>
        <input ref={fileRef} type="file" accept="audio/*,.wav" className="hidden" onChange={(e) => { importFile(e.target.files?.[0]); e.target.value = ""; }} />
        {nb.hasAudio && !recording && (
          <>
            <button type="button" disabled={busy(nb.status)} onClick={() => void api.processNotebook(notebookId).then(setNb).catch(fail)} title="Transcribe and write up again" className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50"><RotateCw size={13} /></button>
            <button type="button" onClick={dropAudio} className="ml-auto flex items-center gap-1 rounded px-1.5 py-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger,#e5484d)]"><Trash2 size={12} />Delete audio, keep notes</button>
          </>
        )}
      </div>
      {error && <p role="alert" className="text-[var(--color-danger,#e5484d)]">{error}</p>}
      {nb.error && <p className="text-[var(--color-danger,#e5484d)]">{nb.error}</p>}
      {audio && <audio ref={player} controls src={audio} className="h-8 w-full" aria-label="The recording" />}
      {nb.audioMs > 0 && !nb.hasAudio && <p className="text-[var(--color-text-muted)]">The audio was deleted; the notes stay.</p>}
      {names.length > 0 && (
        <div className="flex flex-wrap items-center gap-1" aria-label="Speakers">
          <span className="text-[var(--color-text-muted)]">Speakers:</span>
          {names.map((n, i) => naming?.speaker === i
            ? <input key={i} autoFocus aria-label={`Name for ${n}`} value={naming.value} maxLength={60} onChange={(e) => setNaming({ speaker: i, value: e.target.value })}
                onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") rename(); if (e.key === "Escape") setNaming(null); }} onBlur={rename}
                className="w-28 rounded border border-[var(--color-accent)] bg-[var(--color-bg)] px-1 py-0.5 outline-none" />
            : <button key={i} type="button" title="Name this speaker; the name applies everywhere" onClick={() => setNaming({ speaker: i, value: nb.speakers[String(i)] ?? "" })}
                className="flex items-center gap-1 rounded-full border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)]"><span className={`h-2 w-2 rounded-full ${DOTS[i % DOTS.length]}`} />{n}<Pencil size={10} /></button>)}
        </div>
      )}
      {reminders.length > 0 && (
        <section aria-label="To-dos" className="flex flex-col gap-1">
          <h4 className="font-medium">To-dos (reminders)</h4>
          {reminders.map((r) => (
            <label key={r.id} className="flex items-start gap-1.5 rounded border border-[var(--color-border)] px-1.5 py-1">
              <input type="checkbox" checked={r.done} onChange={(e) => void api.updateReminder(r.id, { done: e.target.checked }).catch(fail)} className="mt-0.5" />
              <span className="min-w-0 flex-1">
                <span className={`block ${r.done ? "line-through text-[var(--color-text-muted)]" : ""}`}>{r.title}</span>
                <span className="block text-[var(--color-text-muted)]">{r.body}</span>
              </span>
              <input type="datetime-local" aria-label={`When to remind: ${r.title}`} value={asLocal(r.dueAt)} onKeyDown={(e) => e.stopPropagation()}
                onChange={(e) => { const t = new Date(e.target.value).getTime(); if (t) void api.updateReminder(r.id, { dueAt: t }).catch(fail); }}
                className="w-36 shrink-0 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5" />
            </label>
          ))}
        </section>
      )}
      {nb.lines.length > 0 && (
        <section aria-label="Transcript" className="flex flex-col gap-0.5">
          <h4 className="font-medium">Transcript</h4>
          {nb.lines.map((l, i) => (
            <button key={i} type="button" disabled={!audio} onClick={() => hear(l.start)} title={audio ? "Hear this moment" : undefined}
              className="flex gap-1.5 rounded px-1 py-0.5 text-left hover:bg-[var(--color-panel-hover)] disabled:cursor-default disabled:hover:bg-transparent">
              <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">{clock(l.start)}</span>
              <span className="min-w-0"><span className="font-medium"><span className={`mr-1 inline-block h-2 w-2 rounded-full ${DOTS[l.speaker % DOTS.length]}`} />{l.name}:</span> {l.text}</span>
            </button>
          ))}
        </section>
      )}
    </div>
  );
}

const DOTS = ["bg-sky-500", "bg-amber-500", "bg-emerald-500", "bg-fuchsia-500", "bg-rose-500", "bg-indigo-500"];
