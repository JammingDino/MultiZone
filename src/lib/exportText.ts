/** Text helpers for exported files. Import-free, so `node --test` loads it directly. */

/** A file name made from a title in any script: "Déjà vu" is `déjà-vu`, "東京" stays; nothing left gives `fallback`. */
export function fileSlug(title: string, fallback: string): string {
  const slug = title.toLowerCase().replace(/[^\p{L}\p{M}\p{N}]+/gu, "-");
  return [...slug.replace(/^-/, "")].slice(0, 60).join("").replace(/-$/, "") || fallback;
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
