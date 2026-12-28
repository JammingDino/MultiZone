// A meeting notebook as a card on the board (docs/NOTEBOOK.md): recording, and then what was said, read and heard in place. The
// board moves and sizes the card (chatCards.ts lays it out, this fills it): its head and any bare part of it are the board's to
// drag, the strip, lists and buttons are its own. The same view fills a phone's screen.
import { rovingKeyDown } from "@/lib/keyboard";
import { memo, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { ArrowDownLeft, ArrowUpRight, Camera, Eraser, FileAudio, FileText, Gauge, Mic, MoreHorizontal, NotebookPen, Pause, Pencil, Play, RotateCw, Search, Square, Trash2, UserRound, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { isReply, plainError, replyWords } from "@/lib/errors";
import { ErrorNote } from "@/components/common/ErrorNote";
import { computerNotebook } from "@/lib/computerNotebook";
import { setSent, startPageRec, stopRec, usePageRecs } from "@/lib/notebookRec";
import { putNote, readAgain, useNote } from "@/lib/notebooks";
import { goTo, pause, placeOf, play, playError, playState, useAsked, usePlay } from "@/lib/notebookPlayer";
import { LIVE, TABS, barsIn, clock, findLines, gist, keptStrip, lasts, lengthOf, stripOf, writtenUp } from "@/lib/notebookCard";
import type { BoardNotebook, Notebook, NotebookEntry, NotebookTab } from "@/lib/types";
import { usePoll } from "@/lib/usePoll";
import { boardPhone } from "@/lib/mobileLayout";
import type { MenuItem } from "../BoardMenu";
import type { NoteHost } from "../chatCards";
import { COMPUTER, Elapsed, STATUS, busy, isNote, isRec, noTranscriber, nothingTranscribes, openVoiceSettings, reading, recordsHere, speakerNames } from "./shared";
import { Levels, Strip, hue } from "./strip";
import { Words, rowsOf } from "./words";
import { Checks, Notes, Readings, Todos, WriteUp, useBench, useReminders, type Did } from "./tabs";
import "./notebook.css";

const CONSENT_KEY = "mz.notebook.consentShown";

/** What the board does for a notebook's card. */
export interface NoteBoard {
  say: (m: string) => void;
  /** At least this big, as no step of undo: it has more to show. */
  grow: (w: number, h: number) => void;
  /** To the size it is read at, or back to small. */
  open: () => void;
  tab: (t: NotebookTab) => void;
  menu: (under: DOMRect, title: string, rows: MenuItem[]) => void;
  /** To its pages on the board. */
  page: (id: string) => void;
  /** This press is the board's whatever is under it (Space held, another button, presenting). */
  taken: (e: PointerEvent) => boolean;
  /** The card's corner: chosen, and sized by it. */
  grip: (e: PointerEvent) => void;
  /** Sends it on to the board. */
  pass: (e: PointerEvent) => void;
  /** The keys go back to the board. */
  leave: () => void;
}
/** What the board can ask of a card. */
export interface NoteHandle { rows: () => MenuItem[]; take: (f: File) => void; focus: () => void }

/** The card in its place over the board, as big as it is laid out now. */
export const NotebookCard = memo(function NotebookCard({ host, board }: { host: NoteHost; board: NoteBoard }) {
  const size = useSyncExternalStore(host.size.sub, () => host.size.now);
  return <NotebookView id={host.it.notebook} it={host.it} w={size.w} h={size.h} tier={size.tier} board={board} handle={host.has} />;
});

interface ViewProps { id: string; it?: BoardNotebook; w: number; h: number; tier: 0 | 1 | 2; board: NoteBoard; handle?: { current: NoteHandle | null }; /** it fills a phone's screen, whose bar has its name */ sheet?: boolean }
export function NotebookView({ id, it, w, h, tier, board, handle, sheet }: ViewProps) {
  const { nb, full, gone, error: unread } = useNote(id), recs = usePageRecs(), mine = recs.get(id), sent = mine?.sent ?? null, keep = it?.keep;
  const [error, setError] = useState<string | null>(null), [asking, setAsking] = useState<"" | "consent" | "unheard">(""), [adding, setAdding] = useState(false);
  const [q, setQ] = useState<string | null>(null), [naming, setNaming] = useState<{ who: number; value: string } | null>(null), [title, setTitle] = useState<string | null>(null);
  const [tab0, setTab0] = useState<NotebookTab | null>(null), tab = tab0 ?? (TABS.some(([t]) => t === it?.tab) ? it!.tab! : "transcript"); // what was asked for here, else what the card keeps
  useEffect(() => setTab0(null), [it?.tab]);
  const root = useRef<HTMLDivElement>(null), file = useRef<HTMLInputElement>(null), more = useRef<HTMLButtonElement>(null);
  const [ask, askDialog] = useConfirmDelete();
  const did = useMemo<Did>(() => ({ set: (n) => { setError(null); putNote(n); }, fail: (e) => setError(plainError(e)) }), []);
  const { fail, set } = did, bench = useBench(nb, did);
  const setTab = (t: NotebookTab) => { setTab0(t); if (t !== tab) board.tab(t); if (t !== "transcript") setQ(null); };

  const recording = !!nb && isRec(nb, recs), working = !!nb && busy(nb.status) && !recording, stuck = recording || working || !!mine?.src, computer = COMPUTER();
  const holds = !!nb && (nb.hasAudio || nb.lines.length > 0 || nb.audioMs > 0); // a recording not transcribed yet is one to lose too
  const fresh = !!nb && !holds && !nb.summary && !recording && !working; // nothing recorded or written up yet: Record stays, whatever was added
  const up = writtenUp(nb, keep), ms = nb ? (full ? lengthOf(nb) : Math.max(nb.audioMs, keep?.ms ?? 0)) : (keep?.ms ?? 0), sound = !!nb?.hasAudio && !working && !recording;
  const has = !!nb && (nb.lines.length > 0 || nb.entries.length > 0 || !!nb.summary || (holds && !full));
  const reminders = useReminders(id, !!nb && (tier === 2 || !!sheet) && has, fail);
  const names = nb ? speakerNames(nb) : (keep?.names ?? []);

  // A standalone phone's recording is written up on its computer: how far it is, until it is done.
  usePoll(() => {
    if (!sent || !computer) return;
    void computerNotebook(computer, sent.id).then((n) => { setSent(id, { id: sent.id, nb: n }); if (n.status === "ready") void api.syncNow().catch(() => {}); /* the write-up is on the board there: bring it here */ }).catch(() => {});
  }, 3000, !!sent && !!computer && sent.nb?.status !== "ready" && sent.nb?.status !== "failed");

  // ── The strip ──
  const low = tier === 1 && !sheet && h < (has ? 104 : 112), /* no room for its second line */ side = !!sheet && w >= 600 && h < 360, /* a phone on its side: play shares the strip's line */ wide = Math.max(40, Math.floor(side ? w * 0.6 : w) - 24 - (low && sound ? 32 : 0)), lines = nb?.lines, kept = keep?.strip;
  const bars = useMemo(() => (lines?.length ? stripOf(lines, ms, barsIn(wide)) : kept ? keptStrip(kept, barsIn(wide)) : Array.from({ length: barsIn(wide) }, () => ({ who: -1, much: 0 }))), [lines, kept, ms, wide]);
  const found = useMemo(() => (q?.trim() && lines ? findLines(lines, q) : null), [q, lines]);
  const rows = useMemo(() => (nb ? rowsOf(nb, q ?? "", found ?? []) : []), [nb, q, found]);
  const state = usePlay(() => playState(id)), broke = usePlay(() => playError(id)), at = usePlay(() => { const p = placeOf(id); return p === null ? -1 : Math.floor(p / 1000); });
  const wasAsked = useAsked(id), show = wasAsked && Date.now() - wasAsked.when < 5000 ? wasAsked : null;
  const latest = useRef({ nb, sound }); latest.current = { nb, sound };
  const toggle = () => { if (!nb || !sound) return; if (state === "playing" || state === "loading") pause(id); else void play(nb); };
  /** To a moment, heard when it was pressed; without the audio, its line. */
  const pick = useCallback((t: number, hear = true) => { const { nb, sound } = latest.current; if (nb && sound && hear) void play(nb, t); else { goTo(id, t); if (hear) setTab0("transcript"); } }, [id]);
  useEffect(() => { if (show) setTab0("transcript"); }, [show]);

  // ── Recording ──
  const replaces = async () => !nb || !holds || ask({ name: nb.title, action: "Replace", detail: `Replace this notebook's recording${nb.lines.length ? " and transcript" : ""}? Your additions stay. To keep it, add another notebook to the board.` });
  const record = async (anyway = false) => {
    if (!nb) return;
    setError(null);
    let asked = true; try { asked = !!localStorage.getItem(CONSENT_KEY); } catch { /* private window */ }
    if (!asked && !anyway) { setAsking("consent"); if (!sheet) board.grow(...LIVE); return; }
    // Said before, never in the way: "Record anyway" is beside it. A phone's computer transcribes, and can't be asked from here.
    if (asking !== "unheard" && !computer && (await nothingTranscribes())) { setAsking("unheard"); if (!sheet) board.grow(...LIVE); return; }
    setAsking("");
    if (!computer && !(await replaces())) return; // a phone adds a new recording on its computer: nothing is replaced
    pause(); goTo(id, null); // whatever plays would be recorded
    try { set(recordsHere() ? await startPageRec(id) : await api.startNotebookRecording(id)); if (!sheet) board.grow(...LIVE); } catch (e) { fail(e); }
  };
  const agree = () => { try { localStorage.setItem(CONSENT_KEY, "1"); } catch { /* private window */ } void record(true); };
  const stop = () => { if (nb) void stopRec(nb, computer).then(set).catch(fail); };
  const take = async (f: File | undefined) => {
    if (!f || !nb) return;
    if (stuck) { board.say(recording ? "It is recording: stop it first" : "It is still being written up"); return; }
    if (!(await replaces())) return;
    pause(id); goTo(id, null);
    const fr = new FileReader();
    fr.onload = () => void api.setNotebookAudio(id, { src: String(fr.result), name: f.name }).then(set).catch(fail);
    fr.onerror = () => fail(new Error("That file could not be read."));
    fr.readAsDataURL(f);
  };
  const again = () => void api.processNotebook(id).then(set).catch(fail);
  const drop = useCallback((e: NotebookEntry) => void ask({ name: (isNote(e) ? e.text : reading(e)) || "this reading", detail: `It comes out of the ${isNote(e) ? "notes" : "table"}${e.photo ? ", with its photo" : ""}. This can't be undone.` }).then((yes) => { if (yes) void api.deleteNotebookEntry(id, e.id).then(set).catch(fail); }), [id, ask, set, fail]);
  const pages = () => void api.layOutNotebook(id).then((n) => { set(n); board.page(`nb-summary${n.pageTag}`); }).catch(fail);
  const rename = () => { const t = title?.trim(); setTitle(null); if (nb && t && t !== nb.title) void api.updateNotebook(id, { title: t }).then(set).catch(fail); };
  const name = () => { if (!naming) return; const { who, value } = naming; setNaming(null); if (value.trim() !== (nb?.speakers[String(who)] ?? "")) void api.updateNotebook(id, { speakers: { [String(who)]: value.trim() } }).then(set).catch(fail); };

  const menu = (): MenuItem[] => (nb ? [
    ...(recording ? [{ label: "Stop recording", Icon: Square, run: stop }] : []),
    { label: "Rename…", Icon: Pencil, run: () => setTitle(nb.title) },
    ...(names.length ? [{ label: "Name the speakers…", Icon: UserRound, run: () => { if (tier < 2 && !sheet) board.open(); setNaming({ who: 0, value: nb.speakers["0"] ?? "" }); } }] : []),
    ...(up && !recording ? [{ label: "Put on the board", Icon: FileText, hint: "Its own pages", run: pages }] : []),
    ...(has && !recording ? [{ label: up ? "Write up again" : "Write up", Icon: RotateCw, off: stuck, run: () => void api.processNotebook(id, true).then(set).catch(fail) }] : []),
    ...(nb.hasAudio && !recording ? [{ label: "Transcribe again", Icon: RotateCw, off: stuck, run: again }] : []),
    ...(has && !holds && !fresh && !recording ? [{ label: "Record", Icon: Mic, off: stuck, run: () => void record() }, { label: "Audio file…", Icon: FileAudio, off: stuck, run: () => file.current?.click() }] : []),
    ...(holds && !recording ? [{ label: "Record over it…", Icon: Mic, off: stuck, run: () => void record() }, { label: "Replace with an audio file…", Icon: FileAudio, off: stuck, run: () => file.current?.click() }] : []),
    ...(nb.hasAudio && !recording ? [{ label: "Delete the audio…", Icon: Eraser, off: stuck, run: () => void ask({ name: "the audio", detail: "The transcript, write-up, board and reminders stay." }).then((yes) => { if (yes) { pause(id); void api.deleteNotebookAudio(id).then(set).catch(fail); } }) }] : []),
    { label: "Delete the recording and notes…", Icon: Trash2, danger: true, off: recording, run: () => void ask({ name: nb.title, detail: "Its audio, transcript, write-up, readings and photos go, from every board. This can't be undone. To only take the card off the board, press Delete with it chosen: the recording is then kept." }).then((yes) => { if (yes) { pause(id); void api.deleteNotebook(id).catch(fail); } }) },
  ] : []);
  /** The keyboard comes in: on Open where it is small (Enter opens it), else on the strip. */
  const focus = () => (root.current?.querySelector<HTMLElement>('.nb-top [aria-expanded="false"], .nb-strip[role=slider], .nb-body button:not(:disabled)') ?? root.current?.querySelector<HTMLElement>("button"))?.focus({ preventScroll: true });
  if (handle) handle.current = { rows: menu, take: (f) => void take(f), focus };

  // ── What it shows ──
  const search = q !== null && tab === "transcript";
  const word = !nb ? "" : mine?.src ? "Not saved yet" : recording ? "" : nb.error && noTranscriber(nb.error) ? "Not transcribed" : working ? `${STATUS[nb.status]}…` : STATUS[nb.status];
  const step = `${nb?.progress && nb.progress !== "writing up" ? `${nb.progress[0]!.toUpperCase()}${nb.progress.slice(1)}. ` : ""}${up ? "What was here stays until it is done." : "What was said and the notes come here."}`;
  const open = tier === 2 || !!sheet, meta = word || (ms ? lasts(ms) : "");
  const trouble: ReactNode = asking === "consent" ? (
    <div role="alertdialog" aria-label="Ask first" className="nb-ask"><p>Ask everyone before recording them. A red dot shows while it records.</p>
      <div className="nb-acts"><button type="button" className="nb-btn yes" autoFocus onClick={agree}>Everyone agreed, record</button><button type="button" className="nb-btn" onClick={() => setAsking("")}>Not now</button></div></div>
  ) : asking === "unheard" ? (
    <div role="alert" className="nb-ask"><p>Nothing here can turn speech into words yet: transcription is not set up. A recording is still kept, to transcribe later.</p>
      <div className="nb-acts"><button type="button" className="nb-btn yes" onClick={openVoiceSettings}>Set up transcription</button><button type="button" className="nb-btn" onClick={() => void record(true)}>Record anyway</button></div></div>
  ) : mine?.src || mine?.error ? (
    <div role="alert" className="nb-ask"><p className="nb-bad">The recording is kept here but not saved yet{mine.error ? `: ${replyWords(mine.error)}` : "."}</p><div className="nb-acts"><button type="button" className="nb-btn" onClick={stop}>Try again</button></div></div>
  ) : sent ? (
    <p role="status" aria-label="On your computer" className="nb-ask">{sent.nb?.status === "ready" ? "Transcribed and written up on your computer. Notes arrive here on sync."
      : sent.nb?.status === "failed" ? `Your computer could not finish: ${sent.nb.error ? replyWords(sent.nb.error) : "see the notebook there"}` : `Sent to your computer. ${sent.nb ? `${STATUS[sent.nb.status]}${sent.nb.progress ? `: ${sent.nb.progress}` : ""}…` : "Starting…"}`}</p>
  ) : nb?.error && !recording ? (
    <div role="alert" className="nb-ask">{noTranscriber(nb.error) ? <p>The recording is kept. To turn it into words, {recordsHere() ? "choose a provider in Settings (or download a speech model in the app on your computer)" : "download a speech model or choose a provider in Settings"}, then try again.</p> : isReply(nb.error) ? <ErrorNote error={nb.error} said className="nb-bad" /> : <p className="nb-bad">{replyWords(nb.error)}</p>}
      <div className="nb-acts">{noTranscriber(nb.error) && <button type="button" className="nb-btn yes" onClick={openVoiceSettings}>Set up transcription</button>}{nb.hasAudio && !working && <button type="button" className="nb-btn" onClick={again}>Try again</button>}</div></div>
  ) : unread && !full && (open || !up) ? (
    <div role="alert" className="nb-ask"><p className="nb-bad">What was said could not be read: {replyWords(unread)}</p><div className="nb-acts"><button type="button" className="nb-btn" onClick={() => readAgain(id)}>Try again</button></div></div>
  ) : null;
  const wrong = error ?? broke, line = wrong && <p role="alert" className="nb-wrong"><span>{wrong}</span>{error && <button type="button" className="nb-icon" aria-label="Dismiss" title="Dismiss" onClick={() => setError(null)}><X size={12} /></button>}</p>;
  const strip = <Strip id={id} w={wide} ms={ms} bars={bars} lines={lines ?? []} entries={nb?.entries ?? []} found={found && lines ? found.map((i) => lines[i]!.start) : null} sound={sound} onPick={pick} onToggle={toggle} taken={board.taken} show={open ? null : show} />; // open, its line shows below
  const playBtn = nb && (sound || nb.audioMs > 0) && <button type="button" className="nb-play" data-live="" disabled={!sound} onClick={toggle} aria-label={state === "playing" ? "Pause" : "Play"} title={sound ? (state === "playing" ? "Pause" : "Play") : working || recording ? "It can be heard once it is written up" : "The audio was deleted; the notes stay"}>{state === "playing" || state === "loading" ? <Pause size={open ? 14 : 12} fill="currentColor" /> : <Play size={open ? 14 : 12} fill="currentColor" />}</button>;

  /** Record first; quieter, what can be added before anything is recorded. */
  const room = () => { if (!sheet) board.grow(...LIVE); }; // for what was added, under the buttons
  const listed = open && has && tab === "readings"; // the box for a reading is there already
  const start = <>
    <div className="nb-acts nb-start"><button type="button" className="nb-btn yes" onClick={() => void record()}><Mic size={13} />Record</button><button type="button" className="nb-btn" onClick={() => file.current?.click()} title="Bring in a recording, or drop one on the card"><FileAudio size={13} />Audio file…</button>
      {(sheet || h >= 96) && <div className="nb-acts nb-early"><button type="button" className="nb-btn" onClick={() => { room(); bench.pickPhoto(); }} title="Take or choose a photo; you check the number read"><Camera size={13} />Photo</button>{listed ? <WriteUp nb={nb!} did={did} stuck={stuck} /> : <button type="button" className="nb-btn" aria-expanded={adding} onClick={() => { setAdding(!adding); if (!adding) room(); }} title="Type a reading or a note"><Gauge size={13} />Reading</button>}</div>}</div>
    {adding && !listed && bench.box(true)}
  </>;

  let body: ReactNode;
  if (recording) {
    const said = nb.liveWords || mine?.live || "", note = nb.liveNote || mine?.liveNote, cut = Math.max(0, said.lastIndexOf(". ", said.length - 40) + 1), added = nb.entries.filter((e) => e.state === "ok" && nb.recStartedAt !== null && e.at >= nb.recStartedAt).slice(-3);
    body = <>
      <Levels id={id} w={wide} />
      {(h >= 200 || sheet) && <div className="nb-scroll nb-live-words" data-live="">
        {said ? <p aria-label="Live words" title="A preview: the transcript after Stop replaces it"><span className="nb-quiet">{said.slice(0, cut)}</span>{said.slice(cut)}</p> : <p className="nb-quiet">{note || "What is said is written down after you stop."}</p>}
        <Checks nb={nb} did={did} />
        {added.map((e) => <p key={e.id} className="nb-quiet">{isNote(e) ? `Note: ${e.text}` : `${reading(e) || "Photo"}, added`}</p>)}
      </div>}
      {adding && bench.box(true)}
      <div className="nb-acts nb-foot"><button type="button" className="nb-btn stop" onClick={stop}><Square size={11} fill="currentColor" />Stop</button><button type="button" className="nb-btn" onClick={bench.pickPhoto} title="Take or choose a photo; you check the number read"><Camera size={13} />Photo</button><button type="button" className="nb-btn" aria-expanded={adding} onClick={() => setAdding((a) => !a)} title="Type a reading or a note, kept at this moment"><Gauge size={13} />Reading</button></div>
    </>;
  } else if (fresh && !(open && has)) {
    const added = nb.entries.filter((e) => e.state === "ok").slice(-3);
    body = trouble ?? <>
      {start}
      {nb.entries.length > 0 && <div className="nb-scroll nb-live-words" data-live=""><Checks nb={nb} did={did} />{added.map((e) => <p key={e.id} className="nb-quiet">{isNote(e) ? `Note: ${e.text}` : `${reading(e) || "Photo"}, added`}</p>)}</div>}
      {sheet && <p className="nb-quiet nb-hint">What was said, a summary and the to-dos come here afterwards.</p>}
    </>;
  } else if (!nb && !keep) body = trouble ?? <p className="nb-ask nb-quiet">{gone ? "This recording is on the device it was made on, or it was deleted." : "Loading the notebook…"}</p>;
  else if (!nb || has) {
    const some = ms > 0 && (bars.some((b) => b.who >= 0) || sound), room = Math.floor((h - (some ? 84 : 50)) / 18), few = room > 5 ? up?.todos.slice(0, room - 4) ?? [] : []; // taller than its line: the summary and the first to-dos
    body = <>
      {fresh && !trouble && start}
      {some && (low && sound ? <div className="nb-low">{playBtn}{strip}</div> : strip)}
      {!open ? (low && some && !trouble && !working ? null : trouble ?? (working ? <p className="nb-one nb-quiet">{step}</p> : <><div className="nb-one">{playBtn}<span style={{ WebkitLineClamp: few.length ? Math.max(1, room - few.length - 1) : Math.max(1, room) }}>{(room > 5 ? up?.summary : gist(up?.summary, up?.todos.length ?? 0)) || (nb?.lines[0]?.text ?? "No write-up yet.")}</span></div>{few.length > 0 && <ul className="nb-few" aria-label="To-dos">{few.map((t, i) => <li key={i}>{t.text}</li>)}</ul>}</>)) : <>
        {(some || names.length > 0) && <div className="nb-bar">{playBtn}{ms > 0 && <span className="nb-time">{clock(Math.max(0, at) * 1000)} <i>/ {clock(ms)}</i></span>}
          <div className="nb-who" aria-label="Speakers">{names.map((n, i) => naming?.who === i
            ? <input key={i} autoFocus aria-label={`Name for ${n}`} value={naming.value} placeholder={n} maxLength={60} onChange={(e) => setNaming({ who: i, value: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter") name(); if (e.key === "Escape") { e.stopPropagation(); setNaming(null); } }} onBlur={name} />
            : <button key={i} type="button" data-live="" disabled={!nb} title={nb ? "Name this speaker everywhere" : undefined} onClick={() => setNaming({ who: i, value: nb!.speakers[String(i)] ?? "" })}><u style={{ background: hue(i) }} />{n}</button>)}</div></div>}
        {trouble}
        {working && has && <p className="nb-ask nb-quiet">{step}</p>}
        {!nb && !unread && <p className="nb-ask nb-quiet">{gone ? "The recording and its words are on the device it was made on. This is its write-up." : "Loading what was said…"}</p>}
        {search && <div className="nb-find" data-live=""><Search size={14} aria-hidden /><input autoFocus value={q ?? ""} aria-label="Search what was said" placeholder="Search what was said" onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); setQ(null); } if (e.key === "Enter" && found?.length) { const t = placeOf(id) ?? -1, next = found.find((i) => lines![i]!.start > t) ?? found[0]!; goTo(id, lines![next]!.start); } }} /><span role="status">{q?.trim() ? `${found?.length ?? 0} found` : ""}</span><button type="button" className="nb-icon" aria-label="Close the search" title="Close" onClick={() => setQ(null)}><X size={13} /></button></div>}
        {!nb || tab === "notes" ? <Notes nb={nb} up={up} did={did} onDrop={drop} onPages={pages} stuck={stuck} /> : tab === "todos" ? <Todos nb={nb} all={reminders} fail={fail} /> : tab === "readings" ? <Readings nb={nb} did={did} bench={bench} photo={!(fresh && !trouble)} stuck={stuck} sound={sound} onPick={pick} />
          : rows.length ? <Words nb={nb} rows={rows} w={Math.round(w)} q={q ?? ""} hears={sound} onPick={pick} onDrop={drop} show={show} /> : <p className="nb-scroll nb-page nb-quiet">{!full ? (unread ? "" : "Loading what was said…") : q?.trim() ? "Nobody said that." : working ? "The words come here as soon as they are written down." : "No words yet."}</p>}
        {nb && <div className="nb-tabs" data-live="" role="tablist" aria-label="Notebook" onKeyDown={(e) => rovingKeyDown(e, "[role=tab]", { orientation: "horizontal", select: true })}>
          {TABS.map(([t, label]) => { const n = t === "todos" ? reminders.filter((r) => !r.done).length : t === "readings" ? nb.entries.filter((e) => e.value !== null || e.state !== "ok").length : 0, check = t === "readings" && nb.entries.some((e) => e.state === "check" || e.state === "failed"); return <button key={t} type="button" role="tab" aria-selected={t === tab} tabIndex={t === tab ? 0 : -1} data-check={check || undefined} title={check ? "A number read off a photo waits for your yes" : undefined} onClick={() => setTab(t)}>{label}{n ? ` ${n}` : ""}</button>; })}
          <span /><button type="button" className="nb-icon" aria-label="Search what was said" title="Search what was said" aria-expanded={search} onClick={() => { if (search) setQ(null); else { setTab("transcript"); setQ(""); } }}><Search size={14} /></button></div>}
      </>}
    </>;
  } else body = trouble ?? <>{strip}<p className="nb-one nb-quiet">{working ? step : "Nothing was said in it."}</p></>;

  const shrinks = tier === 2 && !boardPhone(); // on a phone it opens over the whole screen, however big the card is
  return (
    <div ref={root} className="nb-in" data-tier={open ? 2 : tier} data-sheet={sheet || undefined} data-rec={recording || undefined} data-low={low || undefined} data-side={side || undefined}
      onPointerDown={(e) => { e.stopPropagation(); if (!sheet && board.taken(e.nativeEvent)) { e.preventDefault(); board.pass(e.nativeEvent); } }}
      onKeyDown={(e) => { if (!e.currentTarget.contains(e.target as Node)) return; /* its "Replace?" is drawn elsewhere */ if (e.key === "Escape" && !sheet) { e.preventDefault(); if (q !== null) setQ(null); else if (asking) setAsking(""); else board.leave(); } if (!sheet || e.key !== "Escape") e.stopPropagation(); }}>
      <div className="nb-top">
        {recording ? <i className="nb-dot" /> : <NotebookPen size={16} className="nb-mark" aria-hidden />}
        {title !== null ? <input className="nb-title" autoFocus value={title} aria-label="Name of the notebook" maxLength={120} onChange={(e) => setTitle(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") rename(); if (e.key === "Escape") { e.stopPropagation(); setTitle(null); } }} onBlur={rename} onFocus={(e) => e.currentTarget.select()} />
          : <b title={nb?.title ?? keep?.title}>{recording ? "Recording" : nb?.title ?? keep?.title ?? "Notebook"}</b>}
        <span role="status" className="nb-meta" data-long={(!word && !recording) || undefined}>{recording ? <Elapsed from={nb.recStartedAt} /> : meta}</span>
        {!sheet && !recording && (has || !nb) && <button type="button" className="nb-icon" aria-label={shrinks ? "Make it small" : "Open"} title={shrinks ? "Make it small" : "Open to read and play it here"} aria-expanded={shrinks} onClick={board.open}>{shrinks ? <ArrowDownLeft size={15} /> : <ArrowUpRight size={15} />}</button>}
        {nb && <button ref={more} type="button" className="nb-icon" aria-label="More" aria-haspopup="menu" title="More" onClick={() => board.menu(more.current!.getBoundingClientRect(), nb.title, menu())}><MoreHorizontal size={15} /></button>}
      </div>
      <div className="nb-body">{line}{body}</div>
      {!sheet && <i className="nb-grip" aria-hidden onPointerDown={(e) => { e.stopPropagation(); e.preventDefault(); board.grip(e.nativeEvent); }} />}
      <input ref={file} type="file" accept="audio/*,.wav" className="hidden" onChange={(e) => { void take(e.target.files?.[0]); e.target.value = ""; }} />{bench.file}
      {askDialog}
    </div>
  );
}
