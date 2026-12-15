import { useCallback, useEffect, useRef, useState } from "react";
import { Camera, Check, ChevronDown, ChevronUp, Circle, FileAudio, FileText, Mic, Pencil, Plus, RotateCw, Send, Square, Trash2, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { plainError } from "@/lib/errors";
import { isRemote } from "@/lib/remote/transport";
import { isPhoneApp, phoneStandalone } from "@/lib/remote/phone";
import { activeConnection, listConnections } from "@/lib/remote/connections";
import { computerNotebook, sendRecordingToComputer } from "@/lib/computerNotebook";
import type { Notebook, NotebookEntry, Reminder, Trigger, Zone } from "@/lib/types";
import { recordWav, type WavRecording } from "@/lib/wavRecorder";

const clock = (ms: number) => { const s = Math.floor(ms / 1000); return s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
const STATUS: Record<Notebook["status"], string> = { new: "Record, or bring in an audio file.", recording: "Recording", transcribing: "Transcribing", summarising: "Writing it up", ready: "Ready", failed: "Failed" };
const busy = (s: Notebook["status"]) => s === "transcribing" || s === "summarising";
/** A phone or a browser records in the page; the computer's window records with the computer's microphone. */
const recordsHere = () => isRemote() || isPhoneApp();
const asLocal = (ms: number) => { const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60000); return d.toISOString().slice(0, 16); };
const CONSENT_KEY = "mz.notebook.consentShown";
/** When an entry was added: its moment in the recording, else the clock time. */
const when = (e: NotebookEntry) => (e.ms !== null ? clock(e.ms) : new Date(e.at).toTimeString().slice(0, 5));
const reading = (e: NotebookEntry) => [e.label, e.value ?? "", e.unit].filter((x) => x !== "").join(" ");

/** A photo from the camera or a file, at most 1600 px across, as a JPEG data URL. */
function shrink(f: File): Promise<string> {
  return new Promise((ok, no) => {
    const url = URL.createObjectURL(f), img = new Image();
    img.onload = () => {
      const k = Math.min(1, 1600 / Math.max(img.naturalWidth, img.naturalHeight));
      const c = document.createElement("canvas");
      c.width = Math.round(img.naturalWidth * k); c.height = Math.round(img.naturalHeight * k);
      c.getContext("2d")?.drawImage(img, 0, 0, c.width, c.height);
      URL.revokeObjectURL(url); ok(c.toDataURL("image/jpeg", 0.85));
    };
    img.onerror = () => { URL.revokeObjectURL(url); no(new Error("That file is not a picture this app can read.")); };
    img.src = url;
  });
}

const photos = new Map<string, Promise<string>>();
/** An entry's photo, fetched once. */
function Photo({ notebookId, entryId, className }: { notebookId: string; entryId: string; className: string }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let p = photos.get(entryId);
    if (!p) { p = api.getNotebookPhoto(notebookId, entryId).then((r) => r.src); photos.set(entryId, p); p.catch(() => photos.delete(entryId)); }
    let on = true;
    p.then((s) => { if (on) setSrc(s); }).catch(() => {});
    return () => { on = false; };
  }, [notebookId, entryId]);
  return src ? <img src={src} alt="Bench photo" className={className} /> : <span className={`${className} bg-[var(--color-panel-hover)]`} />;
}

