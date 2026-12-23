// A notebook's recording made in this page (a phone or a browser). It lives here, not in the notebook's panel, so putting
// the panel away, looking at another recording or closing the board neither stops it nor loses it.
import { useSyncExternalStore } from "react";
import * as api from "./tauri";
import { sendRecordingToComputer } from "./computerNotebook";
import { plainError } from "./errors";
import { listConnections, type SavedConnection } from "./remote/connections";
import { currentSession, isLocalBrowser, needsPairing } from "./remote/transport";
import type { Notebook } from "./types";
import { isNotFound } from "./goneIsDone";
import { addPart, dropParts, partPlan, partsLeft } from "./recStore";
import { dataUrl, recordWav, type WavRecording } from "./wavRecorder";
import { useApp } from "@/store/app";
import { liveJoin, liveLast, LIVE_CHUNK_SECONDS } from "./liveWords";

interface PageRec {
  rec: WavRecording | null;
  /** Stopped, and not handed over yet: kept until it is. */
  src?: string;
  error?: string;
  /** Words heard so far, a preview the transcript after Stop replaces; or why there are none. */
  live?: string;
  liveNote?: string;
  /** A phone's recording on its computer, once sent there. */
  sent?: { id: string; nb: Notebook | null };
}
const recs = new Map<string, PageRec>();
const hearers = new Set<() => void>();
let version = 0;
const put = (id: string, r: PageRec | null) => { if (r) recs.set(id, r); else recs.delete(id); version++; hearers.forEach((f) => f()); };
const hear = (f: () => void) => { hearers.add(f); return () => hearers.delete(f); };
/** This page's recordings, by notebook; the component is drawn again when one starts, stops or is sent. */
export function usePageRecs(): ReadonlyMap<string, PageRec> {
  useSyncExternalStore(hear, () => version);
  return recs;
}
/** The same for what is not a component. */
export const pageRecs = (): ReadonlyMap<string, PageRec> => recs;
export const setSent = (id: string, sent: PageRec["sent"]) => put(id, { rec: null, sent });

/** The words as they are spoken, from the newest audio every few seconds, sent to the speech model dictation uses. A preview only; Stop's transcript is the truth. Off unless `notebookLiveWords`; with no speech model it says so once, quietly. */
async function liveWords(id: string, rec: WavRecording) {
  if (!useApp.getState().appSettings.notebookLiveWords) return;
  let from = 0, settled = "", failed = 0, shown = false;
  while (recs.get(id)?.rec === rec) {
    await new Promise((r) => setTimeout(r, 4000));
    if (recs.get(id)?.rec !== rec) return;
    try {
      const w = await rec.since(from);
      if (w.seconds < 1) continue;
      const text = (await api.transcribeAudioUpload("live.wav", w.src.slice(w.src.indexOf(",") + 1), false, null)).text ?? "";
      const closed = w.seconds >= LIVE_CHUNK_SECONDS;
      if (closed) { settled = liveJoin(settled, text); from = w.end; }
      failed = 0; shown = true;
      if (recs.get(id)?.rec === rec) put(id, { ...recs.get(id)!, live: liveLast(closed ? settled : liveJoin(settled, text)), liveNote: undefined });
    } catch {
      if (++failed >= 3) {
        if (!shown && recs.get(id)?.rec === rec) put(id, { ...recs.get(id)!, liveNote: "Live words need a speech model: Settings, Dictation." });
        return;
      }
    }
  }
}

const lockName = (id: string) => `multizone-recording-${id}`;

/** The computer this page's notebooks are on, as `partPlan` names it. */
const here = () => (isLocalBrowser() ? "own" : currentSession()?.deviceId ?? "own");

