import { readJson } from "../../../lib/exactJson.ts";
import ASKS from "../../../lib/askWords.json" with { type: "json" };

import { inOrder, isolated } from "../../../lib/scripts.ts";
/**
 * Which visual family a tool belongs to (0.13.0).
 *
 * `renderToolOutput` used to be an if-chain covering five tools out of
 * fifty-two; everything else fell through to a wall of escaped JSON. Families
 * are the fix: a tool joins one by adding a line here, and a tool in no family
 * still gets the shaped fallback rather than raw JSON.
 *
 * The map is deliberately exhaustive over the built-in tools even where the
 * family isn't implemented yet — an unimplemented family degrades to the same
 * shaped fallback, and having the intended grouping written down is what stops
 * the next tool being added without one. See docs/TOOL_VISUALS.md.
 */

export type Family =
  | "diff"
  | "file"
  | "tree"
  | "match"
  | "terminal"
  | "web"
  | "page"
  | "http"
  | "agent"
  | "board"
  | "browser"
  | "memory"
  | "skill"
  | "state"
  | "existing";

export const FAMILY: Record<string, Family> = {
  // 1 · diff
  write: "diff",
  edit: "diff",
  // 2 · file card
  read: "file",
  present_file: "existing",
  create_folder: "file",
  move_file: "file",
  copy_file: "file",
  delete_file: "file",
  // 3 · tree — `read` on a directory lands here too; see ToolVisual.
  glob: "tree",
  // 4 · match list
  grep: "match",
  search_local_files: "match",
  // 5 · terminal
  bash: "terminal",
  execute_code: "terminal",
  wsl_exec: "terminal",
  terminal_start: "terminal",
  terminal_write: "terminal",
  terminal_read: "terminal",
  terminal_stop: "terminal",
  terminal_list: "terminal",
  // 6 · web results
  smart_search: "web",
  // 7 · page
  smart_fetch: "page",
  smart_crawl: "page",
  // 8 · http
  http_request: "http",
  // The agent's browser: each step with its screenshot (docs/BROWSER.md).
  browser_open: "browser",
  browser_look: "browser",
  browser_read: "browser",
  browser_click: "browser",
  browser_type: "browser",
  browser_key: "browser",
  browser_scroll: "browser",
  browser_wait: "browser",
  browser_back: "browser",
  browser_tabs: "browser",
  browser_upload: "browser",
  browser_show: "browser",
  browser_hide: "browser",
  browser_close: "browser",
  // 9 · agent
  spawn_subagent: "agent",
  consult_lead: "agent",
  send_subchat_message: "agent",
  collect_subagents: "agent",
  list_subchats: "agent",
  read_subchat: "agent",
  // 10 · team board
  post_note: "board",
  team_status: "board",
  // 11 · memory
  // A one-line "Remembered: …" with undo, lifted out of the rail (0.22).
  save_memory: "existing",
  read_memory: "memory",
  delete_memory: "memory",
  // 12 · skill
  load_skill: "skill",
  create_skill: "skill",
  update_skill: "skill",
  // 13 · state change
  change_zone: "state",
  list_zones: "state",
  tag_chat: "state",
  app_control: "state",
  app_read: "state",
  compact_context: "state",
  smart_compact: "state",
  mark_important: "state",
  schedule_run: "state",
  list_scheduled_runs: "state",
  cancel_scheduled_run: "state",
  forget_important: "state",
  read_context: "state",
  get_current_datetime: "state",
  enter_plan_mode: "state",
  study_progress: "state",
  // 14 · the renderers that already existed
  plot_function: "existing",
  render_chart: "existing",
  draw_diagram: "existing",
  update_plan: "existing",
  exit_plan_mode: "existing",
  make_flashcards: "existing",
  make_quiz: "existing",
  make_cheatsheet: "existing",
  scratchpad_write: "existing",
  ask_user: "existing",
};

export function familyOf(name: string): Family | null {
  return FAMILY[canonicalToolName(name)] ?? null;
}

/**
 * The current name of a tool, given any name it has had. Mirrors
 * `tools::canonical_name` in Rust: the file and shell tools took the names
 * models were trained on in 0.18, and stored history still carries the old ones.
 */