/** A board's notebooks: one panel per recording, with a tab for each and a button for another recording on the same board. */
export function NotebookPanel({ notebookId, boardId }: { notebookId: string; boardId: string }) {
  const [all, setAll] = useState<Notebook[]>([]);
  const [cur, setCur] = useState(notebookId);
  const [error, setError] = useState<string | null>(null);
  const reload = useCallback(() => api.listNotebooks(boardId).then((l) => setAll([...l].sort((a, b) => a.createdAt - b.createdAt))).catch((e) => setError(plainError(e))), [boardId]);
  useEffect(() => {
    void reload();
    const off = api.onNotebooksChanged((e) => { if (e.boardId === boardId) void reload(); });
    return () => { void off.then((f) => f()); };
  }, [boardId, reload]);
  // The shown recording went (deleted, or the list has moved on): show the first.
  useEffect(() => { if (all.length && !all.some((n) => n.id === cur)) setCur(all[0].id); }, [all, cur]);
  const another = () => {
    setError(null);
    void api.createNotebook({ boardId, new: true }).then((n) => { setCur(n.id); void reload(); }).catch((e) => setError(plainError(e)));
  };
  return (
    <div className="pointer-events-auto flex max-w-full flex-col gap-1">
      <div role="tablist" aria-label="Recordings on this board" className="flex w-96 max-w-full items-center gap-1 overflow-x-auto text-xs">
        {all.length > 1 && all.map((n, i) => (
          <button key={n.id} role="tab" aria-selected={n.id === cur} type="button" onClick={() => setCur(n.id)} title={n.title}
            className={`max-w-[9rem] shrink-0 truncate rounded-full border px-2 py-0.5 ${n.id === cur ? "border-[var(--color-accent)] bg-[var(--color-panel)] font-medium" : "border-[var(--color-border)] bg-[var(--color-panel)] text-[var(--color-text-muted)]"}`}>{i + 1}. {n.title}</button>
        ))}
        <button type="button" onClick={another} title="Another recording on this board, with its own transcript and write-up" className="ml-auto flex shrink-0 items-center gap-1 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-0.5 hover:border-[var(--color-accent)]"><Plus size={11} />Another recording</button>
      </div>
      {error && <p role="alert" className="text-xs text-[var(--color-danger,#e5484d)]">{error}</p>}
      <NotebookBody key={cur} notebookId={cur} />
    </div>
  );
}

