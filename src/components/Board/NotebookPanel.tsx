import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Camera, Check, Circle, FileAudio, FileText, Mic, PanelLeft, PanelRight, Pencil, Plus, RotateCw, Send, Square, Trash2, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { plainError } from "@/lib/errors";
import { isRemote } from "@/lib/remote/transport";
import { isPhoneApp, phoneStandalone } from "@/lib/remote/phone";
import { activeConnection, listConnections } from "@/lib/remote/connections";
import { computerNotebook } from "@/lib/computerNotebook";
import { useApp } from "@/store/app";
import { setSent, startPageRec, stopRec, usePageRecs } from "@/lib/notebookRec";
import type { Notebook, NotebookEntry, Reminder, Trigger, Zone } from "@/lib/types";
import { usePoll } from "@/lib/usePoll";

const clock = (ms: number) => { const s = Math.floor(ms / 1000); return s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
// `LOCAL_STT_PROVIDER`, not imported: that would pull the settings page into the board.
const LOCAL_STT_PROVIDER = "__local__";
const STATUS: Record<Notebook["status"], string> = { new: "Record, or bring in an audio file.", recording: "Recording", transcribing: "Transcribing", summarising: "Writing it up", ready: "Ready", failed: "Failed" };
const busy = (s: Notebook["status"]) => s === "transcribing" || s === "summarising";
/** A phone or a browser records in the page; the computer's window records with the computer's microphone. */
const recordsHere = () => isRemote() || isPhoneApp();
const asLocal = (ms: number) => { const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60000); return d.toISOString().slice(0, 16); };
const CONSENT_KEY = "mz.notebook.consentShown";
/** Nothing to transcribe with yet, rather than a failure (`transcriber` in notebook.rs). */
export const noTranscriber = (error: string) => /speech model first|notebookSttModel/.test(error);
/** No transcriber set up, as `transcriber()` in notebook.rs would find. When that cannot be told, say nothing. */
async function nothingTranscribes(): Promise<boolean> {
  const s = useApp.getState().appSettings;
  const provider = s.notebookSttProviderId || LOCAL_STT_PROVIDER;
  const picked = !!(s.notebookSttModel || (s.sttProviderId === provider && s.sttModel));
  if (provider !== LOCAL_STT_PROVIDER) return !picked;
  if (isPhoneApp()) return true; // no whisper on a phone
  return !picked && !(await api.localSttStatus().then((x) => x.models.some((m) => m.installed), () => true));
}
const openVoiceSettings = () => { const s = useApp.getState(); s.setSettingsTab("voice"); s.openSettings(); };
/** When an entry was added: its moment in the recording, else the clock time. */
const when = (e: NotebookEntry) => (e.ms !== null ? clock(e.ms) : new Date(e.at).toTimeString().slice(0, 5));
/** "1:05" or "1:02:05" as ms; null when it is not a time. */
export const parseClock = (t: string): number | null => {
  const m = /^\s*(?:(\d+):)?(\d{1,2}):(\d{2})\s*$/.exec(t);
  return m ? (Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3])) * 1000 : null;
};
const reading = (e: NotebookEntry) => [e.label, e.value ?? "", e.unit].filter((x) => x !== "").join(" ");
/** Typed words with no number. */
const isNote = (e: NotebookEntry) => e.state === "ok" && e.value === null && !e.photo && !!e.text;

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
/** An entry's photo, fetched once and kept while among the last 40. */
export function photoOf(notebookId: string, entryId: string): Promise<string> {
  let p = photos.get(entryId);
  if (!p) { p = api.getNotebookPhoto(notebookId, entryId).then((r) => r.src); photos.set(entryId, p); p.catch(() => photos.delete(entryId)); if (photos.size > 40) photos.delete(photos.keys().next().value!); }
  return p;
}
/** A photo; a press shows it large, to check the number by. */
function Photo({ notebookId, entryId, className }: { notebookId: string; entryId: string; className: string }) {
  const [src, setSrc] = useState<string | null>(null), [large, setLarge] = useState(false);
  useEffect(() => {
    let on = true;
    photoOf(notebookId, entryId).then((s) => { if (on) setSrc(s); }).catch(() => {});
    return () => { on = false; };
  }, [notebookId, entryId]);
  if (!src) return <span className={`${className} bg-[var(--color-panel-hover)]`} />;
  return (
    <>
      <button type="button" onClick={() => setLarge(true)} title="See it large" aria-label="See the photo large" className="shrink-0 cursor-zoom-in"><img src={src} alt="Bench photo" className={className} /></button>
      {large && <Modal onClose={() => setLarge(false)} header={<ModalTitle>Photo</ModalTitle>} size="dialog" className="max-w-[92vw] overflow-hidden"><img src={src} alt="Bench photo" className="m-auto max-h-[78vh] max-w-full object-contain" /></Modal>}
    </>
  );
}

