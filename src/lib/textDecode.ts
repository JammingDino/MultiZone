// Reading an attached file's bytes as text: kept apart from attachFiles so a test can load it.

/** How much of a file to examine when deciding whether it is text. */
const SNIFF_CHARS = 4096;

/**
 * Does this decoded text look like it was never text to begin with?
 *
 * Two signals, both cheap. A NUL byte does not occur in real text files and does
 * in almost every binary format; and a drift of control characters (or of U+FFFD,
 * bytes no decoder could place) means we are reading a JPEG, since
 * `decodeText` falls back to Windows-1252, which places every byte.
 */
export function looksBinary(text: string): boolean {
  const head = text.slice(0, SNIFF_CHARS);
  if (head.length === 0) return false;
  if (head.includes("\u0000")) return true;
  let odd = 0;
  for (const ch of head) if (ch === "\uFFFD" || /[\u0001-\u0008\u000e-\u001f\u007f-\u009f]/.test(ch)) odd += 1;
  return odd / head.length > 0.1;
}

/**
 * Text by its byte-order mark (UTF-8 or UTF-16), else UTF-8, else Windows-1252,
 * as the knowledge base reads files: a Latin-1 note keeps its "café" rather
 * than arriving as "caf�".
 */
export function decodeText(bytes: Uint8Array): string {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le").decode(bytes);
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be").decode(bytes);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    // A binary file decodes too, and `looksBinary` still tells it apart.
    return new TextDecoder("windows-1252").decode(bytes);
  }
}