/** One recording's notebook: record or import, the transcript with speakers (tap a line to hear it), names, the to-dos as reminders, and "delete audio, keep notes". */
function NotebookBody({ notebookId }: { notebookId: string }) {
  const [nb, setNb] = useState<Notebook | null>(null);
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [audio, setAudio] = useState<string | null>(null);
  const [naming, setNaming] = useState<{ speaker: number; value: string } | null>(null);
  const [page, setPage] = useState<WavRecording | null>(null);
  const [elapsed, setElapsed] = useState(0);
  const [consent, setConsent] = useState(false);
  const [typed, setTyped] = useState("");
  const [edits, setEdits] = useState<Record<string, string>>({});
  /** The recording a standalone phone sent to its computer, and how it is getting on there. */
  const [sent, setSent] = useState<{ id: string; nb: Notebook | null } | null>(null);
  /** The to-do whose "send on" menu is open, with what it can be sent to. */
  const [sendOn, setSendOn] = useState<{ id: string; zones: Zone[]; autos: Trigger[]; zoneId: string; autoId: string; note: string | null } | null>(null);
  const player = useRef<HTMLAudioElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const photoRef = useRef<HTMLInputElement>(null);
  const fail = (e: unknown) => setError(plainError(e));
  /** Folded to its title line: it does this by itself once the write-up lands, so the board shows. */
  const [folded, setFolded] = useState(false);
  const [ask, askDialog] = useConfirmDelete();
  const was = useRef<Notebook["status"] | null>(null);
  useEffect(() => {
    // Folds when the write-up lands, and when a finished notebook is opened (it is first seen already ready).
    if (nb && nb.status === "ready" && (was.current === null || busy(was.current))) setFolded(true);
    was.current = nb?.status ?? null;
  }, [nb?.status]); // eslint-disable-line react-hooks/exhaustive-deps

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

  // A standalone phone has no whisper: it records here and its computer does the rest.
  const computer = phoneStandalone() ? (activeConnection() ?? listConnections()[0] ?? null) : null;
  useEffect(() => {
    if (!sent || !computer || sent.nb?.status === "ready" || sent.nb?.status === "failed") return;
    const t = window.setInterval(() => {
      void computerNotebook(computer, sent.id).then((n) => {
        setSent({ id: sent.id, nb: n });
        if (n.status === "ready") void api.syncNow().catch(() => {}); // the write-up is on the board there: bring it here
      }).catch(() => {});
    }, 3000);
    return () => window.clearInterval(t);
  }, [sent, computer]);

  const openSendOn = async (r: Reminder) => {
    if (sendOn?.id === r.id) { setSendOn(null); return; }
    try {
      const [zones, autos] = await Promise.all([api.listZones(), api.listTriggers()]);
      setSendOn({ id: r.id, zones, autos, zoneId: zones[0]?.id ?? "", autoId: autos[0]?.id ?? "", note: null });
    } catch (e) { fail(e); }
  };
  const makeSchedule = (r: Reminder) => {
    if (!sendOn) return;
    void api.scheduleReminder(r.id, sendOn.zoneId ? { zoneId: sendOn.zoneId } : {})
      .then((out) => setSendOn({ ...sendOn, note: `Scheduled for ${new Date(out.schedule.nextRunAt ?? r.dueAt).toLocaleString()}: ${out.schedule.name}` }))
      .catch((e) => setSendOn({ ...sendOn, note: plainError(e) }));
  };
  const runAutomation = (r: Reminder) => {
    if (!sendOn?.autoId) return;
    void api.runReminderAutomation(r.id, sendOn.autoId).then(() => setSendOn({ ...sendOn, note: "Started: see its history under Automations." })).catch((e) => setSendOn({ ...sendOn, note: plainError(e) }));
  };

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

  const replaces = async () => !nb?.segments.length || ask({ name: nb.title, action: "Replace", detail: "Replace this notebook's recording and transcript? The board keeps anything you added." });
  const record = async () => {
    setError(null);
    try { if (!localStorage.getItem(CONSENT_KEY)) { setConsent(true); return; } } catch { /* private window */ }
    if (!computer && !(await replaces())) return; // a phone adds a new recording on its computer: nothing is replaced
    try {
      if (recordsHere()) { setPage(await recordWav()); setNb(await api.startNotebookRecording(notebookId, null, true)); setSent(null); }
      else setNb(await api.startNotebookRecording(notebookId));
    } catch (e) { fail(e); }
  };
  const stop = async () => {
    try {
      if (page && computer) {
        const src = await page.stop();
        setPage(null);
        void api.stopNotebookRecording(notebookId).then(setNb).catch(() => {}); // this phone only noted the start
        setSent({ id: (await sendRecordingToComputer(computer, boardIdOf(nb), `${nb?.title ?? "Notebook"} (phone, ${new Date().toTimeString().slice(0, 5)})`, src)).id, nb: null });
      }
      else if (page) { const src = await page.stop(); setPage(null); setNb(await api.setNotebookAudio(notebookId, { src, name: "recording.wav" })); }
      else setNb(await api.stopNotebookRecording(notebookId));
    } catch (e) { setPage(null); fail(e); void api.stopNotebookRecording(notebookId).then(setNb).catch(() => {}); }
  };
  const importFile = async (f: File | undefined) => {
    if (!f || !(await replaces())) return;
    const fr = new FileReader();
    fr.onload = () => void api.setNotebookAudio(notebookId, { src: String(fr.result), name: f.name }).then(setNb).catch(fail);
    fr.readAsDataURL(f);
  };
  const addReading = () => {
    const text = typed.trim();
    if (!text) return;
    void api.addNotebookEntry(notebookId, { text }).then((n) => { setNb(n); setTyped(""); }).catch(fail);
  };
  const addPhoto = (f: File | undefined) => {
    if (!f) return;
    setError(null);
    void shrink(f).then((photo) => api.addNotebookEntry(notebookId, { photo, ...(typed.trim() ? { text: typed.trim() } : {}) })).then((n) => { setNb(n); setTyped(""); }).catch(fail);
  };
  /** Confirm a number read off a photo, as it is or as typed over it. */
  const confirm = (e: NotebookEntry) => {
    const t = edits[e.id]?.trim();
    void api.updateNotebookEntry(notebookId, e.id, t && t !== reading(e) ? { text: t } : { confirm: true }).then(setNb).catch(fail);
    setEdits(({ [e.id]: _, ...rest }) => rest);
  };
  const dropEntry = (e: NotebookEntry) => void api.deleteNotebookEntry(notebookId, e.id).then(setNb).catch(fail);
  const hear = (ms: number) => { const a = player.current; if (!a) return; a.currentTime = ms / 1000; void a.play().catch(() => {}); };
  const rename = () => {
    if (!naming) return;
    void api.updateNotebook(notebookId, { speakers: { [String(naming.speaker)]: naming.value.trim() } }).then(setNb).catch(fail);
    setNaming(null);
  };
  const dropAudio = async () => { if (await ask({ name: "the audio", detail: "The transcript, write-up, board and reminders stay." })) void api.deleteNotebookAudio(notebookId).then(setNb).catch(fail); };

  function boardIdOf(n: Notebook | null) { return n?.boardId ?? ""; }
  if (!nb) return <div className="pointer-events-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs shadow-md">{error ?? "Loading the notebook…"}</div>;
  const readings = nb.entries.filter((e) => e.state === "ok" && e.value !== null).sort((a, b) => (a.ms ?? Infinity) - (b.ms ?? Infinity) || a.at - b.at);
  const names = Array.from({ length: nb.speakerCount }, (_, i) => nb.speakers[String(i)] || `Speaker ${i + 1}`);
  return (
    <div role="group" aria-label="Notebook" className={`pointer-events-auto flex max-h-[60vh] w-80 max-w-full flex-col gap-2 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs shadow-md${folded ? " [&>*:nth-child(n+2)]:hidden" : ""}`}>
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium">{nb.title}</span>
        <button type="button" aria-expanded={!folded} aria-label={folded ? "Open the notebook" : "Fold the notebook"} title={folded ? "Open the notebook" : "Fold it away to see the board"} onClick={() => setFolded(!folded)} className="rounded p-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">{folded ? <ChevronDown size={14} /> : <ChevronUp size={14} />}</button>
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
        <input ref={fileRef} type="file" accept="audio/*,.wav" className="hidden" onChange={(e) => { void importFile(e.target.files?.[0]); e.target.value = ""; }} />
        {nb.hasAudio && !recording && (
          <>
            <button type="button" disabled={busy(nb.status)} onClick={() => void api.processNotebook(notebookId).then(setNb).catch(fail)} title="Transcribe and write up again" className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50"><RotateCw size={13} /></button>
            <button type="button" onClick={dropAudio} className="ml-auto flex items-center gap-1 rounded px-1.5 py-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger,#e5484d)]"><Trash2 size={12} />Delete audio, keep notes</button>
          </>
        )}
      </div>
      <div className="flex items-center gap-1.5" aria-label="Bench">
        <input value={typed} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") addReading(); }}
          placeholder="A reading, e.g. pH 7.2 or 14.3 V" aria-label="A reading" maxLength={200}
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-1 outline-none focus:border-[var(--color-accent)]" />
        <button type="button" disabled={!typed.trim()} onClick={addReading} title="Add the reading at this moment" className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] disabled:opacity-50"><Plus size={13} />Add</button>
        <button type="button" onClick={() => photoRef.current?.click()} title="Take or choose a photo; the number on it is read for you to check" className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)]"><Camera size={13} />Photo</button>
        <input ref={photoRef} type="file" accept="image/*" capture="environment" className="hidden" onChange={(e) => { addPhoto(e.target.files?.[0]); e.target.value = ""; }} />
      </div>
      {nb.entries.some((e) => e.state !== "ok") && (
        <section aria-label="To check" className="flex flex-col gap-1">
          <h4 className="font-medium">Read off the photos: check each</h4>
          {nb.entries.filter((e) => e.state !== "ok").map((e) => (
            <div key={e.id} className="flex items-center gap-1.5 rounded border border-[var(--color-border)] p-1">
              {e.photo && <Photo notebookId={notebookId} entryId={e.id} className="h-12 w-16 shrink-0 rounded object-cover" />}
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="text-[var(--color-text-muted)]">{when(e)}{e.state === "reading" ? " · reading the photo…" : ""}</span>
                {e.state === "failed" && <span className="text-[var(--color-danger,#e5484d)]">{e.note}</span>}
                {e.state !== "reading" && (
                  <input aria-label={`Reading at ${when(e)}`} value={edits[e.id] ?? reading(e)} placeholder="Type the reading" maxLength={200}
                    onChange={(ev) => setEdits({ ...edits, [e.id]: ev.target.value })} onKeyDown={(ev) => { ev.stopPropagation(); if (ev.key === "Enter") confirm(e); }}
                    className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 outline-none focus:border-[var(--color-accent)]" />
                )}
              </div>
              {e.state !== "reading" && <button type="button" onClick={() => confirm(e)} disabled={e.state === "failed" && !edits[e.id]?.trim()} title="Right: put it in the table" className="flex items-center gap-1 rounded bg-[var(--color-accent)] px-1.5 py-1 text-[var(--color-accent-text,#fff)] disabled:opacity-50"><Check size={12} />OK</button>}
              <button type="button" onClick={() => dropEntry(e)} title="Remove" aria-label="Remove" className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger,#e5484d)]"><X size={12} /></button>
            </div>
          ))}
        </section>
      )}
      {error && <p role="alert" className="text-[var(--color-danger,#e5484d)]">{error}</p>}
      {nb.error && <p className="text-[var(--color-danger,#e5484d)]">{nb.error}</p>}
      {sent && (
        <p role="status" aria-label="On your computer" className="rounded border border-[var(--color-border)] p-1.5">
          {sent.nb?.status === "ready" ? "Your computer has transcribed and written it up: the notes come to this board when it syncs."
            : sent.nb?.status === "failed" ? `Your computer could not finish: ${sent.nb.error ?? "see the notebook there"}`
            : `Sent to your computer. ${sent.nb ? `${STATUS[sent.nb.status]}${sent.nb.progress ? `: ${sent.nb.progress}` : ""}…` : "Starting…"}`}
        </p>
      )}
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
            <div key={r.id} className="flex flex-col gap-1">
              <label className="flex items-start gap-1.5 rounded border border-[var(--color-border)] px-1.5 py-1">
                <input type="checkbox" checked={r.done} onChange={(e) => void api.updateReminder(r.id, { done: e.target.checked }).catch(fail)} className="mt-0.5" />
                <span className="min-w-0 flex-1">
                  <span className={`block ${r.done ? "line-through text-[var(--color-text-muted)]" : ""}`}>{r.title}</span>
                  <span className="block text-[var(--color-text-muted)]">{r.body}</span>
                  {r.links.slice(-2).map((l, i) => <span key={i} className="block text-[var(--color-text-muted)]">{l.kind === "schedule" ? "Scheduled" : "Sent to"}: {l.name}</span>)}
                  {r.links.length > 2 && <span className="block text-[var(--color-text-muted)]">and {r.links.length - 2} earlier</span>}
                </span>
                <input type="datetime-local" aria-label={`When to remind: ${r.title}`} value={asLocal(r.dueAt)} onKeyDown={(e) => e.stopPropagation()}
                  onChange={(e) => { const t = new Date(e.target.value).getTime(); if (t) void api.updateReminder(r.id, { dueAt: t }).catch(fail); }}
                  className="w-36 shrink-0 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5" />
                <button type="button" onClick={(e) => { e.preventDefault(); void openSendOn(r); }} title="Make this a schedule, or run an automation" aria-label={`Send on: ${r.title}`} aria-expanded={sendOn?.id === r.id}
                  className="shrink-0 rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"><Send size={12} /></button>
              </label>
              {sendOn?.id === r.id && (
                <div role="group" aria-label="Send this to-do on" className="flex flex-col gap-1 rounded border border-[var(--color-border)] p-1.5">
                  <div className="flex items-center gap-1.5">
                    <select aria-label="Zone for the schedule" value={sendOn.zoneId} onChange={(e) => setSendOn({ ...sendOn, zoneId: e.target.value })} className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5">
                      {sendOn.zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
                    </select>
                    <button type="button" onClick={() => makeSchedule(r)} title="A scheduled run at the reminder's time, with this to-do as the prompt" className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)]">Make this a schedule</button>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <select aria-label="Automation to run" value={sendOn.autoId} onChange={(e) => setSendOn({ ...sendOn, autoId: e.target.value })} className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5">
                      {sendOn.autos.length === 0 && <option value="">No automations yet</option>}
                      {sendOn.autos.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                    </select>
                    <button type="button" disabled={!sendOn.autoId} onClick={() => runAutomation(r)} title="Run it now, passing this to-do's text" className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)] disabled:opacity-50">Run an automation</button>
                  </div>
                  {sendOn.note && <p role="status" className="text-[var(--color-text-muted)]">{sendOn.note}</p>}
                </div>
              )}
            </div>
          ))}
        </section>
      )}
      {readings.length > 0 && (
        <section aria-label="Readings" className="flex flex-col gap-0.5">
          <div className="flex items-center gap-1">
            <h4 className="flex-1 font-medium">Readings</h4>
            <button type="button" disabled={busy(nb.status) || recording} onClick={() => void api.processNotebook(notebookId, true).then(setNb).catch(fail)} title="Write it up with these readings" className="flex items-center gap-1 rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50"><FileText size={12} />{nb.summary ? "Write up again" : "Write up"}</button>
          </div>
          <table className="w-full tabular-nums">
            <tbody>
              {readings.map((e) => (
                <tr key={e.id} onClick={() => { if (audio && e.ms !== null) hear(e.ms); }} title={audio && e.ms !== null ? "Hear this moment" : undefined} className={audio && e.ms !== null ? "cursor-pointer hover:bg-[var(--color-panel-hover)]" : ""}>
                  <td className="w-12 px-1 text-[var(--color-text-muted)]">{when(e)}</td>
                  <td className="px-1">{e.label || "-"}</td>
                  <td className="px-1 text-right font-medium">{e.value} {e.unit}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {nb.timeline.length > 0 && (
        <section aria-label="Transcript" className="flex flex-col gap-0.5">
          <h4 className="font-medium">{nb.lines.length ? "Transcript" : "Timeline"}</h4>
          {nb.timeline.map((m, i) => {
            if (m.kind === "line") return (
              <button key={i} type="button" disabled={!audio} onClick={() => hear(m.ms)} title={audio ? "Hear this moment" : undefined}
                className="flex gap-1.5 rounded px-1 py-0.5 text-left hover:bg-[var(--color-panel-hover)] disabled:cursor-default disabled:hover:bg-transparent">
                <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">{clock(m.ms)}</span>
                <span className="min-w-0"><span className="font-medium"><span className={`mr-1 inline-block h-2 w-2 rounded-full ${DOTS[m.speaker % DOTS.length]}`} />{m.name}:</span> {m.text}</span>
              </button>
            );
            const e = nb.entries.find((x) => x.id === m.id);
            if (!e) return null;
            const playable = !!audio && e.ms !== null;
            return (
              <div key={e.id} className="group flex items-center gap-1.5 rounded px-1 py-0.5 hover:bg-[var(--color-panel-hover)]">
                <button type="button" disabled={!playable} onClick={() => hear(e.ms ?? 0)} title={playable ? "Hear this moment" : undefined} className="flex min-w-0 flex-1 items-center gap-1.5 text-left disabled:cursor-default">
                  <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">{when(e)}</span>
                  {e.photo ? <Photo notebookId={notebookId} entryId={e.id} className="h-10 w-14 shrink-0 rounded object-cover" /> : <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1">Reading</span>}
                  <span className={`min-w-0 truncate ${e.state === "ok" ? "font-medium" : "text-[var(--color-text-muted)]"}`}>{e.state === "ok" ? reading(e) : e.state === "reading" ? "reading the photo…" : "to check"}</span>
                </button>
                <button type="button" onClick={() => dropEntry(e)} title="Remove" aria-label="Remove" className="rounded p-0.5 text-[var(--color-text-muted)] opacity-0 hover:text-[var(--color-danger,#e5484d)] group-hover:opacity-100 focus:opacity-100"><X size={11} /></button>
              </div>
            );
          })}
        </section>
      )}
      {askDialog}
    </div>
  );
}

const DOTS = ["bg-sky-500", "bg-amber-500", "bg-emerald-500", "bg-fuchsia-500", "bg-rose-500", "bg-indigo-500"];
