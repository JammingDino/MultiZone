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
    case "read_file":
    case "list_directory":
      return "read";
    case "create_file":
      return "write";
    case "edit_file":
      return "edit";
    case "find_files":
      return "glob";
    case "search_file_text":
      return "grep";
    case "run_command":
      return "bash";
    default:
      return name;
  }
}

/** What a call waiting for a yes would do, whole: its command, the path it touches, else everything it was sent. Read by the tool's
 *  family, so a field the tool doesn't take can't stand in for the one it does. */
export function callText(tool: string, args: Record<string, unknown>): string {
  const str = (k: string) => (typeof args[k] === "string" ? (args[k] as string) : "");
  const family = familyOf(tool);
  const said =
    family === "terminal" ? str(tool === "execute_code" ? "code" : "command") || str("input")
    : family === "file" || family === "diff" || family === "tree" ? (str("from") && str("to") ? `${str("from")} → ${str("to")}` : str("path"))
    : family === "http" && str("url") ? `${(str("method") || "GET").toUpperCase()} ${str("url")}${args.body ? ` ${str("body") || JSON.stringify(args.body)}` : ""}`
    : tool === "app_control" ? `${str("method").toUpperCase()} ${str("path")} ${JSON.stringify(args.body ?? {})}`
    : "";
  const { submits: _said, ...rest } = args;
  return said || JSON.stringify(rest);
}

/** Tools that act in the user's name (Rust `tools::ALWAYS_ASK`): approved only where their whole text is shown, the chat's card. */
export const OUTWARD = ["gmail_create_draft", "github_comment", "github_add_label"];

/** What to show for a call waiting for a yes: the app's own reason for asking, the call itself, and what the model wrote that its tool
 *  doesn't take (Rust `shown_arguments` sorts the three). The last is the model's words, never to be shown as the app's. */
export function askedOf(tool: string, raw: string): { said: string; call: string; extra: string } {
  let args: Record<string, unknown>;
  try {
    args = Object(JSON.parse(raw));
  } catch {
    return { said: "", call: raw, extra: "" };
  }
  const { "other fields": other, "submits (from the agent)": theirs, ...own } = args;
  const extra = [other, theirs].filter((x) => x !== undefined).map((x) => JSON.stringify(x)).join(" ");
  return { said: typeof args.submits === "string" ? args.submits : "", call: callText(tool, own), extra };
}

/** May a card that shows only one line of the call approve it? Not when there is more to read first. */
export function onePress(tool: string, raw: string): boolean {
  const { said, call, extra } = askedOf(tool, raw);
  return !said && !extra && !OUTWARD.includes(tool) && !/[\r\n]|\s{3}/.test(call) && raw.trim().startsWith("{");
}
