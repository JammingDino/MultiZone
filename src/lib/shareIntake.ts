/**
 * What the Android app was opened for: a share from another app (text, a link, images, PDFs), a launcher
 * shortcut or a tapped notice. The Kotlin plugin hands the page one of these (`take_share_intake`); the page opens a new chat in the
 * default zone with the content in the composer, never sent. Pure here; the wiring is in `useAppData`.
 */
export interface SharedFile { name: string; mime: string; b64: string }
export interface ShareIntake {
  action?: "chat" | "board" | "share" | "install" | "notice" | null;
  /** The tapped notice's id: `chatNoteId` of the chat it is about. */
  note?: number;
  text?: string;
  subject?: string;
  files?: SharedFile[];
  skipped?: number;
}
export type IntakePlan =
  | { kind: "none" }
  | { kind: "chat" }
  | { kind: "board" }
  | { kind: "notice"; note: number }
  | { kind: "install"; link: string }
  | { kind: "share"; text: string; files: File[]; note: string };

function toFile(f: SharedFile): File {
  const bin = atob(f.b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new File([bytes], f.name || "shared", { type: f.mime });
}

export function planIntake(p: ShareIntake | null | undefined): IntakePlan {
  if (!p?.action) return { kind: "none" };
  if (p.action === "chat" || p.action === "board") return { kind: p.action };
  if (p.action === "notice") return p.note ? { kind: "notice", note: p.note } : { kind: "none" };
  if (p.action === "install") return p.text ? { kind: "install", link: p.text } : { kind: "none" }; // a multizone://install?url= link
  const text = p.text?.trim() ?? "";
  const subject = p.subject?.trim() ?? "";
  // A link shared from a browser comes with the page's title as the subject.
  const words = subject && !text.includes(subject) ? (text ? `${subject}\n${text}` : subject) : text;
  const files = (p.files ?? []).map(toFile);
  const skipped = p.skipped ?? 0;
  if (!words && files.length === 0 && skipped === 0) return { kind: "none" };
  return { kind: "share", text: words, files, note: skipped ? `${skipped} shared ${skipped === 1 ? "file was" : "files were"} too big or unreadable.` : "" };
}

/** What was shared, under the words already in the box. */
export const withShared = (written: string, shared: string) => (written.trim() && shared ? `${written.trimEnd()}\n\n${shared}` : shared || written);

/** Of the words staged for the box, those a new chat starts with while `leaving` is still on its way out of it. */
export function besides(staged: string, leaving: string): string {
  if (staged === leaving) return "";
  const head = `${leaving.trimEnd()}\n\n`; // as `withShared` puts them together
  return staged.startsWith(head) ? staged.slice(head.length) : staged;
}
