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
