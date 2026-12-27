/**
 * Commands and folders as words in a prompt (0.20.1).
 *
 * Claude Code runs a slash command only as the whole message. Here `/name` is
 * a word anywhere a word starts — `/review the parser, then /commit` is one
 * message — and a folder handed to the chat sits in the text as its path. These
 * are the pure parts: where the caret's `/word` is, and how a prompt splits
 * into prose, commands and paths for the composer's overlay and the transcript.
 */

/** A command name, in any script: no spaces, no second slash (so `/usr/bin` is a path, not a command). */
const NAME = /^[\p{L}\p{M}\p{N}_.:-]*$/u;

/**
 * A skill's name as one `/word`: each run of characters a command name cannot
 * hold becomes a hyphen ("Release notes" → "Release-notes"). The skill command
 * list already arrives in this form; this is for comparing a loaded skill's
 * real name against it. `command_name` in `src-tauri/src/tools/skills.rs` must agree.
 */
export function commandName(name: string): string {
  return name.split(/(?:[^\p{L}\p{M}\p{N}_.:-]\p{M}*)+/u).filter(Boolean).join("-");
}

/** The `/word` the caret is in, or null. It must start a word. */
export function slashAt(text: string, caret: number | null): { start: number; end: number; query: string } | null {
  if (caret === null) return null; // nobody has placed it yet
  let start = caret;
  while (start > 0 && !/\s/.test(text[start - 1])) start--;
  let end = caret;
  while (end < text.length && !/\s/.test(text[end])) end++;
  const word = text.slice(start, end);
  if (!word.startsWith("/")) return null;
  const query = text.slice(start + 1, caret);
  if (!NAME.test(word.slice(1))) return null;
  return { start, end, query };
}

/**
 * What a `/word` is: a known command (any case), the start of at least one
 * ("partial", so the composer can show it becoming one), or neither.
 */
export function commandState(word: string, commands: Set<string>): "none" | "partial" | "command" {
  const name = word.slice(1).toLowerCase();
  if (!word.startsWith("/") || !NAME.test(name)) return "none";
  if (commands.has(name)) return "command";
  for (const c of commands) if (c.startsWith(name)) return "partial";
  return "none";
}

/** Path-shaped words in a sent prompt: `C:\…` or `\\server\…`, up to the next space.
 *  The lookbehind keeps the `p://` of a URL from reading as a drive letter; a
 *  UNC path needs its server name, so JSON's escaped `\\\"` is not one. */
export function sentPaths(text: string): string[] {
  return text.match(/(?<![A-Za-z0-9])(?:[A-Za-z]:[\\/]|\\\\(?=[^\\/\s"']))[^\s"']+/g) ?? [];
}

export type Segment = { kind: "text" | "command" | "partial" | "path"; text: string };

/**
 * Split a prompt into prose, known `/commands` (matched case-insensitively,
 * whole words only) and occurrences of the given paths. With a caret, the
 * `/word` being typed there is "partial" while it is the start of a command.
 */
export function segments(text: string, commands: Set<string>, paths: string[] = [], caret?: number): Segment[] {
  const marks: { start: number; end: number; kind: "command" | "partial" | "path" }[] = [];
  const cmd = /(^|\s)\/([\p{L}\p{M}\p{N}_.:-]+)(?=\s|$)/gu;
  for (let m; (m = cmd.exec(text)); ) {
    if (commands.has(m[2].toLowerCase())) {
      const start = m.index + m[1].length;
      marks.push({ start, end: start + 1 + m[2].length, kind: "command" });
    }
  }
  const w = caret === undefined ? null : slashAt(text, caret);
  if (w && commandState(text.slice(w.start, w.end), commands) === "partial") {
    marks.push({ start: w.start, end: w.end, kind: "partial" });
  }
  // Longest first, so a granted folder inside another one marks the longer path.
  for (const p of [...paths].filter(Boolean).sort((a, b) => b.length - a.length)) {
    for (let i = text.indexOf(p); i !== -1; i = text.indexOf(p, i + p.length)) {
      if (!marks.some((m) => i < m.end && i + p.length > m.start)) {
        marks.push({ start: i, end: i + p.length, kind: "path" });
      }
    }
  }
  marks.sort((a, b) => a.start - b.start);
  const out: Segment[] = [];
  let at = 0;
  for (const m of marks) {
    if (m.start > at) out.push({ kind: "text", text: text.slice(at, m.start) });
    out.push({ kind: m.kind, text: text.slice(m.start, m.end) });
    at = m.end;
  }
  if (at < text.length) out.push({ kind: "text", text: text.slice(at) });
  return out;
}

/** The distinct known commands a prompt invokes, in the order they appear. */
export function commandsIn(text: string, commands: Set<string>): string[] {
  const seen: string[] = [];
  for (const s of segments(text, commands)) {
    const name = s.text.slice(1);
    if (s.kind === "command" && !seen.some((n) => n.toLowerCase() === name.toLowerCase())) seen.push(name);
  }
  return seen;
}

/**
 * The prompt with each `/name` word taken out, and the space after it — for a
 * command that acts rather than being sent (`/plan`). Other spacing is left
 * alone, so indented code in the prompt survives.
 */
export function withoutCommand(text: string, name: string): string {
  const word = name.replace(/\./g, "\\.");
  return text.replace(new RegExp(`(^|\\s)/${word}(?=\\s|$)[ \\t]?`, "gi"), "$1").trim();
}

/** Put `insert` in place of `[start, end)`, returning the text and where the caret goes. */
export function replaceRange(text: string, start: number, end: number, insert: string): { text: string; caret: number } {
  return { text: text.slice(0, start) + insert + text.slice(end), caret: start + insert.length };
}

/** `replaceRange` for a `/word` picked when the box read `was` and it reads `now`; null once that word is gone. */
export function replaceTyped(was: string, now: string, start: number, end: number, insert: string) {
  const word = was.slice(start, end);
  const at = now.startsWith(word, start) ? start : now.indexOf(word);
  if (at < 0) return null;
  // Letters typed on at the word's end are part of it.
  const more = now === was ? 0 : /^\S*/.exec(now.slice(at + word.length))![0].length;
  return replaceRange(now, at, at + word.length + more, insert);
}

/**
 * Whether a prompt holds a `/word` or a path, so the composer turns spell-check
 * off (0.22): a textarea cannot skip single words, and `/Release-notes` or
 * `src/lib/x.ts` underlined in red reads as a mistake. A word that starts with
 * `/`, `~/`, `./`, `../` or a drive letter counts, and so does a word with two
 * slashes in it; one slash (`and/or`) does not.
 */
export function holdsCommandOrPath(text: string): boolean {
  return /(^|\s)(~|\.{1,2})?[\\/]\S|(^|\s)[A-Za-z]:[\\/]|\S[\\/]\S*[\\/]\S/.test(text);
}
