// The other tabs of a notebook's card: the write-up, its to-dos as reminders, and what was read at the bench.
import { useCallback, useEffect, useRef, useState } from "react";
import { Camera, Check, FileText, Pencil, Plus, RotateCw, Send, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { addedAfterAll, clock, momentOf, parseClock, readingChanges, type ReadingText, type TriedEntry } from "@/lib/notebookCard";
import type { Notebook, NotebookEntry, NotebookTodo, Reminder, Trigger, Zone } from "@/lib/types";
import { Photo, busy, isNote, reading, shrink, when } from "./shared";

/** What a change does: shown when it answers, said when it can't. */
export interface Did { set: (n: Notebook) => void; fail: (e: unknown) => void }
const who = (t: NotebookTodo) => [t.who, t.due].filter(Boolean).join(", ");

export function Notes({ nb, up, did, onDrop, onPages, stuck }: { nb: Notebook | null; up: { summary: string; decisions: string[]; todos: NotebookTodo[] } | null; did: Did; onDrop: (e: NotebookEntry) => void; onPages: () => void; /** recording, or being written */ stuck: boolean }) {
  const notes = nb?.entries.filter(isNote) ?? [];
  return (
    <div className="nb-scroll nb-page" data-live="" tabIndex={0} aria-label="Notes">
      {up?.summary ? up.summary.split(/\n+/).filter(Boolean).map((p, i) => <p key={i}>{p}</p>) : !up && <p className="nb-quiet">{nb?.lines.length ? "Not written up yet." : "The write-up comes after the recording."}</p>}
      {!!up?.decisions.length && <><h4>Decided</h4><ul>{up.decisions.map((d, i) => <li key={i}>{d}</li>)}</ul></>}
      {!nb && !!up?.todos.length && <><h4>To-dos</h4><ul>{up.todos.map((t, i) => <li key={i}>{t.text}{who(t) && <span className="nb-quiet"> ({who(t)})</span>}</li>)}</ul></>}
      {notes.length > 0 && <><h4>Notes added</h4>{notes.map((e) => (
        <div key={e.id} className="nb-row"><time>{when(e)}</time><span>{e.text}</span><button type="button" className="nb-icon" title="Remove" aria-label={`Remove: ${e.text}`} onClick={() => onDrop(e)}><X size={12} /></button></div>
      ))}</>}
      {nb && (nb.lines.length > 0 || nb.entries.length > 0) && <div className="nb-acts">
        <button type="button" className="nb-btn" disabled={stuck} onClick={() => void api.processNotebook(nb.id, true).then(did.set).catch(did.fail)}><RotateCw size={13} />{up ? "Write up again" : "Write up"}</button>
        {up && <button type="button" className="nb-btn" title="Lays the write-up and transcript out on pages of their own" onClick={onPages}><FileText size={13} />Put on the board</button>}
      </div>}
    </div>
  );
}

const asLocal = (ms: number) => { const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60000); return d.toISOString().slice(0, 16); };
/** When a to-do reminds. Typed, it is saved once the field is left or on Enter: each key makes a date of its own on the way. Picked with a finger or the mouse, at once. */
function When({ r, fail }: { r: Reminder; fail: (e: unknown) => void }) {
  const was = asLocal(r.dueAt), [draft, setDraft] = useState<string | null>(null), typing = useRef(false);
  useEffect(() => setDraft(null), [r.dueAt]);
  const save = (v: string) => {
    typing.current = false;
    const t = momentOf(v);
    if (t === null || v === was) return setDraft(null);
    void api.updateReminder(r.id, { dueAt: t }).catch((e) => { setDraft(null); fail(e); });
  };
  return <input type="datetime-local" max="9999-12-31T23:59" aria-label={`When to remind: ${r.title}`} value={draft ?? was}
    onKeyDown={(e) => { if (e.key !== "Enter") typing.current = true; else if (draft !== null) save(draft); }}
    onChange={(e) => { setDraft(e.target.value); if (!typing.current) save(e.target.value); }}
    onBlur={() => { if (draft !== null) save(draft); typing.current = false; }} />;
}
/** The notebook's reminders, as they change. */
export function useReminders(id: string, on: boolean, fail: (e: unknown) => void): Reminder[] {
  const [all, setAll] = useState<Reminder[]>([]);
  useEffect(() => {
    if (!on) return;
    const load = () => void api.listReminders({ notebookId: id }).then(setAll).catch(fail);
    load();
    const offs = [api.onNotebooksChanged((e) => { if (e.id === id) load(); }), api.onRemindersChanged(load)]; // a speaker's new name is in the to-dos too
    return () => { offs.forEach((p) => void p.then((off) => off())); };
  }, [id, on]); // eslint-disable-line react-hooks/exhaustive-deps -- `fail` only says what went wrong
  return all;
}
export function Todos({ nb, all, fail }: { nb: Notebook; all: Reminder[]; fail: (e: unknown) => void }) {
  /** The to-do whose "send on" menu is open, with what it can be sent to. */
  const [sendOn, setSendOn] = useState<{ id: string; zones: Zone[]; autos: Trigger[]; zoneId: string; autoId: string; note: string | null } | null>(null);
  const open = async (r: Reminder) => {
    if (sendOn?.id === r.id) { setSendOn(null); return; }
    try {
      const [zones, autos] = await Promise.all([api.listZones(), api.listTriggers()]);
      setSendOn({ id: r.id, zones, autos, zoneId: zones[0]?.id ?? "", autoId: autos[0]?.id ?? "", note: null });
    } catch (e) { fail(e); }
  };
  /** Sends it once: not again until that is done, and what came of it is said only in the menu it was sent from. */
  const sending = useRef(false), [busyOn, setBusyOn] = useState(false);
  const send = (r: Reminder, go: Promise<string>) => {
    sending.current = true; setBusyOn(true);
    void go.catch(plainError).then((note) => { sending.current = false; setBusyOn(false); setSendOn((s) => (s?.id === r.id ? { ...s, note } : s)); });
  };
  const schedule = (r: Reminder) => {
    if (!sendOn || sending.current) return;
    send(r, api.scheduleReminder(r.id, sendOn.zoneId ? { zoneId: sendOn.zoneId } : {}).then((out) => `Scheduled for ${new Date(out.schedule.nextRunAt ?? r.dueAt).toLocaleString()}: ${out.schedule.name}`));
  };
  const automate = (r: Reminder) => {
    if (!sendOn?.autoId || sending.current) return;
    send(r, api.runReminderAutomation(r.id, sendOn.autoId).then(() => "Started: see its history under Automations."));
  };
  return (
    <div className="nb-scroll nb-page" data-live="" aria-label="To-dos" tabIndex={0}>
      {!all.length && <p className="nb-quiet">{nb.summary ? "No to-dos came out of this one." : "To-dos come with the write-up, each with a reminder."}</p>}
      {all.map((r) => (
        <div key={r.id} className="nb-todo" data-done={r.done || undefined}>
          <label><input type="checkbox" checked={r.done} onChange={(e) => void api.updateReminder(r.id, { done: e.target.checked }).catch(fail)} /><span><span>{r.title}</span>
            <small>{r.body.replace(` · ${nb.title}`, "")}</small>
            {r.links.slice(-2).map((l, i) => <small key={i}>{l.kind === "schedule" ? "Scheduled" : "Sent to"}: {l.name}</small>)}
            {r.links.length > 2 && <small>and {r.links.length - 2} earlier</small>}</span></label>
          <div className="nb-acts">
            <When r={r} fail={fail} />
            <button type="button" className="nb-icon" onClick={() => void open(r)} title="Make this a schedule, or run an automation" aria-label={`Send on: ${r.title}`} aria-expanded={sendOn?.id === r.id}><Send size={13} /></button>
          </div>
          {sendOn?.id === r.id && (
            <div role="group" aria-label="Send this to-do on" className="nb-send" onKeyDown={(e) => { if (e.repeat && e.key === "Enter") e.preventDefault(); }}>
              <select aria-label="Zone for the schedule" value={sendOn.zoneId} onChange={(e) => setSendOn({ ...sendOn, zoneId: e.target.value })}>{sendOn.zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}</select>
              <button type="button" className="nb-btn" disabled={busyOn} onClick={(e) => { if (e.detail < 2) schedule(r); }} title="Schedule a run at the reminder time with this to-do">Make this a schedule</button>
              <select aria-label="Automation to run" value={sendOn.autoId} onChange={(e) => setSendOn({ ...sendOn, autoId: e.target.value })}>
                {sendOn.autos.length === 0 && <option value="">No automations yet</option>}
                {sendOn.autos.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
              </select>
              <button type="button" className="nb-btn" disabled={!sendOn.autoId || busyOn} onClick={(e) => { if (e.detail < 2) automate(r); }} title="Run now with this to-do's text">Run an automation</button>
              {sendOn.note && <p role="status" className="nb-quiet">{sendOn.note}</p>}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

/** A reading or a note typed at this moment, or a photo whose number is read. `line`: only its box, over the recording's buttons. */
export function useBench(nb: Notebook | null, did: Did) {
  const [typed, setTyped] = useState(""), photo = useRef<HTMLInputElement>(null);
  const [tried, setTried] = useState<TriedEntry[]>([]);
  /** Empties the box at once, so what is typed next is its own; words that couldn't be kept come back in front of it. `of`: the photo's file. */
  const send = (text: string, of: string, add: (id: string) => Promise<Notebook>) => {
    const id = tried.filter((t) => t.of === of).at(-1)?.id ?? crypto.randomUUID();
    setTyped("");
    setTried((l) => l.filter((t) => t.id !== id));
    void add(id).then(did.set).catch((e) => { setTried((l) => [...l, { id, text, of }]); setTyped((now) => [text, now].filter(Boolean).join(" ")); did.fail(e); });
  };
  const entries = nb?.entries;
  useEffect(() => {
    const now = entries && addedAfterAll(typed, tried, entries);
    if (now) { setTyped(now.typed); setTried(now.tried); }
  }, [entries, tried]); // eslint-disable-line react-hooks/exhaustive-deps -- when the list is read again, not with each key
  const add = () => { const text = typed.trim(); if (text && nb) send(text, "", (id) => api.addNotebookEntry(nb.id, { id, text })); };
  const addPhoto = (f: File | undefined) => {
    const text = typed.trim();
    if (f && nb) send(text, `${f.name}|${f.size}|${f.lastModified}`, (id) => shrink(f).then((photo) => api.addNotebookEntry(nb.id, { id, photo, takenAt: f.lastModified, ...(text ? { text } : {}) })));
  };
  return {
    pickPhoto: () => photo.current?.click(),
    /** Always on the page: the picker answers here. */
    file: <input ref={photo} type="file" accept="image/*" capture="environment" className="hidden" onChange={(e) => { addPhoto(e.target.files?.[0]); e.target.value = ""; }} />,
    box: (focus?: boolean) => (
      <div className="nb-add">
        <input value={typed} autoFocus={focus} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") add(); }} placeholder="Reading or note" aria-label="A reading or a note" title="A reading, like pH 7.2, or a note" maxLength={200} />
        <button type="button" className="nb-btn" disabled={!typed.trim()} onClick={add} title="Add it at this moment"><Plus size={13} />Add</button>
      </div>
    ),
  };
}

const halfDone = new Map<string, unknown>();
/** What is being changed by hand, by `key`: it is there again when a card zoomed too small to show it, or on another tab, comes back. */
function useKept<T>(key: string, none: T) {
  const [v, set] = useState<T>(() => (halfDone.get(key) as T | undefined) ?? none);
  useEffect(() => { if (v === none) halfDone.delete(key); else halfDone.set(key, v); }, [key, v, none]);
  return [v, set] as const;
}
const NO_EDITS: Record<string, string> = {};

/** The numbers read off photos, each waiting for a yes. */
export function Checks({ nb, did }: { nb: Notebook; did: Did }) {
  const [edits, setEdits] = useKept(`checks ${nb.id}`, NO_EDITS);
  const all = nb.entries.filter((e) => e.state !== "ok");
  if (!all.length) return null;
  /** As it is, or as typed over it. */
  const confirm = (e: NotebookEntry) => {
    const t = edits[e.id]?.trim();
    void api.updateNotebookEntry(nb.id, e.id, t && t !== reading(e) ? { text: t } : { confirm: true }).then((n) => { did.set(n); setEdits(({ [e.id]: _, ...rest }) => rest); }).catch(did.fail);
  };
  return (
    <section aria-label="To check" className="nb-checks">
      <h4>Read off the photos: check each</h4>
      {all.map((e) => (
        <div key={e.id} className="nb-check">
          {e.photo && <Photo notebookId={nb.id} entryId={e.id} big />}
          <div>
            <small>{when(e)}{e.state === "reading" ? ": reading the photo…" : ""}</small>
            {e.state === "failed" && <small className="nb-bad">{e.note}</small>}
            {e.state !== "reading" && <input aria-label={`Reading at ${when(e)}`} value={edits[e.id] ?? reading(e)} placeholder="Type the reading" maxLength={200} onChange={(ev) => setEdits({ ...edits, [e.id]: ev.target.value })} onKeyDown={(ev) => { if (ev.key === "Enter") confirm(e); }} />}
          </div>
          {e.state !== "reading" && <button type="button" className="nb-btn yes" onClick={() => confirm(e)} disabled={e.state === "failed" && !edits[e.id]?.trim()} title="Right: put it in the table"><Check size={12} />OK</button>}
          <button type="button" className="nb-icon" onClick={() => void api.deleteNotebookEntry(nb.id, e.id).then(did.set).catch(did.fail)} title="Remove" aria-label="Remove"><X size={12} /></button>
        </div>
      ))}
    </section>
  );
}

const isReading = (e: NotebookEntry) => e.state === "ok" && e.value !== null;
/** Once there is a reading. */
export const WriteUp = ({ nb, did, stuck }: { nb: Notebook; did: Did; stuck: boolean }) => nb.entries.some(isReading) && <button type="button" className="nb-btn" disabled={stuck || busy(nb.status)} onClick={() => void api.processNotebook(nb.id, true).then(did.set).catch(did.fail)} title="Write it up with these readings"><FileText size={13} />{nb.summary ? "Write up again" : "Write up"}</button>;

/** `photo`: Photo and Write up are here, not above the tabs with Record. */
export function Readings({ nb, did, bench, photo, stuck, sound, onPick }: { nb: Notebook; did: Did; photo: boolean; bench: ReturnType<typeof useBench>; stuck: boolean; sound: boolean; onPick: (ms: number) => void }) {
  const [editing, setEditing] = useKept<(ReadingText & { id: string; was: ReadingText }) | null>(`reading ${nb.id}`, null);
  const all = nb.entries.filter(isReading).sort((a, b) => (a.ms ?? Infinity) - (b.ms ?? Infinity) || a.at - b.at);
  // The table is in the order of the recording, so what was just typed lands out of sight: it is said under the box.
  const before = useRef(new Set(nb.entries.map((e) => e.id))), added = nb.entries.filter((e) => e.state === "ok" && !before.current.has(e.id)).sort((a, b) => a.at - b.at).at(-1);
  const save = useCallback(() => {
    if (!editing) return;
    const ms = parseClock(editing.time), value = Number(editing.value.replace(",", "."));
    if (editing.value.trim() === "" || !Number.isFinite(value)) { did.fail(new Error("A reading needs a number.")); return; }
    if (editing.time.trim() && ms === null) { did.fail(new Error("Write the time as 1:05 (minutes and seconds).")); return; }
    void api.updateNotebookEntry(nb.id, editing.id, readingChanges(editing, editing.was, value, ms)).then((n) => { did.set(n); setEditing(null); }).catch(did.fail);
  }, [editing, nb.id, did]);
  const set = (k: "time" | "label" | "value" | "unit") => ({ value: editing![k], onChange: (e: React.ChangeEvent<HTMLInputElement>) => setEditing({ ...editing!, [k]: e.target.value }) });
  return (
    <div className="nb-scroll nb-page" data-live="" aria-label="Readings" tabIndex={0}>
      {bench.box()}
      {photo && <div className="nb-acts"><button type="button" className="nb-btn" onClick={bench.pickPhoto} title="Take or choose a photo; you check the number read"><Camera size={13} />Photo</button><WriteUp nb={nb} did={did} stuck={stuck} /></div>}
      <p role="status" className="nb-quiet empty:hidden">{added && (isNote(added) ? `Note: ${added.text}` : `${reading(added) || "Photo"}, added`)}</p>
      <Checks nb={nb} did={did} />
      {!all.length && !nb.entries.some((e) => e.state !== "ok") && <p className="nb-quiet">Type a reading, like pH 7.2, or photograph a meter. Each is kept at its moment in the recording.</p>}
      {all.map((e) => editing?.id === e.id ? (
        <form key={e.id} className="nb-edit" onSubmit={(ev) => { ev.preventDefault(); save(); }} onKeyDown={(ev) => { if (ev.key === "Escape") { ev.stopPropagation(); setEditing(null); } }}>
          <input aria-label="Time" placeholder="0:00" size={5} {...set("time")} /><input aria-label="What" placeholder="What" autoFocus {...set("label")} />
          <input aria-label="Number" inputMode="decimal" size={6} {...set("value")} /><input aria-label="Unit" placeholder="Unit" size={4} {...set("unit")} />
          <button type="submit" className="nb-icon" title="Save" aria-label="Save"><Check size={13} /></button><button type="button" className="nb-icon" title="Cancel" aria-label="Cancel" onClick={() => setEditing(null)}><X size={13} /></button>
        </form>
      ) : (
        <div key={e.id} className="nb-row nb-read">
          <button type="button" disabled={e.ms === null} title={sound && e.ms !== null ? "Hear this moment" : undefined} onClick={() => onPick(e.ms!)}><time>{when(e)}</time><span>{e.label || "Reading"}</span><b>{e.value} {e.unit}</b></button>
          <button type="button" className="nb-icon" title="Change the time or number" aria-label="Edit reading" onClick={() => { const was = { time: e.ms !== null ? clock(e.ms) : "", label: e.label, value: String(e.value ?? ""), unit: e.unit }; setEditing({ id: e.id, ...was, was }); }}><Pencil size={12} /></button>
        </div>
      ))}
    </div>
  );
}
