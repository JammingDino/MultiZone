import { cut } from "./scripts.ts";
/** Text helpers for exported files. Import-free, so `node --test` loads it directly. */

/** A file name made from a title in any script: "Déjà vu" is `déjà-vu`, "東京" stays; nothing left gives `fallback`. */
export function fileSlug(title: string, fallback: string): string {
  // NFC: however an accent was typed, one title makes one name.
  // A mark goes with what it is on: "❤️ list" is "list", without the heart's unseen half.
  const slug = title.normalize("NFC").toLowerCase().replace(/(?:[^\p{L}\p{M}\p{N}]\p{M}*)+/gu, "-");
  return device(cut(slug.replace(/^-/, ""), 60).replace(/-$/, "") || fallback);
}

/** A name Windows keeps for a device (`con`, `LPT1.pdf`) takes a `_` in front, as util/names.rs does. */
const device = (name: string) => (/^(con|prn|aux|nul|conin\$|conout\$|(com|lpt)[0-9¹²³]) *(\.|$)/i.test(name) ? `_${name}` : name);

/** A name kept as it is written (case, spaces, any script), as one file's name on any system, short enough for any ending. */
export function fileBase(title: string, fallback: string): string {
  let name = title.normalize("NFC").replace(/[\\/:*?"<>|\u0000-\u001f\u007f]+/g, "-").trim();
  while (new TextEncoder().encode(name).length > 200) name = [...name].slice(0, -1).join("");
  return device(name.replace(/[. ]+$/, "") || fallback);
}

/** A value for YAML frontmatter, in quotes unless it is plain words. */
export function yamlValue(v: string): string {
  return /^\p{L}[\p{L}\p{M}\p{N} _./()-]*$/u.test(v) && !/ $|^(true|false|null|yes|no|on|off)$/i.test(v) ? v : JSON.stringify(v);
}

/** Markdown with its last code block closed: one from an answer stopped half way would take in all that follows it. */
export function closeFence(text: string): string {
  let open = "";
  for (const line of text.split("\n")) {
    const [, mark, rest] = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line) ?? [];
    if (!mark) continue;
    if (!open) { if (mark[0] === "~" || !rest.includes("`")) open = mark; }
    else if (mark.startsWith(open) && !rest.trim()) open = "";
  }
  return open ? `${text}\n${open}` : text;
}
