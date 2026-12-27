// The Markdown export's turn header, "## Who · <date and time>", as the importer
// reads it (`turn_header` in src-tauri/src/commands/mirror.rs; keep the two alike).

/** True for a line the importer would take as the start of a new turn. */
export function isTurnHeader(line: string): boolean {
  if (!line.startsWith("## ")) return false;
  const at = line.lastIndexOf(" · ");
  if (at < 3) return false;
  const date = line.slice(at + 3).trim();
  return date.length <= 40 && (date.match(/:/g) ?? []).length === 2 && (date.match(/\d/g) ?? []).length >= 6;
}

/**
 * A line in a message that reads as a turn header (a pasted export), or as the
 * heading of the export's own log, gets one more leading backslash, so importing the export keeps the message whole; the
 * importer takes one off. Markdown shows `\##` as "##" text.
 */
export function escapeTurnHeaders(text: string): string {
  return text
    .split("\n")
    .map((l) => {
      const bare = l.replace(/^\\+/, "").replace(/\r$/, "");
      return isTurnHeader(bare) || bare === "## Session log" ? "\\" + l : l;
    })
    .join("\n");
}
