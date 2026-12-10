import type { ContentPart, InputPart } from "@/lib/types";
import type { PendingAttachment } from "@/lib/attachFiles";

/**
 * What a user turn had attached to it, recovered from its content parts.
 *
 * Attachments are sent as *hidden* parts — the model gets the whole file, the
 * chat shows a chip — so the markers the input bar writes are the only record of
 * what was attached. That makes this parser the single place that knows the
 * marker shapes: the chat chips, the citation sources and the chat exports all
 * read them, and a marker changed in one place and not another loses the
 * attachment silently.
 */
export type FileAttachment =
  | { fileName: string; mode: "images"; pages: string[] }
  | { fileName: string; mode: "text"; text: string }
  | { fileName: string; mode: "file"; text: string }
  | { fileName: string; mode: "audio"; text: string }
  | { fileName: string; mode: "board"; board: BoardRef; /** The model-only note, kept whole so an edited turn sends it again. */ marker: string; image: string };

/** Which board a picture of one came from, and which part of it. */
export interface BoardRef {
  id: string;
  title: string;
  /** 1-based page, and how many pages the board has. */
  page?: number;
  pages?: number;
  /** Only the selected part of the page. */
  selection?: boolean;
}

/**
 * The model-only note that goes with a board's picture (the picture itself is the
 * `hidden_image` after it, so the chat shows a card, not text). With the boards
 * tools the note points at them; without, the board's text rides along instead.
 */
export function boardMarker(b: BoardRef, tools: boolean, dump = ""): string {
  const where = `${b.pages && b.pages > 1 ? `page ${b.page ?? 1} of ${b.pages}` : "the board"}${b.selection ? ", the part the user selected" : ""}`;
  const tail = tools
    ? `Use board_read with board_id ${b.id} (or the board snapshot tool, if you have it) to read its exact items.`
    : `Its items as text:\n\`\`\`\n${dump}\n\`\`\``;
  return `[Attached board] ${JSON.stringify(b)}\nThe next image is the user's drawing board "${b.title}" (${where}). ${tail}`;
}

/** Whether a zone's saved tool list (JSON) includes the boards tools. */
export function zoneHasBoards(toolsEnabled?: string | null): boolean {
  try { const a = JSON.parse(toolsEnabled ?? "[]"); return Array.isArray(a) && a.includes("boards"); } catch { return false; }
}

/** A board's picture staged in a composer, with the note the model will read. */
export function boardPending(ref: BoardRef, image: string, tools: boolean, dump = ""): PendingAttachment {
  return { id: crypto.randomUUID(), fileName: ref.title, fileType: "board", payload: image, board: { ref, marker: boardMarker(ref, tools, dump) } };
}

/** The parts a staged board becomes: a hidden note, then the picture (hidden too: the chat shows a card). */
export function boardParts(att: PendingAttachment): InputPart[] {
  return att.board ? [{ type: "hidden_text", text: att.board.marker }, { type: "hidden_image", data_url: att.payload as string }] : [];
}

/** Marker for a PDF whose pages follow as hidden images. */
export function pdfImagesMarker(fileName: string, pageCount: number): string {
  return `[Attached PDF: ${fileName} — ${pageCount} pages follow as images]`;
}

/** Marker carrying a PDF's extracted text. */
export function pdfTextMarker(fileName: string, text: string): string {
  return `File: ${fileName} (PDF, extracted text)\n\`\`\`\n${text}\n\`\`\``;
}

/** Marker carrying a plain text / markdown / source file's contents (0.9.4). */
export function fileTextMarker(fileName: string, text: string): string {
  return `File: ${fileName}\n\`\`\`\n${text}\n\`\`\``;
}

/**
 * Marker carrying an uploaded recording's transcript (0.12.0).
 *
 * Distinct from `fileTextMarker` so the model is told what it is reading: a
 * transcript is speech, with the disfluencies and mishearings that implies, and a
 * model that knows it is looking at one treats "there" for "their" as the
 * transcription error it probably is. It also lets the chip say "transcript"
 * rather than presenting an `.m4a` as a text file.
 *
 * Any metadata header lives *inside* `text`, put there once by
 * `formatTranscript` — so what the user reviewed and what the model receives are
 * the same string.
 */
export function audioTranscriptMarker(fileName: string, text: string): string {
  return `Transcript: ${fileName} (audio)\n\`\`\`\n${text}\n\`\`\``;
}

/**
 * What a turn sent the model as sound or video (0.18.1), as the line an export
 * writes for it — `1 recording attached`, `2 videos attached` — or null. The
 * file itself is not written out: a transcript records that it was there.
 */
