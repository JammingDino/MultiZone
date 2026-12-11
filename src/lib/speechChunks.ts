// Splitting an answer into speakable chunks, so playback starts at the first sentence.

/** Strip markdown so the synthesizer reads prose, not syntax. */
export function cleanForSpeech(t: string): string {
  return t
    .replace(/```[\s\S]*?(```|$)/g, " (code omitted) ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/^\s*[-+]\s+/gm, "")
    .replace(/[*_>~]/g, "")
    .replace(/\|/g, " ")
    .replace(/([.!?:;])?[ \t]*\n+/g, (_m, p) => (p ? p + " " : ". ")) // a line break ends the sentence, without doubling the stop
    .replace(/\s+/g, " ")
    .trim();
}

const TERMINATORS = ".!?。！？\n";
const MAX_CHUNK = 240;

/**
 * Pulls complete sentences off the front of `buf`, leaving a remainder. With
 * `force`, the trailing remainder is emitted too (end of stream / one-shot).
 */
export function drainSentences(buf: string, force: boolean): [string[], string] {
  const out: string[] = [];
  let start = 0;
  let inFence = false;
  for (let p = 0; p < buf.length; p++) {
    // A code block is one unit: never cut inside it (it is skipped when spoken).
    if (buf.startsWith("```", p)) {
      inFence = !inFence;
      p += 2;
      continue;
    }
    if (inFence) continue;
    const isEnd = TERMINATORS.includes(buf[p]);
    if (isEnd) {
      let e = p + 1;
      while (e < buf.length && (TERMINATORS.includes(buf[e]) || buf[e] === " ")) e++;
      const seg = buf.slice(start, e).trim();
      if (seg) out.push(seg);
      start = e;
      p = e - 1;
    } else if (p - start > MAX_CHUNK && buf[p] === " ") {
      const seg = buf.slice(start, p).trim();
      if (seg) out.push(seg);
      start = p + 1;
    }
  }
  let remainder = buf.slice(start);
  if (force && remainder.trim()) {
    out.push(remainder.trim());
    remainder = "";
  }
  return [out, remainder];
}

