// What the parts of a notebook's card share: which state it is in, the app's own words for it, its photos.
import { useEffect, useState } from "react";
import * as api from "@/lib/tauri";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { isRemote } from "@/lib/remote/transport";
import { isPhoneApp, phoneStandalone } from "@/lib/remote/phone";
import { activeConnection, listConnections } from "@/lib/remote/connections";
import { clock } from "@/lib/notebookCard";
import type { Notebook, NotebookEntry } from "@/lib/types";
import { useApp } from "@/store/app";
import { usePoll } from "@/lib/usePoll";

export { STATUS, busy, isRec, noTranscriber } from "@/lib/notebookCard";
// `LOCAL_STT_PROVIDER`, not imported: that would pull the settings page into the board.
const LOCAL_STT_PROVIDER = "__local__";
/** A phone or a browser records in the page; the computer's window records with the computer's microphone. */
export const recordsHere = () => isRemote() || isPhoneApp();
/** No transcriber set up, as `transcriber()` in notebook.rs would find. When that cannot be told, say nothing. */
export async function nothingTranscribes(): Promise<boolean> {
  const s = useApp.getState().appSettings;
  const provider = s.notebookSttProviderId || LOCAL_STT_PROVIDER;
  const picked = !!(s.notebookSttModel || (s.sttProviderId === provider && s.sttModel));
  if (provider !== LOCAL_STT_PROVIDER) return !picked;
  if (isPhoneApp()) return true; // no whisper on a phone
  return !picked && !(await api.localSttStatus().then((x) => x.models.some((m) => m.installed), () => true));
}
export const openVoiceSettings = () => void import("@/components/Settings/SettingsSearch").then((m) => m.openSettingAt({ tab: "voice", heading: "Notebook transcription" }));
/** A standalone phone has no whisper: it records here and its computer does the rest. */
export const COMPUTER = () => (phoneStandalone() ? (activeConnection() ?? listConnections()[0] ?? null) : null);

/** When an entry was added: its moment in the recording, else the clock time. */
export const when = (e: NotebookEntry) => (e.ms !== null ? clock(e.ms) : new Date(e.at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }));
export const reading = (e: NotebookEntry) => [e.label, e.value ?? "", e.unit].filter((x) => x !== "").join(" ");
/** Typed words with no number. */
export const isNote = (e: NotebookEntry) => e.state === "ok" && e.value === null && !e.photo && !!e.text;
export const speakerNames = (nb: Notebook) => Array.from({ length: nb.speakerCount }, (_, i) => nb.speakers[String(i)] || `Speaker ${i + 1}`);

/** How long it has recorded, a tick at a time. */
export function Elapsed({ from }: { from: number | null }) {
  const [t0] = useState(() => from ?? Date.now()), [now, setNow] = useState(Date.now);
  usePoll(() => setNow(Date.now()), 500);
  return <span className="tabular-nums">{clock(Math.max(0, now - (from ?? t0)))}</span>;
}

/** A photo from the camera or a file, at most 1600 px across, as a JPEG data URL. */
export function shrink(f: File): Promise<string> {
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
export function Photo({ notebookId, entryId, big }: { notebookId: string; entryId: string; big?: boolean }) {
  const [src, setSrc] = useState<string | null>(null), [large, setLarge] = useState(false);
  useEffect(() => {
    let on = true;
    photoOf(notebookId, entryId).then((s) => { if (on) setSrc(s); }).catch(() => {});
    return () => { on = false; };
  }, [notebookId, entryId]);
  if (!src) return <span className="nb-photo" data-big={big || undefined} />;
  return (
    <>
      <button type="button" onClick={() => setLarge(true)} title="See it large" aria-label="See the photo large" className="nb-photo" data-big={big || undefined}><img src={src} alt="Bench photo" draggable={false} /></button>
      {large && <Modal onClose={() => setLarge(false)} header={<ModalTitle>Photo</ModalTitle>} size="dialog" className="max-w-[92vw] overflow-hidden"><img src={src} alt="Bench photo" className="m-auto max-h-[78vh] max-w-full object-contain" /></Modal>}
    </>
  );
}
