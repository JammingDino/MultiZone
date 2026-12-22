import { friendlyError, plainError, rawError } from "./errors.ts";
import { reportError as lost } from "./reportError.ts";
import { classifyUnreachable } from "./unreachable.ts";

/** Bytes of sound before a board's recording stops itself: the app keeps 24 MB of it, as base64 text (a third longer). About 50 minutes. */
export const SOUND_MAX = 17_500_000;

/** Records `stream` until it is stopped. `full` is called when a board can hold no more; `done` gets what there is once it has stopped, however that came. */
export function recordSound(stream: MediaStream, full: () => void, done: (sound: Blob) => void): MediaRecorder {
  const type = ["audio/webm;codecs=opus", "audio/webm", "audio/mp4"].find((t) => MediaRecorder.isTypeSupported(t));
  const r = new MediaRecorder(stream, { ...(type ? { mimeType: type } : {}), audioBitsPerSecond: 48_000 }); // speech and a room; at the browser's own rate 20 minutes would fill a board
  const chunks: Blob[] = [];
  let size = 0;
  r.ondataavailable = (e) => {
    if (e.data.size) chunks.push(e.data);
    if ((size += e.data.size) > SOUND_MAX && r.state === "recording") full(); // what there is so far is kept, not refused at the end
  };
  r.onstop = () => {
    stream.getTracks().forEach((t) => t.stop());
    done(new Blob(chunks, { type: r.mimeType || "audio/webm" }));
  };
  r.start(5000);
  return r;
}

/** A board's recording that isn't saved yet: the only copy. It belongs to the window, not to the board's tab, which may be closed and opened again meanwhile. */
interface Held { save: () => Promise<unknown>; ms: number; saved: string; saving: boolean; again?: ReturnType<typeof setTimeout> }
/** What a board's tab is told: the words, and the recording's length once it is saved. */
type Hear = (said: string, ms?: number) => void;
const held = new Map<string, Held>();
const tabs = new Map<string, Set<Hear>>();
const tell = (board: string, said: string, ms?: number) => tabs.get(board)?.forEach((hear) => hear(said, ms));

/** What a tab that opens on this board says of a recording that isn't saved yet. */
export const heldSound = (board: string) => (held.has(board) ? "The last recording isn't saved yet; keep this window open. A new one can start once it is." : null);

export function watchSound(board: string, hear: Hear): () => void {
  const all = tabs.get(board) ?? new Set();
  tabs.set(board, all.add(hear));
  return () => { all.delete(hear); if (!all.size) tabs.delete(board); };
}

/** Save a recording, again and again while what is wrong may pass; `saved` is what to say once it is. */
export function keepSound(board: string, save: () => Promise<unknown>, ms: number, saved: string, wait = 5000) {
  held.set(board, { save, ms, saved, saving: false });
  return trySound(board, wait);
}

/** Try the one still held now. */
export async function trySound(board: string, wait = 5000): Promise<void> {
  const it = held.get(board);
  if (!it || it.saving) return;
  it.saving = true;
  clearTimeout(it.again);
  try {
    await it.save();
    held.delete(board);
    tell(board, it.saved, it.ms);
  } catch (e) {
    const passes = friendlyError(e).action === "retry" || !!classifyUnreachable(e) || /disk/i.test(rawError(e));
    // The app itself said no (the board is gone, the sound can't be kept): it will again.
    const refused = !passes && /^(not found|invalid input): /i.test(rawError(e));
    if (refused) held.delete(board);
    const next = passes ? "it is tried again" : "press Record to try again";
    const said = refused ? `The recording couldn't be saved. ${plainError(e)}` : `The recording isn't saved yet; keep this window open and ${next}. ${plainError(e)}`;
    tell(board, said);
    if (passes) it.again = setTimeout(() => void trySound(board, Math.min(wait * 2, 60_000)), wait);
    else if (!tabs.has(board)) lost("A board's recording wasn't saved")(e);
  } finally { it.saving = false; }
}