const COMPUTER = () => (phoneStandalone() ? (activeConnection() ?? listConnections()[0] ?? null) : null);
/** Whether it records now, in this page or anywhere. One stopped here whose save failed does not, though the computer has not heard so. */
const isRec = (n: Notebook, recs: ReturnType<typeof usePageRecs>) => !!recs.get(n.id)?.rec || (n.status === "recording" && !recs.get(n.id)?.src);

/** How long it has recorded, a tick at a time. */
function Elapsed({ from }: { from: number | null }) {
  const [t0] = useState(() => from ?? Date.now()), [now, setNow] = useState(Date.now);
  usePoll(() => setNow(Date.now()), 500);
  return <span className="tabular-nums">{clock(Math.max(0, now - (from ?? t0)))}</span>;
}

export interface NotebookHost {
  boardId: string; notebookId: string;
  /** the panel is out, and its side of the board */
  out: boolean; side: "left" | "right";
  onOut: (out: boolean) => void; onSide: (side: "left" | "right") => void;
  /** where it may go (the board's controls' own px): clear of the bars, the tools and the zoom pad */
  top: number; bottom: number; edge: number;
  /** the board's width is all its own: no side to choose */
  full: boolean;
  /** the board's panels show (not presenting, nor all put away): the handle to bring this one back does too */
  chrome: boolean;
  /** the board's fold button: at its edge while this is away, the last of the header's buttons while it is out */
  handle: (open: boolean, onToggle: () => void, className: string) => ReactNode;
  say: (m: string) => void;
}

/**
 * A board's notebooks, in a panel of its own at a side of the board: put away by its handle as the other panels are, and
 * dragged by its top to the other side. Away, a recording still shows at the board's corner, with Stop.
 */