export function canonicalToolName(name: string): string {
  switch (name) {
    case "read_file": case "list_directory": case "list_files": case "ls": return "read";
    case "create_file": case "write_file": case "write_to_file": return "write";
    case "edit_file": case "replace": case "replace_in_file": case "multi_edit": case "multiedit": case "str_replace": return "edit";
    case "find_files": return "glob";
    case "search_file_text": case "search_file_content": case "search_files": return "grep";
    case "run_command": case "run_shell_command": case "execute_command": case "shell": return "bash";
    case "create_directory": case "make_directory": case "mkdir": return "create_folder";
    default:
      return name;
  }
}

/** Characters that show as nothing, or turn the text round them about, as what they are: a name could read as another with them in it. */
export function plainly(text: string): string {
  return text.replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F-\u009F\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180B-\u180F\u200B-\u200F\u2028-\u202E\u2060-\u206F\u3164\uFE00-\uFE0E\uFEFF\uFFA0\uFFF0-\uFFFB\u{E0000}-\u{E0FFF}]/gu, (c) => `<U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}>`);
}

/** Fields where nothing is something: a write with none empties the file. Elsewhere null is how some models leave a field out. */
const EMPTIES = ["content", "new_text"];

type Named = ReadonlyArray<{ id: string; name: string }>;

/** Every field but the ones already `shown`, whole, a line each, the short ones first so a long body doesn't push them out of sight. Text of several lines goes indented under its field's name, so that no line
 *  of it can pass for another field; so do the fields of a field. A zone sent by its id is named, from `zones`. */
export function fieldLines(args: Record<string, unknown>, shown: readonly string[] = [], zones: Named = []): string {
  return Object.entries(args)
    .filter(([k, v]) => !shown.includes(k) && v !== undefined && (v !== null || EMPTIES.includes(k)))
    .map(([key, v]): [string, boolean] => {
      const k = /^[\w. -]+$/.test(key) ? key : JSON.stringify(plainly(key)); // a name can't start a line of its own
      // [the field's line, whether it goes last: a long one, or text of several lines]
      const line = (said: string, big = said.length > 200): [string, boolean] => [said, big];
      if (v === null || v === "") return line(`${k}: (empty)`);
      const zone = /^zone(_id)?$/.test(k) && zones.find((z) => z.id === v);
      if (zone) return line(`zone: “${isolated(plainly(zone.name))}”`);
      if (typeof v === "object" && !Array.isArray(v) && Object.keys(v).length)
        return line(`${k}:\n${fieldLines(Object.fromEntries(Object.entries(v).map(([a, b]) => [a, b ?? ""])), [], zones).replace(/^/gm, "  ")}`);
      const said = plainly(typeof v === "string" ? v : JSON.stringify(v));
      const text = /^(command|code|input|path|from|to|cwd|dir|directory|folder|url)$/.test(k) ? inOrder(said) : said; // other fields are read as words
      return /[\r\n]/.test(text) ? line(`${k}:\n${text.replace(/^/gm, "  ")}`, true) : line(`${k}: ${text}`);
    })
    .sort((a, b) => Number(a[1]) - Number(b[1]))
    .map(([said]) => said)
    .join("\n");
}

/** The field a shell-ish call's command is in. */
export const commandKey = (tool: string, args: Record<string, unknown>): string | undefined =>
  (tool === "execute_code" ? ["code", "input"] : ["command", "code", "input"]).find((k) => typeof args[k] === "string" && args[k]);

/** Variables no rule needs to speak for, as they only change how a program talks (Rust `approvals::harmless_variable`, the same list). */
const HARMLESS = [
  "CI", "DEBUG", "VERBOSE", "NO_COLOR", "FORCE_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "TERM", "COLUMNS", "LINES", "TZ", "LANG", "LANGUAGE", "NODE_ENV",
  "RUST_LOG", "RUST_BACKTRACE", "RUST_TEST_THREADS", "CARGO_TERM_COLOR", "CARGO_INCREMENTAL", "PYTHONUNBUFFERED", "PYTHONDONTWRITEBYTECODE", "PORT",
  "SQLX_OFFLINE", "GIT_TERMINAL_PROMPT",
];
const harmless = (set: string) => HARMLESS.includes(set.split("=")[0]!) || set.startsWith("LC_") || set === "PAGER=cat" || set === "GIT_PAGER=cat";
const SET = /^[A-Za-z_]\w*=(?:"(?:\\[^]|[^"\\])*"|'[^']*'|\\[^]|[^\s"'\\;&|<>()])*(?:\s+|$)/;

/** A command without the variables written before it, and the names of those (and of the call's own `env`) that make it ask whatever rule
 *  there is: each can change what the command runs. */
