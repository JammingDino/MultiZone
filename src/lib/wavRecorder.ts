import { noMicrophone } from "@/lib/plainHttp";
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
  /** The raw chunks after `from`, to keep safe while recording. */
  chunks: (from: number) => { chunks: Float32Array[]; rate: number };
  /** How loud it was in the last quarter second, 0 to 1. */
  level: () => number;
}

export const dataUrl = (chunks: Float32Array[], rate: number) =>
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

/**
 * 16 kHz is all speech recognition uses (the computer brings it down to that anyway), and at the microphone's own 48 kHz a
 * meeting over 70 minutes made a data URL longer than a browser's longest string: the recording was lost at Stop.
 */
function atSpeechRate(stream: MediaStream): [AudioContext, MediaStreamAudioSourceNode] {
  try {
    const ctx = new AudioContext({ sampleRate: 16000 });
    return [ctx, ctx.createMediaStreamSource(stream)];
  } catch {
    const ctx = new AudioContext(); // Firefox: a microphone only at its own rate
    return [ctx, ctx.createMediaStreamSource(stream)];
  }
}

export async function recordWav(): Promise<WavRecording> {
  if (!navigator.mediaDevices?.getUserMedia) throw noMicrophone();
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
  const [ctx, source] = atSpeechRate(stream);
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
    chunks: (from) => ({ chunks: chunks.slice(from), rate: ctx.sampleRate }),
    level: () => chunks.at(-1)?.reduce((m, v) => Math.max(m, Math.abs(v)), 0) ?? 0,
    stop: async () => {
      proc.disconnect(); source.disconnect();
      stream.getTracks().forEach((t) => t.stop());
      const rate = ctx.sampleRate;
      await ctx.close();
      return await dataUrl(chunks, rate);
    },
  };
}