export function NotebookPanel({ boardId, notebookId, out, side, onOut, onSide, top, bottom, edge, full, chrome, handle, say }: NotebookHost) {
  const [all, setAll] = useState<Notebook[]>([]);
  const [cur, setCur] = useState(notebookId);
  const [error, setError] = useState<string | null>(null);
  const [opened, setOpened] = useState(out); // what was typed in it is there when it comes back
  if (out && !opened) setOpened(true);
  const recs = usePageRecs();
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
    void api.createNotebook({ boardId, new: true }).then((n) => { setAll((l) => [...l.filter((x) => x.id !== n.id), n]); setCur(n.id); }).catch((e) => setError(plainError(e)));
  };
  // Dragged by its top: it follows, and stays on the side it is let go nearest.
  const box = useRef<HTMLElement>(null), drag = useRef<{ x: number; /** screen px to one of the panel's: the controls may be drawn larger */ k: number } | null>(null);
  const [dx, setDx] = useState(0);
  useEffect(() => { box.current?.querySelector('[role="tab"][aria-selected="true"]')?.scrollIntoView({ block: "nearest" }); }, [cur, all.length, out]);
  const drop = (x: number | null) => {
    const d = drag.current, b = box.current?.getBoundingClientRect(), p = box.current?.closest("[data-board-tab]")?.getBoundingClientRect();
    drag.current = null; setDx(0);
    if (!d || x === null || !b || !p || Math.abs(x - d.x) < 8) return;
    const to = b.left + b.width / 2 < p.left + p.width / 2 ? "left" : "right";
    if (to !== side) onSide(to);
  };
  const at = side === "left" ? { left: edge } : { right: edge };
  const live = all.filter((n) => isRec(n, recs) || busy(n.status) || recs.get(n.id)?.src);
  const show = (id: string) => { setCur(id); onOut(true); };
  return (
    <>
      {!out && chrome && !(full && live.length) /* on a phone the recording's own button opens it */ && handle(false, () => onOut(true), `${side === "left" ? "left-0" : "right-0"}`)}
      {!out && live.length > 0 && (
        <div className="pointer-events-none absolute right-2 z-30 flex flex-col items-end gap-1" style={{ top: full && chrome ? top - 14 : 8 }}>
          {live.map((n) => { const pr = recs.get(n.id), on = isRec(n, recs); return (
            <div key={n.id} role="group" aria-label="Recording now" className="mz-board-bar pointer-events-auto flex items-center gap-0.5 mz-ink rounded-2xl bg-[var(--color-panel)] text-xs">
              <button type="button" onClick={() => show(n.id)} title={`${n.title}: open the notebook`} className="gap-1.5 rounded-lg px-2 hover:bg-[var(--color-panel-hover)]">
                {on ? <><span className="h-2.5 w-2.5 shrink-0 animate-pulse rounded-full bg-[var(--color-danger,#e5484d)]" /><span className="font-medium">Recording</span><Elapsed from={n.recStartedAt} /></>
                  : pr?.error ? <span className="text-[var(--color-danger-ink,#e5484d)]">Not saved yet</span>
                  : <span role="status" className="text-[var(--color-text-muted)]">{STATUS[n.status]}…</span>}
              </button>
              {on && <button type="button" aria-label="Stop recording" onClick={() => void stopRec(n, COMPUTER()).then(() => void reload()).catch((e) => say(plainError(e)))}
                className="gap-1 rounded-lg bg-[var(--color-danger,#e5484d)] px-2 font-medium text-white"><Square fill="currentColor" className="!h-3 !w-3" />Stop</button>}
            </div>
          ); })}
        </div>
      )}
      {opened && (
        <div hidden={!out} style={{ top, bottom, ...(full ? { left: edge, right: edge } : at), transform: dx ? `translateX(${dx}px)` : undefined }} className="pointer-events-none absolute z-20" /* under the bars, so their More opens over it */>
        <div className="flex max-h-full">
          <aside ref={box} aria-label="Notebook" onKeyDown={(e) => { if (e.currentTarget.contains(e.target as Node)) e.stopPropagation(); /* its "Replace?" is drawn elsewhere: Escape still reaches that */ }}
            className={`pointer-events-auto flex max-h-full min-h-0 flex-col mz-ink rounded-2xl bg-[var(--color-panel)] text-xs ${full ? "w-full" : "w-80"}`}>
            <header className={`flex shrink-0 items-center gap-1 border-b border-[var(--color-border)] py-1 pl-3 pr-1 ${full ? "" : "cursor-grab touch-none select-none active:cursor-grabbing"}`} title={full ? undefined : "Drag to the other side of the board"}
              onPointerDown={(e) => { if (full || (e.target as HTMLElement).closest("button")) return; e.currentTarget.setPointerCapture(e.pointerId); const b = box.current!; drag.current = { x: e.clientX, k: b.getBoundingClientRect().width / b.offsetWidth }; }}
              onPointerMove={(e) => { const d = drag.current; if (d) setDx((e.clientX - d.x) / d.k); }}
              onPointerUp={(e) => drop(e.clientX)} onPointerCancel={() => drop(null)}>
              <h3 className="min-w-0 flex-1 truncate font-medium">Notebook</h3>
              <button type="button" onClick={another} title="Another recording on this board" className={HEAD}><Plus size={14} />New</button>
              {!full && <button type="button" aria-label={side === "left" ? "Move to the right" : "Move to the left"} title={side === "left" ? "Move to the right" : "Move to the left"} onClick={() => onSide(side === "left" ? "right" : "left")} className={HEAD}>{side === "left" ? <PanelRight size={14} /> : <PanelLeft size={14} />}</button>}
              {out && handle(true, () => onOut(false), `${HEAD} !opacity-100`)}
            </header>
            {all.length > 1 && (
              <div role="tablist" aria-label="Recordings on this board" aria-orientation="vertical" className="flex max-h-40 shrink-0 flex-col overflow-y-auto border-b border-[var(--color-border)] p-1">
                {all.map((n) => { const on = isRec(n, recs); return (
                  <button key={n.id} role="tab" aria-selected={n.id === cur} type="button" onClick={() => setCur(n.id)} title={n.title}
                    className={`flex shrink-0 items-center gap-2 rounded-md px-2 py-1 text-left coarse:min-h-9 ${n.id === cur ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}>
                    <span className={`h-2 w-2 shrink-0 rounded-full ${on ? "animate-pulse bg-[var(--color-danger,#e5484d)]" : n.status === "failed" ? "bg-[var(--color-danger,#e5484d)]" : n.status === "new" ? "border border-current" : "bg-current"}`} />
                    <span className="min-w-0 flex-1 truncate">{n.title}</span>
                    <span className="shrink-0 tabular-nums">{on ? <Elapsed from={n.recStartedAt} /> : busy(n.status) ? `${STATUS[n.status]}…` : n.status === "new" ? "Empty" : n.status === "failed" ? "Failed" : clock(n.audioMs)}</span>
                  </button>
                ); })}
              </div>
            )}
            {error && <p role="alert" className="px-3 pt-2 text-[var(--color-danger-ink,#e5484d)]">{error}</p>}
            <NotebookBody key={cur} notebookId={cur} out={out} only={all.length < 2} onSee={full ? () => onOut(false) : undefined} />
          </aside>
        </div>
        </div>
      )}
    </>
  );
}
const HEAD = "flex h-7 min-w-7 shrink-0 items-center justify-center gap-1 rounded-md px-1.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:h-9 coarse:min-w-9";

/** One recording's notebook: record or import, the transcript with speakers (tap a line to hear it), names, the to-dos as reminders, and "delete audio, keep notes". */
function NotebookBody({ notebookId, out, only, onSee }: { /** the panel lies over the write-up: out of its way */ onSee?: () => void; notebookId: string; /** the panel is in sight */ out: boolean; /** the one recording: the list above does not name it */ only: boolean }) {
  const [nb, setNb] = useState<Notebook | null>(null);
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [audio, setAudio] = useState<string | null>(null);
  const [naming, setNaming] = useState<{ speaker: number; value: string } | null>(null);
  const recs = usePageRecs(), mine = recs.get(notebookId), sent = mine?.sent ?? null;
  const [consent, setConsent] = useState(false);
  const [unheard, setUnheard] = useState(false);
  const [typed, setTyped] = useState("");
  const [editing, setEditing] = useState<{ id: string; time: string; label: string; value: string; unit: string } | null>(null);
  const [edits, setEdits] = useState<Record<string, string>>({});
  /** The to-do whose "send on" menu is open, with what it can be sent to. */
  const [sendOn, setSendOn] = useState<{ id: string; zones: Zone[]; autos: Trigger[]; zoneId: string; autoId: string; note: string | null } | null>(null);
  const player = useRef<HTMLAudioElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const photoRef = useRef<HTMLInputElement>(null);
  const fail = (e: unknown) => setError(plainError(e));
  const [ask, askDialog] = useConfirmDelete();
  useEffect(() => { if (!out) player.current?.pause(); }, [out]); // nothing plays that cannot be seen to be stopped

  const load = useCallback(() => api.getNotebook(notebookId).then(setNb).catch(fail), [notebookId]);
  const loadReminders = useCallback(() => api.listReminders({ notebookId }).then(setReminders).catch(fail), [notebookId]);
  useEffect(() => {
    void load(); void loadReminders();
    const offs = [
      api.onNotebooksChanged((e) => { if (e.id === notebookId) { void load(); void loadReminders(); } }), // a speaker's new name is in the to-dos too
      api.onRemindersChanged(() => void loadReminders()),
    ];
    return () => { offs.forEach((p) => void p.then((off) => off())); };
  }, [notebookId, load, loadReminders]);

  // A standalone phone has no whisper: it records here and its computer does the rest.
  const computer = COMPUTER();
  useEffect(() => {
    if (!sent || !computer || sent.nb?.status === "ready" || sent.nb?.status === "failed") return;
    const t = window.setInterval(() => {
      void computerNotebook(computer, sent.id).then((n) => {
        setSent(notebookId, { id: sent.id, nb: n });
        if (n.status === "ready") void api.syncNow().catch(() => {}); // the write-up is on the board there: bring it here
      }).catch(() => {});
    }, 3000);
    return () => window.clearInterval(t);
  }, [sent, computer, notebookId]);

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

  const recording = !!nb && isRec(nb, recs);

  // A recording not transcribed yet is one to lose too.
  const holds = !!nb && (nb.hasAudio || nb.segments.length > 0);
  const replaces = async () => !nb || !holds || ask({ name: nb.title, action: "Replace", detail: `Replace this notebook's recording${nb.segments.length ? " and transcript" : ""}? Your additions stay. To keep it, press New for another recording.` });
  const record = async (anyway = false) => {
    setError(null);
    try { if (!localStorage.getItem(CONSENT_KEY)) { setConsent(true); return; } } catch { /* private window */ }
    // Said before, never in the way: "Record anyway" is beside it. A phone's computer transcribes, and can't be asked from here.
    if (!anyway && !computer && (await nothingTranscribes())) { setUnheard(true); return; }
    setUnheard(false);
    if (!computer && !(await replaces())) return; // a phone adds a new recording on its computer: nothing is replaced
    try {
      if (recordsHere()) setNb(await startPageRec(notebookId));
      else setNb(await api.startNotebookRecording(notebookId));
    } catch (e) { fail(e); }
  };
  const stop = async () => { if (nb) await stopRec(nb, computer).then(setNb).catch(fail); };
  const importFile = async (f: File | undefined) => {
    if (!f || !(await replaces())) return;
    const fr = new FileReader();
    fr.onload = () => void api.setNotebookAudio(notebookId, { src: String(fr.result), name: f.name }).then(setNb).catch(fail);
    fr.readAsDataURL(f);
  };
  const addReading = () => {
    const text = typed.trim();
    if (!text) return;
    setError(null);
    void api.addNotebookEntry(notebookId, { text }).then((n) => { setNb(n); setTyped(""); }).catch(fail);
  };
  const addPhoto = (f: File | undefined) => {
    if (!f) return;
    setError(null);
    void shrink(f).then((photo) => api.addNotebookEntry(notebookId, { photo, takenAt: f.lastModified, ...(typed.trim() ? { text: typed.trim() } : {}) })).then((n) => { setNb(n); setTyped(""); }).catch(fail);
  };
  /** Confirm a number read off a photo, as it is or as typed over it. */
  const confirm = (e: NotebookEntry) => {
    const t = edits[e.id]?.trim();
    void api.updateNotebookEntry(notebookId, e.id, t && t !== reading(e) ? { text: t } : { confirm: true }).then(setNb).catch(fail);
    setEdits(({ [e.id]: _, ...rest }) => rest);
  };
  const startEdit = (e: NotebookEntry) => setEditing({ id: e.id, time: e.ms !== null ? clock(e.ms) : "", label: e.label, value: String(e.value ?? ""), unit: e.unit });
  const saveEdit = () => {
    if (!editing) return;
    const ms = parseClock(editing.time), value = Number(editing.value.replace(",", "."));
    if (editing.value.trim() === "" || !Number.isFinite(value)) { setError("A reading needs a number."); return; }
    if (editing.time.trim() && ms === null) { setError("Write the time as 1:05 (minutes and seconds)."); return; }
    setError(null);
    void api.updateNotebookEntry(notebookId, editing.id, { label: editing.label, value, unit: editing.unit, ...(ms !== null ? { ms } : { clearMs: true }) }).then((n) => { setNb(n); setEditing(null); }).catch(fail);
  };
  const dropEntry = (e: NotebookEntry) => void api.deleteNotebookEntry(notebookId, e.id).then(setNb).catch(fail);
  const hear = (ms: number) => { const a = player.current; if (!a) return; a.currentTime = ms / 1000; void a.play().catch(() => {}); };
  const rename = () => {
    if (!naming) return;
    void api.updateNotebook(notebookId, { speakers: { [String(naming.speaker)]: naming.value.trim() } }).then(setNb).catch(fail);
    setNaming(null);
  };
  const dropAudio = async () => { if (await ask({ name: "the audio", detail: "The transcript, write-up, board and reminders stay." })) void api.deleteNotebookAudio(notebookId).then(setNb).catch(fail); };

  if (!nb) return <div className="p-3 text-[var(--color-text-muted)]">{error ?? "Loading the notebook…"}</div>;
  const readings = nb.entries.filter((e) => e.state === "ok" && e.value !== null).sort((a, b) => (a.ms ?? Infinity) - (b.ms ?? Infinity) || a.at - b.at);
  const names = Array.from({ length: nb.speakerCount }, (_, i) => nb.speakers[String(i)] || `Speaker ${i + 1}`);
  return (
    <div className="flex min-h-0 flex-col gap-2.5 overflow-y-auto p-3">
      <div className="flex items-center gap-2">
        {only && <span className="min-w-0 flex-1 truncate" title={nb.title}>{nb.title}</span>}
        {recording
          ? <span role="status" className="flex shrink-0 items-center gap-1.5 rounded-full bg-[var(--color-danger,#e5484d)] px-2 py-0.5 text-white"><Circle size={8} fill="currentColor" className="animate-pulse" />Recording <Elapsed from={nb.recStartedAt} /></span>
          : nb.status !== "new" && <span role="status" className="shrink-0 text-[var(--color-text-muted)]">{mine?.src ? "Not saved yet" : nb.error && noTranscriber(nb.error) ? "Not transcribed" : STATUS[nb.status]}{nb.progress ? `: ${nb.progress}` : ""}{busy(nb.status) ? "…" : ""}</span>}
      </div>
      {consent && (
        <div role="alertdialog" aria-label="Ask first" className="flex flex-col gap-1.5 rounded border border-[var(--color-border)] p-2">
          <p>Ask everyone before recording them. A red badge shows while recording.</p>
          <div className="flex gap-1.5">
            <button type="button" onClick={() => { try { localStorage.setItem(CONSENT_KEY, "1"); } catch { /* private window */ } setConsent(false); void record(); }} className="rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)] coarse:min-h-11">Everyone agreed, record</button>
            <button type="button" onClick={() => setConsent(false)} className="rounded border border-[var(--color-border)] px-2 py-0.5 coarse:min-h-11">Not now</button>
          </div>
        </div>
      )}
      {unheard && !recording && (
        <div role="alert" className="flex flex-col items-start gap-1.5 rounded-md border border-[var(--color-border)] p-2">
          <p>Nothing here can turn speech into words yet: transcription is not set up. A recording is still kept, to transcribe later.</p>
          <div className="flex flex-wrap gap-1.5">
            <button type="button" onClick={openVoiceSettings} className="rounded bg-[var(--color-accent-fill)] px-2 py-1 text-[var(--color-on-accent)] coarse:min-h-11">Set up transcription</button>
            <button type="button" onClick={() => void record(true)} className="rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] coarse:min-h-11">Record anyway</button>
          </div>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-1.5">
        {recording
          ? <button type="button" onClick={() => void stop()} className="flex items-center gap-1 rounded bg-[var(--color-danger,#e5484d)] px-2 py-1 text-white coarse:min-h-11"><Square size={12} fill="currentColor" />Stop</button>
          : <button type="button" disabled={busy(nb.status) || !!mine?.src} onClick={() => void record()} className={`flex items-center gap-1 rounded px-2 py-1 disabled:opacity-50 coarse:min-h-11 ${holds ? "border border-[var(--color-border)] hover:border-[var(--color-accent)]" : "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]"}`}><Mic size={13} />Record</button>}
        <button type="button" disabled={recording || busy(nb.status) || !!mine?.src} onClick={() => fileRef.current?.click()} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] disabled:opacity-50 coarse:min-h-11"><FileAudio size={13} />Audio file…</button>
        <input ref={fileRef} type="file" accept="audio/*,.wav" className="hidden" onChange={(e) => { void importFile(e.target.files?.[0]); e.target.value = ""; }} />
        {nb.hasAudio && !recording && (
          <>
            <button type="button" disabled={busy(nb.status)} onClick={() => void api.processNotebook(notebookId).then(setNb).catch(fail)} title="Transcribe and write up again" className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50 coarse:min-h-11 coarse:min-w-11"><RotateCw size={13} /></button>
            <button type="button" onClick={dropAudio} aria-label="Delete audio" title="Delete the audio; the transcript and notes stay" className="ml-auto flex items-center justify-center rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink,#e5484d)] coarse:min-h-11 coarse:min-w-11"><Trash2 size={13} /></button>
          </>
        )}
      </div>
      {recording && (nb.liveWords || mine?.live) ? (
        <p aria-label="Live words" title="A preview: the transcript after Stop replaces it" className="max-h-24 overflow-y-auto rounded-md bg-[var(--color-panel)] px-2 py-1.5 text-[var(--color-text-muted)]"><span className="mr-1.5 text-2xs font-medium text-[var(--color-danger-ink,#e5484d)]">Live</span>{nb.liveWords || mine?.live}</p>
      ) : recording && (nb.liveNote || mine?.liveNote) ? (
        <p className="text-[var(--color-text-muted)]">{nb.liveNote || mine?.liveNote}</p>
      ) : null}
      <div className="flex items-stretch gap-1.5" aria-label="Bench">
        <input value={typed} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") addReading(); }}
          placeholder="Reading or note" aria-label="A reading or a note" title="A reading, like pH 7.2, or a note" maxLength={200}
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-1 outline-none focus:border-[var(--color-accent)] coarse:min-h-11" />
        <button type="button" disabled={!typed.trim()} onClick={addReading} title="Add it at this moment" className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] disabled:opacity-50 coarse:min-h-11"><Plus size={13} />Add</button>
        <button type="button" onClick={() => photoRef.current?.click()} title="Take or choose a photo; you check the number read" className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] coarse:min-h-11"><Camera size={13} />Photo</button>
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
                {e.state === "failed" && <span className="text-[var(--color-danger-ink,#e5484d)]">{e.note}</span>}
                {e.state !== "reading" && (
                  <input aria-label={`Reading at ${when(e)}`} value={edits[e.id] ?? reading(e)} placeholder="Type the reading" maxLength={200}
                    onChange={(ev) => setEdits({ ...edits, [e.id]: ev.target.value })} onKeyDown={(ev) => { ev.stopPropagation(); if (ev.key === "Enter") confirm(e); }}
                    className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 outline-none focus:border-[var(--color-accent)] coarse:min-h-11" />
                )}
              </div>
              {e.state !== "reading" && <button type="button" onClick={() => confirm(e)} disabled={e.state === "failed" && !edits[e.id]?.trim()} title="Right: put it in the table" className="flex items-center gap-1 rounded bg-[var(--color-accent-fill)] px-1.5 py-1 text-[var(--color-on-accent)] disabled:opacity-50 coarse:min-h-11"><Check size={12} />OK</button>}
              <button type="button" onClick={() => dropEntry(e)} title="Remove" aria-label="Remove" className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink,#e5484d)] coarse:min-h-11 coarse:min-w-11"><X size={12} /></button>
            </div>
          ))}
        </section>
      )}
      {error && <p role="alert" className="text-[var(--color-danger-ink,#e5484d)]">{error}</p>}
      {mine?.error && (
        <div role="alert" className="flex items-center gap-2 text-[var(--color-danger-ink,#e5484d)]"><span className="min-w-0 flex-1">The recording is kept here but not saved yet: {mine.error}</span>
          <button type="button" onClick={() => void stop()} className="shrink-0 rounded border border-current px-2 py-1 coarse:min-h-11">Try again</button></div>
      )}
      {nb.error && (
        <div role="alert" className="flex flex-col items-start gap-1.5">
          {noTranscriber(nb.error)
            ? <p>The recording is kept. To turn it into words, {recordsHere() ? "choose a provider in Settings (or download a speech model in the app on your computer)" : "download a speech model or choose a provider in Settings"}, then try again.</p>
            : <p className="text-[var(--color-danger-ink,#e5484d)]">{nb.error}</p>}
          <div className="flex flex-wrap gap-1.5">
            {noTranscriber(nb.error) && <button type="button" onClick={openVoiceSettings} className="rounded bg-[var(--color-accent-fill)] px-2 py-1 text-[var(--color-on-accent)] coarse:min-h-11">Set up transcription</button>}
            {nb.hasAudio && !busy(nb.status) && !recording && <button type="button" onClick={() => void api.processNotebook(notebookId).then(setNb).catch(fail)} className="rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] coarse:min-h-11">Try again</button>}
          </div>
        </div>
      )}
      {sent && (
        <p role="status" aria-label="On your computer" className="rounded border border-[var(--color-border)] p-1.5">
          {sent.nb?.status === "ready" ? "Transcribed and written up on your computer. Notes arrive here on sync."
            : sent.nb?.status === "failed" ? `Your computer could not finish: ${sent.nb.error ?? "see the notebook there"}`
            : `Sent to your computer. ${sent.nb ? `${STATUS[sent.nb.status]}${sent.nb.progress ? `: ${sent.nb.progress}` : ""}…` : "Starting…"}`}
        </p>
      )}
      {onSee && nb.summary && nb.status === "ready" && !recording && <button type="button" onClick={onSee} className="flex items-center justify-center gap-1 rounded bg-[var(--color-accent-fill)] px-2 py-1 text-[var(--color-on-accent)] coarse:min-h-11"><FileText size={13} />See the write-up</button>}
      {audio && <audio ref={player} controls src={audio} className="h-8 w-full shrink-0" aria-label="The recording" />}
      {nb.audioMs > 0 && !nb.hasAudio && <p className="text-[var(--color-text-muted)]">The audio was deleted; the notes stay.</p>}
      {names.length > 0 && (
        <div className="flex flex-wrap items-center gap-1" aria-label="Speakers">
          <span className="text-[var(--color-text-muted)]">Speakers:</span>
          {names.map((n, i) => naming?.speaker === i
            ? <input key={i} autoFocus aria-label={`Name for ${n}`} value={naming.value} maxLength={60} onChange={(e) => setNaming({ speaker: i, value: e.target.value })}
                onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") rename(); if (e.key === "Escape") setNaming(null); }} onBlur={rename}
                className="w-28 rounded border border-[var(--color-accent)] bg-[var(--color-bg)] px-1 py-0.5 outline-none coarse:min-h-11" />
            : <button key={i} type="button" title="Name this speaker everywhere" onClick={() => setNaming({ speaker: i, value: nb.speakers[String(i)] ?? "" })}
                className="flex items-center gap-1 rounded-full border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)] coarse:min-h-11"><span className={`h-2 w-2 rounded-full ${DOTS[i % DOTS.length]}`} />{n}<Pencil size={10} /></button>)}
        </div>
      )}
      {reminders.length > 0 && (
        <section aria-label="To-dos" className="flex flex-col gap-1">
          <h4 className="font-medium">To-dos (reminders)</h4>
          {reminders.map((r) => (
            <div key={r.id} className="flex flex-col gap-1">
              <label className="flex items-start gap-1.5 rounded border border-[var(--color-border)] px-1.5 py-1 coarse:min-h-11">
                <input type="checkbox" checked={r.done} onChange={(e) => void api.updateReminder(r.id, { done: e.target.checked }).catch(fail)} className="mt-0.5" />
                <span className="min-w-0 flex-1">
                  <span className={`block ${r.done ? "line-through text-[var(--color-text-muted)]" : ""}`}>{r.title}</span>
                  {r.links.slice(-2).map((l, i) => <span key={i} className="block text-[var(--color-text-muted)]">{l.kind === "schedule" ? "Scheduled" : "Sent to"}: {l.name}</span>)}
                  {r.links.length > 2 && <span className="block text-[var(--color-text-muted)]">and {r.links.length - 2} earlier</span>}
                  <span className="mt-0.5 flex flex-wrap items-center gap-x-2">
                  <span className="min-w-0 truncate text-[var(--color-text-muted)]">{r.body.replace(` · ${nb.title}`, "")}</span>
                  <input type="datetime-local" aria-label={`When to remind: ${r.title}`} value={asLocal(r.dueAt)} onKeyDown={(e) => e.stopPropagation()}
                  onChange={(e) => { const t = new Date(e.target.value).getTime(); if (t) void api.updateReminder(r.id, { dueAt: t }).catch(fail); }}
                  className="ml-auto max-w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 coarse:min-h-11" />
                  </span>
                </span>
                <button type="button" onClick={(e) => { e.preventDefault(); void openSendOn(r); }} title="Make this a schedule, or run an automation" aria-label={`Send on: ${r.title}`} aria-expanded={sendOn?.id === r.id}
                  className="shrink-0 rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-accent)] coarse:min-h-11 coarse:min-w-11"><Send size={12} /></button>
              </label>
              {sendOn?.id === r.id && (
                <div role="group" aria-label="Send this to-do on" className="flex flex-col gap-1 rounded border border-[var(--color-border)] p-1.5">
                  <div className="flex items-center gap-1.5">
                    <select aria-label="Zone for the schedule" value={sendOn.zoneId} onChange={(e) => setSendOn({ ...sendOn, zoneId: e.target.value })} className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 coarse:min-h-11">
                      {sendOn.zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
                    </select>
                    <button type="button" onClick={() => makeSchedule(r)} title="Schedule a run at the reminder time with this to-do" className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)] coarse:min-h-11">Make this a schedule</button>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <select aria-label="Automation to run" value={sendOn.autoId} onChange={(e) => setSendOn({ ...sendOn, autoId: e.target.value })} className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 coarse:min-h-11">
                      {sendOn.autos.length === 0 && <option value="">No automations yet</option>}
                      {sendOn.autos.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                    </select>
                    <button type="button" disabled={!sendOn.autoId} onClick={() => runAutomation(r)} title="Run now with this to-do's text" className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)] disabled:opacity-50 coarse:min-h-11">Run an automation</button>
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
            <button type="button" disabled={busy(nb.status) || recording} onClick={() => void api.processNotebook(notebookId, true).then(setNb).catch(fail)} title="Write it up with these readings" className="flex items-center gap-1 rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50 coarse:min-h-11"><FileText size={12} />{nb.summary ? "Write up again" : "Write up"}</button>
          </div>
          <table className="w-full tabular-nums">
            <tbody>
              {readings.map((e) => editing?.id === e.id ? (
                <tr key={e.id} className="bg-[var(--color-panel-hover)]">
                  <td colSpan={4} className="p-1">
                    <form className="flex flex-wrap items-center gap-1" onSubmit={(ev) => { ev.preventDefault(); saveEdit(); }}>
                      <input aria-label="Time" placeholder="0:00" value={editing.time} onChange={(ev) => setEditing({ ...editing, time: ev.target.value })} className="w-14 rounded border border-[var(--color-border)] bg-transparent px-1 py-0.5 coarse:min-h-11" />
                      <input aria-label="What" placeholder="What" value={editing.label} onChange={(ev) => setEditing({ ...editing, label: ev.target.value })} className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-transparent px-1 py-0.5 coarse:min-h-11" />
                      <input aria-label="Number" inputMode="decimal" value={editing.value} onChange={(ev) => setEditing({ ...editing, value: ev.target.value })} className="w-16 rounded border border-[var(--color-border)] bg-transparent px-1 py-0.5 coarse:min-h-11" />
                      <input aria-label="Unit" placeholder="Unit" value={editing.unit} onChange={(ev) => setEditing({ ...editing, unit: ev.target.value })} className="w-12 rounded border border-[var(--color-border)] bg-transparent px-1 py-0.5 coarse:min-h-11" />
                      <button type="submit" title="Save" className="rounded p-1 hover:text-[var(--color-accent)] coarse:min-h-11 coarse:min-w-11"><Check size={13} /></button>
                      <button type="button" title="Cancel" onClick={() => setEditing(null)} className="rounded p-1 hover:text-[var(--color-accent)] coarse:min-h-11 coarse:min-w-11"><X size={13} /></button>
                    </form>
                  </td>
                </tr>
              ) : (
                <tr key={e.id} onClick={() => { if (audio && e.ms !== null) hear(e.ms); }} title={audio && e.ms !== null ? "Hear this moment" : undefined} className={audio && e.ms !== null ? "cursor-pointer hover:bg-[var(--color-panel-hover)]" : ""}>
                  <td className="w-12 px-1 text-[var(--color-text-muted)]">{when(e)}</td>
                  <td className="px-1">{e.label || "-"}</td>
                  <td className="px-1 text-right font-medium">{e.value} {e.unit}</td>
                  <td className="w-6 px-0.5"><button type="button" title="Change the time or number" aria-label="Edit reading" onClick={(ev) => { ev.stopPropagation(); startEdit(e); }} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11 coarse:min-w-11"><Pencil size={12} /></button></td>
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
                className="flex gap-1.5 rounded px-1 py-0.5 text-left hover:bg-[var(--color-panel-hover)] disabled:cursor-default disabled:hover:bg-transparent coarse:min-h-11">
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
                  <span className="shrink-0 rounded bg-[var(--color-panel-hover)] px-1">{e.photo ? "Photo" : isNote(e) ? "Note" : "Reading"}</span>
                  <span className={`min-w-0 truncate ${e.state === "ok" ? "font-medium" : "text-[var(--color-text-muted)]"}`}>{isNote(e) ? e.text : e.state === "ok" ? reading(e) : e.state === "reading" ? "reading the photo…" : "to check"}</span>
                </button>
                {e.photo && <Photo notebookId={notebookId} entryId={e.id} className="h-10 w-14 rounded object-cover" />}
                <button type="button" onClick={() => void ask({ name: (isNote(e) ? e.text : reading(e)) || "this reading", detail: `It comes out of the ${isNote(e) ? "notes" : "table"}${e.photo ? ", with its photo" : ""}. This can't be undone.` }).then((yes) => { if (yes) dropEntry(e); })} title="Remove" aria-label="Remove" className="rounded p-0.5 text-[var(--color-text-muted)] opacity-0 hover:text-[var(--color-danger-ink,#e5484d)] group-hover:opacity-100 focus:opacity-100"><X size={11} /></button>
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
