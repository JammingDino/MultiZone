/**
 * Recording in the page as WAV (the notebook, docs/NOTEBOOK.md), for a phone or a
 * browser window. MediaRecorder gives WebM or MP4, which the computer can only read
 * with ffmpeg; plain PCM in a WAV it reads itself (and resamples to 16 kHz mono).
 */

export interface WavRecording {
  /** Stop and get the recording as a `data:audio/wav;base64,…` URL. */
  stop: () => Promise<string>;
  /** The audio after `from` (a count of chunks) as a WAV data URL, and the count now: live words read a rolling slice. */
  since: (from: number) => Promise<{ src: string; end: number; seconds: number }>;
}

const dataUrl = (chunks: Float32Array[], rate: number) =>
  new Promise<string>((ok, bad) => { const fr = new FileReader(); fr.onload = () => ok(String(fr.result)); fr.onerror = () => bad(fr.error); fr.readAsDataURL(new Blob([encodeWav(chunks, rate)], { type: "audio/wav" })); });

/** 16-bit mono WAV of `chunks` at `rate`. */
export function encodeWav(chunks: Float32Array[], rate: number): ArrayBuffer {
  const n = chunks.reduce((a, c) => a + c.length, 0);
  const buf = new DataView(new ArrayBuffer(44 + n * 2));
  const str = (o: number, s: string) => { for (let i = 0; i < s.length; i++) buf.setUint8(o + i, s.charCodeAt(i)); };
  str(0, "RIFF"); buf.setUint32(4, 36 + n * 2, true); str(8, "WAVE");
  str(12, "fmt "); buf.setUint32(16, 16, true); buf.setUint16(20, 1, true); buf.setUint16(22, 1, true);
  buf.setUint32(24, rate, true); buf.setUint32(28, rate * 2, true); buf.setUint16(32, 2, true); buf.setUint16(34, 16, true);
  str(36, "data"); buf.setUint32(40, n * 2, true);
  let o = 44;
  for (const c of chunks) for (const v of c) { buf.setInt16(o, Math.max(-1, Math.min(1, v)) * 0x7fff, true); o += 2; }
  return buf.buffer as ArrayBuffer;
}

export async function recordWav(): Promise<WavRecording> {
  if (!navigator.mediaDevices?.getUserMedia) throw new Error("This window cannot record sound.");
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  // shortcut: ScriptProcessorNode is deprecated but needs no worklet file; move to an AudioWorklet if it is removed.
  const proc = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  proc.onaudioprocess = (e) => chunks.push(new Float32Array(e.inputBuffer.getChannelData(0)));
  source.connect(proc);
  proc.connect(ctx.destination);
  return {
    since: async (from) => {
      const part = chunks.slice(from), end = chunks.length;
      return { src: await dataUrl(part, ctx.sampleRate), end, seconds: part.reduce((a, c) => a + c.length, 0) / ctx.sampleRate };
    },
    stop: async () => {
      proc.disconnect(); source.disconnect();
      stream.getTracks().forEach((t) => t.stop());
      const rate = ctx.sampleRate;
      await ctx.close();
      return await dataUrl(chunks, rate);
    },
  };
}