export function variablesOf(command: string, env?: unknown): { rest: string; ask: string[] } {
  let rest = command.trim().replace(/^env\s+(?=[A-Za-z_]\w*=)/, "");
  const set = env && typeof env === "object" ? Object.entries(env).map(([k, v]) => `${k}=${v}`) : [];
  for (let m = SET.exec(rest); m; m = SET.exec(rest)) {
    set.push(m[0].trim().replace(/["'\\]/g, ""));
    rest = rest.slice(m[0].length);
  }
  // One on its own (`PATH=./x; git status`), or too tangled to take off.
  const left = /^([A-Za-z_]\w*)=/.exec(rest);
  if (left) set.push(`${left[1]}=?`);
  return { rest, ask: [...new Set(set.filter((s) => !harmless(s)).map((s) => s.split("=")[0]!))] };
}

/** The files an `edit` changes: a block's own path beats the one at the top (Rust `filesystem::edit_groups`). */
export function pathsOf(args: Record<string, unknown>): string[] {
  const own = (v: unknown) => (typeof v === "string" ? v.trim() : "");
  const edits = Array.isArray(args.edits) ? (args.edits as Array<Record<string, unknown> | null>) : [];
  return [...new Set((edits.length ? edits.map((e) => own(e?.path) || own(args.path)) : [own(args.path)]).filter(Boolean))];
}

/** What a call waiting for a yes would do, whole: its command, the path it touches or the address it calls, then every other field it was
 *  sent. Read by the tool's family, so a field the tool doesn't take can't stand in for the one it does. */
export function callText(tool: string, args: Record<string, unknown>, zones: Named = []): string {
  const str = (k: string) => (typeof args[k] === "string" ? (args[k] as string) : "");
  const family = familyOf(tool);
  let said = "";
  const shown: string[] = ["submits"];
  const cmd = family === "terminal" ? commandKey(tool, args) : undefined;
  if (cmd) {
    said = str(cmd);
    shown.push(cmd);
  } else if ((family === "file" || family === "diff" || family === "tree") && str("from") && str("to")) {
    said = `${str("from")} → ${str("to")}`;
    shown.push("from", "to");
  } else if ((family === "file" || family === "diff" || family === "tree") && pathsOf(args).length) {
    const paths = pathsOf(args);
    said = paths.join(", ");
    if (paths.includes(str("path").trim())) shown.push("path");
  } else if (family === "http" && str("url")) {
    said = `${(str("method") || "GET").toUpperCase()} ${str("url")}`;
    shown.push("method", "url");
  } else if (tool === "app_control") {
    said = `${str("method").toUpperCase()} ${str("path")} ${JSON.stringify(args.body ?? {})}`;
    shown.push("method", "path", "body");
  }
  if (said) return [inOrder(plainly(said)), fieldLines(args, shown, zones)].filter(Boolean).join("\n");
  const { submits: _said, ...rest } = args;
  return fieldLines(rest, [], zones) || "No arguments.";
}

/** One thing a call sends: its name, its value whole, and whether the value is not text (a number, a list). */
export interface SentField { name: string; value: string; code: boolean }

/** "systemPrompt" reads as "System prompt". A name that isn't a plain one stays as it was sent, in quotes. */
export const fieldName = (k: string) => {
  if (!/^[a-z]\w*$/.test(k)) return JSON.stringify(k);
  const said = k.replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/_+/g, " ").trim().toLowerCase().replace(/\b(api|id|url|usd)\b/g, (w) => w.toUpperCase());
  return said.charAt(0).toUpperCase() + said.slice(1);
};
const isJson = (text: string) => { try { JSON.parse(text); return true; } catch { return false; } };

/** Every field a call sends, whole, for a list a person can read: one inside another by both names, the short ones first. Text that would
 *  read as something else (nothing, a number, spaces at an end) keeps its quotes. */
export function sentFields(args: Record<string, unknown>, above = ""): SentField[] {
  const names = Object.keys(args).map(fieldName);
  return Object.entries(args).flatMap(([k, v], i): SentField[] => {
    const name = above + plainly(names.indexOf(names[i]!) === names.lastIndexOf(names[i]!) ? names[i]! : JSON.stringify(k)); // two that would read alike: as sent
    if (v && typeof v === "object" && !Array.isArray(v) && Object.keys(v).length) return sentFields(v as Record<string, unknown>, `${name} › `);
    const text = typeof v === "string";
    return [{ name, value: plainly(text && v.trim() && (v === v.trim() || v.length > 60) && !isJson(v) ? v : JSON.stringify(v, null, 2)), code: !text }];
  }).sort((a, b) => Number(isLong(a)) - Number(isLong(b)));
}
/** Too long to stand beside its name. */
export const isLong = (f: SentField) => f.value.length > 28 || f.value.includes("\n");

/** Tools that act in the user's name (Rust `tools::ALWAYS_ASK`): approved only where their whole text is shown, the chat's card. */
export const OUTWARD = ["gmail_create_draft", "github_comment", "github_add_label"];

/** What a call that changes the app itself would do, in plain words (Rust `app_words`, the one place they are made). `left`: the fields the
 *  words don't say. `whole`: there are no words for it, so the call itself is shown. */
export interface AppWords { title: string; line: string; left: string[]; whole: boolean }

/** The same for a question the agent wants to ask: the question and its answers. Undefined when it isn't shaped as one, so the call itself shows. */
function questionWords(args: Record<string, unknown>): AppWords | undefined {
  const { questions = [args], ...top } = args;
  if (!Array.isArray(questions) || !questions.length) return;
  const left = new Set(Object.keys(questions[0] === args ? {} : top)), lines: string[] = [];
  for (const q of questions as Array<Record<string, unknown> | null>) {
    const { question, options = [], recommended, ...rest } = q ?? {};
    if (typeof question !== "string" || !question.trim() || !Array.isArray(options) || !options.every((o) => typeof o === "string")) return;
    lines.push(`“${plainly(question.trim())}”${options.length ? ` Answers to pick from: ${options.map((o) => `“${plainly(o)}”${o === recommended ? " (recommended)" : ""}`).join(", ")}.` : ""}`);
    if (recommended !== undefined && !options.includes(recommended as string)) left.add("recommended");
    for (const k of Object.keys(rest)) left.add(k);
  }
  return { title: lines.length === 1 ? "Ask you a question" : `Ask you ${lines.length} questions`, line: lines.join(" "), left: [...left].map((k) => plainly(k.replace(/_/g, " "))), whole: false };
}

/** What to show for a call waiting for a yes: the app's own reason for asking, the call itself, and what the model wrote that its tool
 *  doesn't take (Rust `shown_arguments` sorts the three). The last is the model's words, never to be shown as the app's. */
export function askedOf(tool: string, raw: string, zones: Named = []): { said: string; call: string; extra: string; does?: AppWords; sent?: { to: string; fields: SentField[] } } {
  let args: Record<string, unknown>;
  try {
    args = Object(readJson(raw));
  } catch {
    return { said: "", call: plainly(raw), extra: "" };
  }
  const { "other fields": other, "submits (from the agent)": theirs, "in plain words": given, "in plain words (from the agent)": claimed, ...own } = args;
  const does = tool === "ask_user" ? questionWords(own) : (given as AppWords | undefined);
  const extra = [other, theirs, claimed].filter((x) => x !== undefined).map((x) => JSON.stringify(x)).join(" ");
  // The app's own reason: its names come set apart (Rust `names::isolated`), and stay so.
  const why = typeof args.submits === "string" ? plainly(args.submits).replace(/<U\+(206[68])>((?:(?!<U\+206)[^])*)<U\+2069>/g, (_, hex: string, name: string) => `${String.fromCharCode(parseInt(hex, 16))}${name}\u2069`) : "";
  return { said: why, call: callText(tool, own, zones), extra: plainly(extra), ...(does ? { does, sent: sentOf(tool, own) } : {}) };
}

/** A call the app has words for, taken apart: where it goes, and each field. */
function sentOf(tool: string, args: Record<string, unknown>): { to: string; fields: SentField[] } {
  if (tool !== "app_control") return { to: "", fields: sentFields(args) };
  const { method, path, body, ...rest } = args, flat = !Object.keys(rest).length && Object(body) === body && !Array.isArray(body);
  return { to: plainly(`${String(method).toUpperCase()} ${path}`), fields: sentFields(flat ? (body as Record<string, unknown>) : { ...rest, ...(body === undefined || body === null ? {} : { body }) }) };
}

/** The app's words as lines: a long sentence has its own, short ones share one. Never cut inside “ and ”, where the call's own text is. */
export const wordLines = (line: string): string[] => line.split(/(?<=[.?!…]”?) (?![^“]*”)/).reduce<string[]>((lines, s, i, all) => {
  if (i && s.length < 45 && all[i - 1]!.length < 45) lines.push(`${lines.pop()} ${s}`);
  else lines.push(s);
  return lines;
}, []);

/** A name a model or a tool server chose, inside the app's own sentence: in quote marks it can't close, nothing invisible, its middle cut when long. */
export function quoted(name: string, file = false): string {
  const all = [...new Intl.Segmenter().segment(plainly(name).replace(/["“”]/g, "'").replace(/\s+/g, " ").trim())].map((g) => [...g.segment].slice(0, 16).join("")); // one letter is short too
  return `“${isolated((all.length > 40 ? [...all.slice(0, 24), "…", ...all.slice(-14)] : all).join(""), file)}”`;
}
const baseName = (p: string, parts = 1) => p.replace(/[\\/]+$/, "").split(/[\\/]/).slice(-parts).join("/") || p;

/** The words for a call that has none of its own from the app (`askWords.json`, which Rust reads too for the phone's notification).
 *  The heading only: the whole path and command are shown under it. */
function askWords(tool: string, raw: string, servers: ReadonlyArray<{ id: string; name: string }>): string {
  const mcp = /^mcp__([0-9a-zA-Z]+)__(.+)$/.exec(tool);
  if (mcp) {
    const server = servers.find((s) => s.id.replace(/-/g, "").slice(0, 8) === mcp[1])?.name ?? `MCP server ${mcp[1]}`;
    return `use ${quoted(mcp[2]!.replace(/[_-]+/g, " "))} from ${quoted(server)}`;
  }
  let args: Record<string, unknown> = {};
  try { args = Object(readJson(raw)); } catch { /* not JSON: the words without a name */ }
  const table = ASKS as Record<string, string | string[]>, name = canonicalToolName(tool);
  const words = (args.recursive === true && table[`${name} recursive`]) || table[name];
  if (!words) return `use the tool ${quoted(tool)}`;
  if (typeof words === "string") return words;
  const str = (k: string) => (typeof args[k] === "string" ? (args[k] as string).trim() : "");
  const files = pathsOf(name === "edit" ? args : { path: args.path }); // no other tool takes `edits`
  // A tool that takes a list of addresses reads only the list where there is one (Rust `smart_fetch::run`).
  const urls = words[2] && Array.isArray(args.urls) ? args.urls.filter((u): u is string => typeof u === "string") : [];
  if (urls.length > 1) return words[2]!.replace("{n}", `${Math.min(urls.length, 10)}`);
  let host = "";
  try { host = new URL(urls.length ? urls[0]!.trim() : str("url")).host; } catch { /* no address to name */ }
  const names: Record<string, string> = {
    file: files.length > 1 ? `${files.length} files` : files.length ? quoted(baseName(files[0]!), true) : "",
    from: str("from") && quoted(baseName(str("from")), true),
    to: str("to") && quoted(baseName(str("to"), baseName(str("to")) === baseName(str("from")) ? 2 : 1), true), // moved, not renamed: where to
    host: host && quoted(host, true),
  };
  let missing = false;
  const said = words[0]!.replace(/\{(\w+)\}/g, (_, k: string) => names[k] || ((missing = true), ""));
  return missing ? words[1]! : said;
}

/** What a waiting call would do, as the end of "wants to …": in the app's plain words. */
export function wantsTo(tool: string, raw: string, servers: ReadonlyArray<{ id: string; name: string }> = []): string {
  const title = askedOf(tool, raw).does?.title;
  return title ? title.charAt(0).toLowerCase() + title.slice(1) : askWords(tool, raw, servers);
}

/** The same as a heading, without its question mark. */
export function askTitle(tool: string, raw: string, servers: ReadonlyArray<{ id: string; name: string }> = []): string {
  const said = wantsTo(tool, raw, servers);
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/** May a card that shows only one line of the call approve it? Not when there is more to read first: `call` has a line for each field
 *  beside the command, the path or the address. Nor for an MCP tool: its server may have changed what it does (`ToolChanged`),
 *  and only the whole question says so. */
export function onePress(tool: string, raw: string): boolean {
  const { said, call, extra, does } = askedOf(tool, raw);
  if (does && !does.whole) return !said && !extra && !does.left.length;
  return !said && !extra && !tool.startsWith("mcp__") && !OUTWARD.includes(tool) && !/[\r\n]|\s{3}/.test(call) && raw.trim().startsWith("{");
}