export function mediaNote(parts: ContentPart[]): string | null {
  const audio = parts.filter((p) => p.type === "input_audio").length;
  const video = parts.filter((p) => p.type === "video_url").length;
  const bits = [
    audio > 0 ? `${audio} recording${audio === 1 ? "" : "s"}` : null,
    video > 0 ? `${video} video${video === 1 ? "" : "s"}` : null,
  ].filter(Boolean);
  return bits.length > 0 ? `${bits.join(" and ")} attached` : null;
}

export function parseFileAttachments(parts: ContentPart[]): FileAttachment[] {
  return splitAttachments(parts).attachments;
}

/**
 * The same parse, also reporting the hidden parts no marker claimed (0.11.3).
 *
 * Editing a user turn now rebuilds its parts from the attachments the user can
 * see and change, rather than carrying the old hidden parts through untouched —
 * that is the only way removing an attachment can mean anything. But a hidden
 * part this parser doesn't recognise is still something the turn carried, and
 * dropping it because we couldn't name it would lose context silently on every
 * edit. So the unclaimed ones come back too, to be passed through as they were.
 */
export function splitAttachments(parts: ContentPart[]): {
  attachments: FileAttachment[];
  unclaimedHidden: ContentPart[];
} {
  const attachments: FileAttachment[] = [];
  const unclaimedHidden: ContentPart[] = [];
  let current: { fileName: string; pages: string[]; board?: BoardRef; marker?: string } | null = null;
  const close = () => {
    if (!current) return;
    const { board, marker, ...rest } = current;
    attachments.push(board ? { fileName: board.title, mode: "board", board, marker: marker ?? "", image: rest.pages[0] ?? "" } : { ...rest, mode: "images" });
    current = null;
  };

  for (const p of parts) {
    if (p.type === "hidden_text") {
      close();

      const boardMatch = p.text.match(/^\[Attached board\] (\{.*\})\n/);
      if (boardMatch) {
        try { const board = JSON.parse(boardMatch[1]) as BoardRef; current = { fileName: board.title, pages: [], board, marker: p.text }; continue; } catch { /* not ours: falls through to unclaimed */ }
      }

      const imgMatch = p.text.match(/^\[Attached PDF: (.+) — \d+ pages follow as images\]$/);
      if (imgMatch) { current = { fileName: imgMatch[1], pages: [] }; continue; }

      const audioMatch = p.text.match(/^Transcript: (.+) \(audio\)\n```\n([\s\S]*?)\n```$/);
      if (audioMatch) { attachments.push({ fileName: audioMatch[1], mode: "audio", text: audioMatch[2] }); continue; }

      const txtMatch = p.text.match(/^File: (.+) \(PDF, extracted text\)\n```\n([\s\S]*?)\n```$/);
      if (txtMatch) { attachments.push({ fileName: txtMatch[1], mode: "text", text: txtMatch[2] }); continue; }

      // Plain text/markdown/source attachments (0.9.4).
      const fileMatch = p.text.match(/^File: (.+)\n```\n([\s\S]*?)\n```$/);
      if (fileMatch) attachments.push({ fileName: fileMatch[1], mode: "file", text: fileMatch[2] });
      else unclaimedHidden.push(p);
    } else if (p.type === "hidden_image") {
      if (current) current.pages.push(p.image_url.url);
      // A hidden image with no PDF marker in front of it belongs to nothing this
      // parser knows about — keep it rather than lose it.
      else unclaimedHidden.push(p);
    } else {
      close();
    }
  }
  close();
  return { attachments, unclaimedHidden };
}

/** One recovered attachment, in the shape a composer stages files in. */
export function fileAttachmentToPending(f: FileAttachment): PendingAttachment {
  const id = crypto.randomUUID();
  switch (f.mode) {
    case "images": return { id, fileName: f.fileName, fileType: "pdf", payload: f.pages };
    case "text":   return { id, fileName: f.fileName, fileType: "pdf", payload: f.text };
    case "file":   return { id, fileName: f.fileName, fileType: "text", payload: f.text };
    // Re-staged as an already-finished transcript: the audio itself is long gone
    // (only the text was ever stored), so re-editing the turn edits the words,
    // and there is nothing left to re-transcribe.
    case "board":  return { id, fileName: f.fileName, fileType: "board", payload: f.image, board: { ref: f.board, marker: f.marker } };
    case "audio":  return { id, fileName: f.fileName, fileType: "audio", payload: f.text, audio: { status: "ready", edited: true } };
  }
}