/** Keep the recording on disk as it grows; the lock tells another page of this browser that it is still being made. */
function keepSafe(id: string, rec: WavRecording) {
  const on = here();
  const held = () => recs.get(id)?.rec === rec || !!recs.get(id)?.src; // recording, or stopped and not saved yet
  void navigator.locks?.request(lockName(id), async () => {
    let from = 0;
    while (recs.get(id)?.rec === rec) {
      await new Promise((r) => setTimeout(r, 3000));
      const { chunks, rate } = rec.chunks(from);
      if (!chunks.length || !held()) continue;
      try { await addPart({ id, rate, chunks, on }); from += chunks.length; if (!held()) await dropParts(id); /* saved meanwhile */ } catch (e) { console.warn("this recording is not being kept on disk", e); }
    }
  });
}

/** A recording this page was making when it closed: back as one that could not be saved, for Try again. */
async function recoverRecs() {
  if (needsPairing()) return; // no computer to ask yet; the page is loaded again once there is
  const saved = listConnections().map((c) => c.id);
  for (const [id, { rate, chunks, on }] of await partsLeft()) {
    const plan = partPlan(on, here(), saved);
    if (plan === "leave") continue;
    await navigator.locks?.request(lockName(id), { ifAvailable: true }, async (free) => {
      if (!free || recs.has(id)) return; // another page is recording it now
      const gone = await api.getNotebook(id).then(() => false, isNotFound);
      if (gone) return plan === "ours" ? dropParts(id) : undefined;
      put(id, { rec: null, src: await dataUrl(chunks, rate), error: "This page closed while it was recording." });
    });
  }
}

/** A notebook deleted, itself or with its board, while this page records it: the microphone is let go and nothing is kept. */
async function letGo() {
  for (const [id, r] of [...recs]) {
    if (r.sent || !(await api.getNotebook(id).then(() => false, isNotFound))) continue;
    put(id, null);
    void r.rec?.stop();
    void dropParts(id);
  }
}
void api.onNotebooksChanged((e) => { if (e.deleted) void letGo(); });
void api.onBoardsChanged((e) => { if (e.deleted) void letGo(); });

/** One go at a time: a second press of Record or Stop waits for the first. */
const going = new Map<string, Promise<Notebook>>();
const once = (key: string, f: () => Promise<Notebook>) => {
  const p = going.get(key) ?? f().finally(() => going.delete(key));
  going.set(key, p);
  return p;
};

export const startPageRec = (id: string) => once(`start ${id}`, async () => {
  if (recs.get(id)?.src) throw new Error("Save the recording kept here first, or use New for another.");
  const rec = await recordWav();
  put(id, { rec });
  void liveWords(id, rec);
  keepSafe(id, rec);
  try { return await api.startNotebookRecording(id, null, true); } catch (e) { put(id, null); void rec.stop(); void dropParts(id); throw e; } // it never started: nothing to bring back later
});

/** Stop this notebook's recording, wherever it runs, and hand it over: to this computer, or from a phone on its own to `computer`. One that could not be handed over stays, for another go. */
export const stopRec = (nb: Notebook, computer: SavedConnection | null) => once(`stop ${nb.id}`, async () => {
  const r = recs.get(nb.id);
  if (!r?.rec && !r?.src) return api.stopNotebookRecording(nb.id);
  const src = r.src ?? (await r.rec!.stop());
  put(nb.id, { rec: null, src });
  try {
    if (!computer) { const done = await api.setNotebookAudio(nb.id, { src, name: "recording.wav" }); put(nb.id, null); void dropParts(nb.id); return done; }
    const there = await sendRecordingToComputer(computer, nb.boardId, `${nb.title} (phone, ${new Date().toTimeString().slice(0, 5)})`, src);
    setSent(nb.id, { id: there.id, nb: null });
    void dropParts(nb.id);
  } catch (e) { put(nb.id, { rec: null, src, error: plainError(e) }); }
  // The page has stopped: the notebook is not left saying it records. (On another go it no longer does.)
  return api.stopNotebookRecording(nb.id).catch(() => api.getNotebook(nb.id));
});

recoverRecs().catch((e) => console.warn("a recording kept on disk could not be read", e));
