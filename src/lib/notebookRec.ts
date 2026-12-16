// A notebook's recording made in this page (a phone or a browser). It lives here, not in the notebook's panel, so putting
// the panel away, looking at another recording or closing the board neither stops it nor loses it.
import { useSyncExternalStore } from "react";
import * as api from "./tauri";
import { sendRecordingToComputer } from "./computerNotebook";
import { plainError } from "./errors";
import type { SavedConnection } from "./remote/connections";
import type { Notebook } from "./types";
import { recordWav, type WavRecording } from "./wavRecorder";

interface PageRec {
  rec: WavRecording | null;
  /** Stopped, and not handed over yet: kept until it is. */
  src?: string;
  error?: string;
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
export const setSent = (id: string, sent: PageRec["sent"]) => put(id, { rec: null, sent });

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
  try { return await api.startNotebookRecording(id, null, true); } catch (e) { put(id, null); void rec.stop(); throw e; }
});

/** Stop this notebook's recording, wherever it runs, and hand it over: to this computer, or from a phone on its own to `computer`. One that could not be handed over stays, for another go. */
export const stopRec = (nb: Notebook, computer: SavedConnection | null) => once(`stop ${nb.id}`, async () => {
  const r = recs.get(nb.id);
  if (!r?.rec && !r?.src) return api.stopNotebookRecording(nb.id);
  const src = r.src ?? (await r.rec!.stop());
  put(nb.id, { rec: null, src });
  try {
    if (!computer) { const done = await api.setNotebookAudio(nb.id, { src, name: "recording.wav" }); put(nb.id, null); return done; }
    const there = await sendRecordingToComputer(computer, nb.boardId, `${nb.title} (phone, ${new Date().toTimeString().slice(0, 5)})`, src);
    setSent(nb.id, { id: there.id, nb: null });
  } catch (e) { put(nb.id, { rec: null, src, error: plainError(e) }); }
  return api.stopNotebookRecording(nb.id); // the page has stopped: the notebook is not left saying it records
});
