/**
 * On-disk format for an exported skill: YAML frontmatter carrying the fields
 * that live outside the body (name, description) followed by the skill content.
 *
 * Export previously wrote the bare content, so importing on another machine
 * recovered the name from the filename and dropped the description entirely.
 * Files in the old format still import cleanly — they simply have no
 * frontmatter, and the caller's filename fallback supplies the name.
 */
import { fold } from "./foldText.ts";

export type SkillSeed = { name: string; description: string; content: string };

/** What a new skill still needs: an agent picks it by its description and then reads its instructions, so without them it does nothing. */
export const skillNeeds = (s: SkillSeed): string | null =>
  !s.name.trim() ? "Give it a name." : !s.description.trim() ? "Say when an agent should use it." : !s.content.trim() ? "Write its instructions." : null;

/** Quote a scalar so colons/newlines in a description can't break the block. */
function yamlScalar(v: string): string {
  return JSON.stringify(v.replace(/\r?\n/g, " ").trim());
}

export function serializeSkill(name: string, description: string, content: string): string {
  const lines = ["---", `name: ${yamlScalar(name.trim())}`];
  if (description.trim()) lines.push(`description: ${yamlScalar(description.trim())}`);
  lines.push("---", "", content.replace(/^﻿/, ""));
  return lines.join("\n");
}

const FRONTMATTER = /^﻿?---\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/;

/** Read a scalar that may be JSON-quoted (as we write it) or bare (hand-authored). */
function readScalar(raw: string): string {
  const v = raw.trim();
  if (v.startsWith('"') || v.startsWith("'")) {
    try {
      return JSON.parse(v.startsWith("'") ? `"${v.slice(1, -1)}"` : v);
    } catch {
      return v.slice(1, -1);
    }
  }
  return v;
}

export function parseSkill(raw: string, fallbackName: string): SkillSeed {
  const m = FRONTMATTER.exec(raw);
  if (!m) return { name: fallbackName, description: "", content: raw };

  const fields: Record<string, string> = {};
  for (const line of m[1].split(/\r?\n/)) {
    const kv = /^([A-Za-z_][\w-]*)\s*:\s*(.*)$/.exec(line);
    if (kv) fields[kv[1].toLowerCase()] = readScalar(kv[2]);
  }
  return {
    name: fields.name || fallbackName,
    description: fields.description ?? "",
    content: raw.slice(m[0].length),
  };
}

/**
 * A skill's description as one short line for a person. It is written for a model ("Use when the user asks for X…"),
 * so the lead-in goes and it stops at the end of the first thought; a menu still shows the whole text on hover.
 */
export function skillLine(description: string): string {
  const line = description.replace(/\s+/g, " ").trim()
    .replace(/^(?:use|load|apply)(?: this(?: skill)?)? (?:whenever|when|if|for) /i, "")
    .replace(/^the (?:user(?: explicitly)? (?:asks|wants|needs)(?: for| to)?|question is) /i, "")
    .replace(/ \((?:[^()]|\([^()]*\))*\)/g, "")
    .replace(/ — [^—.]* — (?=(?:into|to|for) )/g, " ")
    .split(/[.:;!?](?: |$)| [—–-] | when(?:ever)? /)[0].trim();
  return line ? line[0].toUpperCase() + line.slice(1) : description;
}

/** How well a name answers what was typed after `/`: it starts with it, a word in it does, it is somewhere in it, or only in the description. */
export const nameRank = (name: string, typed: string): number => {
  const n = fold(name), q = fold(typed);
  return n.startsWith(q) ? 0 : n.split(/[^\p{L}\p{N}]+/u).some((w) => w.startsWith(q)) ? 1 : n.includes(q) ? 2 : 3;
};
