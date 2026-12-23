/**
 * What the Android app was opened for: a share from another app (text, a link, images, PDFs) or a launcher
 * shortcut. The Kotlin plugin hands the page one of these (`take_share_intake`); the page opens a new chat in the
 * default zone with the content in the composer, never sent. Pure here; the wiring is in `useAppData`.
 */
export interface SharedFile { name: string; mime: string; b64: string }
export interface ShareIntake {
  action?: "chat" | "board" | "share" | "install" | "pair" | null;
  text?: string;
  subject?: string;
  files?: SharedFile[];
  skipped?: number;
}
export type IntakePlan =
  | { kind: "none" }
  | { kind: "chat" }
  | { kind: "board" }
  | { kind: "install"; link: string; from: URL }
  | { kind: "share"; text: string; files: File[]; note: string };

function toFile(f: SharedFile): File {
  const bin = atob(f.b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new File([bytes], f.name || "shared", { type: f.mime });
}

/** The https address a `multizone://install?url=` link names (the same rules as install_link.rs); null for any other. */
function installTarget(link: string): URL | null {
  if (link.length > 6100 || !/^multizone:\/\/install\/?\?/.test(link)) return null;
  const target = new URLSearchParams(link.slice(link.indexOf("?") + 1)).get("url") ?? "";
  try {
    const u = new URL(target);
    return target.length <= 2000 && u.protocol === "https:" && !u.username && !u.password ? u : null;
  } catch {
    return null;
  }
}

export function planIntake(p: ShareIntake | null | undefined): IntakePlan {
  if (!p?.action) return { kind: "none" };
  if (p.action === "chat" || p.action === "board") return { kind: p.action };
  if (p.action === "install") {
    const from = installTarget(p.text ?? "");
    return from ? { kind: "install", link: p.text!, from } : { kind: "none" };
  }
  const text = p.text?.trim() ?? "";
  const subject = p.subject?.trim() ?? "";
  // A link shared from a browser comes with the page's title as the subject.
  const words = subject && !text.includes(subject) ? (text ? `${subject}\n${text}` : subject) : text;
  const files = (p.files ?? []).map(toFile);
  const skipped = p.skipped ?? 0;
  if (!words && files.length === 0 && skipped === 0) return { kind: "none" };
  return { kind: "share", text: words, files, note: skipped ? `${skipped} shared ${skipped === 1 ? "file was" : "files were"} too big or unreadable.` : "" };
}
