import type { FileDiff } from "./types";

/** The `edit` result's unified text (`@@ -a,b +c,d @@`, then ` `/`-`/`+` lines) as a FileDiff. */
export function parseUnified(path: string, text: string): FileDiff | null {
  const hunks: FileDiff["hunks"] = [];
  let oldLine = 0;
  let newLine = 0;
  for (const raw of text.split("\n")) {
    const head = /^@@ -(\d+),(\d+) \+(\d+),(\d+) @@/.exec(raw);
    if (head) {
      oldLine = +head[1];
      newLine = +head[3];
      hunks.push({
        index: hunks.length,
        oldStart: +head[1] - 1,
        oldLen: +head[2],
        newStart: +head[3] - 1,
        newLen: +head[4],
        added: 0,
        removed: 0,
        lines: [],
      });
      continue;
    }
    const hunk = hunks[hunks.length - 1];
    if (!hunk) continue;
    const mark = raw[0];
    const body = raw.slice(1);
    if (mark === "+") {
      hunk.lines.push({ kind: "add", oldLine: null, newLine: newLine++, text: body });
      hunk.added++;
    } else if (mark === "-") {
      hunk.lines.push({ kind: "remove", oldLine: oldLine++, newLine: null, text: body });
      hunk.removed++;
    } else if (mark === " ") {
      hunk.lines.push({ kind: "context", oldLine: oldLine++, newLine: newLine++, text: body });
    }
  }
  if (!hunks.length) return null;
  const added = hunks.reduce((n, h) => n + h.added, 0);
  const removed = hunks.reduce((n, h) => n + h.removed, 0);
  const displayPath = path.split(/[\\/]/).pop() || path;
  return { path, displayPath, change: "modify", added, removed, note: null, hunks };
}

