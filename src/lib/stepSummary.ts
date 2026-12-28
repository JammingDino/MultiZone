import { canonicalToolName, plainly, wantsTo } from "../components/Message/visuals/families.ts";
import { readJson } from "./exactJson.ts";
import type { Step, ToolStep } from "@/lib/grouping";
import type { ContentPart } from "@/lib/types";

import { cut, inOrder } from "./scripts.ts";
/**
 * Shared analysis of a turn's steps: status, a human label for the activity
 * rail, and whether the step produced something worth showing outside the rail.
 * Lives here rather than in StepBlock so the rail and the expanded per-step
 * cards agree on what a step is and how it went.
 */

/** `stopped`: the user pressed Stop while it ran (error_kind "stopped"), which is not a failure. */
export type StepStatus = "pending" | "running" | "done" | "error" | "warning" | "stopped";

/** Tools whose result renders as a visual the user actually asked for. */
const VISUAL_TOOLS = new Set([
  "plot_function",
  "render_chart",
  "update_plan",
  "exit_plan_mode",
  "present_file",
  "draw_diagram",
  "make_flashcards",
  "make_quiz",
  "make_cheatsheet",
  "scratchpad_write",
  "save_memory",
  // The window is open and waits for you: Hand back must not be folded away.
  "browser_show",
]);

/**
 * Present-participle labels for the built-in tools. Anything missing (MCP
 * tools, tools added later) falls back to the humanized function name, so this
 * map going out of date degrades to "Wsl exec" rather than to nothing.
 */
const TOOL_LABELS: Record<string, string> = {
  gmail_create_draft: "Drafting an email",
  github_comment: "Commenting on GitHub",
  github_add_label: "Labelling on GitHub",
  browser_open: "Opening a page",
  browser_look: "Looking at the page",
  browser_read: "Reading the page",
  browser_click: "Clicking",
  browser_type: "Typing",
  browser_key: "Pressing a key",
  browser_scroll: "Scrolling",
  browser_wait: "Waiting for the page",
  browser_back: "Going back",
  browser_tabs: "Checking the tabs",
  browser_upload: "Uploading a file",
  browser_show: "Opening its browser window",
  browser_hide: "Hiding its browser window",
  browser_close: "Closing the browser",
  ask_user: "Asking a question",
  make_flashcards: "Making flashcards",
  make_quiz: "Making a quiz",
  make_cheatsheet: "Making a cheat sheet",
  scratchpad_write: "Drawing on the scratchpad",
  study_progress: "Checking study progress",
  draft_plan_step: "Writing a plan step",
  enter_plan_mode: "Switching to plan mode",
  exit_plan_mode: "Proposing a plan",
  change_zone: "Switching zone",
  compact_context: "Shortening the chat",
  smart_compact: "Trimming old tool output",
  mark_important: "Marking something important",
  schedule_run: "Scheduling a run",
  list_scheduled_runs: "Listing scheduled runs",
  cancel_scheduled_run: "Cancelling a scheduled run",
  forget_important: "Dropping an important note",
  read_context: "Checking how full the chat is",
  copy_file: "Copying file",
  write: "Writing file",
  create_folder: "Creating folder",
  collect_subagents: "Collecting sub-agents",
  create_skill: "Writing skill",
  delete_file: "Deleting file",
  delete_memory: "Forgetting",
  draw_diagram: "Drawing a diagram",
  board_write: "Drawing on the board",
  render_chart: "Drawing a chart",
  edit: "Editing file",
  execute_code: "Running code",
  extract_url: "Reading page",
  glob: "Finding files",
  get_current_datetime: "Checking the time",
  http_request: "Calling API",
  list_subchats: "Listing sub-agents",
  list_zones: "Listing zones",
  load_skill: "Loading skill",
  move_file: "Moving file",
  plot_function: "Plotting",
  post_note: "Posting to the team board",
  present_file: "Presenting file",
  read: "Reading file",
  read_memory: "Recalling",
  read_subchat: "Reading sub-agent",
  bash: "Running command",
  save_memory: "Remembering",
  grep: "Searching files",
  search_local_files: "Searching files",
  send_subchat_message: "Messaging sub-agent",
  smart_crawl: "Crawling site",
  smart_fetch: "Fetching page",
  smart_search: "Searching the web",
  spawn_subagent: "Starting a sub-agent",
  consult_lead: "Asking the lead",
  tag_chat: "Tagging chat",
  team_status: "Checking the team board",
  terminal_list: "Listing terminals",
  terminal_read: "Watching terminal",
  terminal_start: "Opening terminal",
  terminal_stop: "Closing terminal",
  terminal_write: "Typing into terminal",
  read_plan: "Reading the plan",
  update_plan: "Updating plan",
  update_skill: "Updating skill",
  web_search: "Searching the web",
  wsl_exec: "Running command",
};

/** Argument keys checked, in order, for a short "what it acted on" suffix. */
const TARGET_KEYS = [
  "question",
  "path",
  "file_path",
  "filename",
  "query",
  "command",
  "url",
  "name",
  "expression",
  "source_path",
];

export interface ToolAnalysis {
  name: string;
  args: any;
  /** Plain text of the tool result, or null while it is still running. */
  resultText: string | null;
  /** The result parsed as JSON, when it is JSON. */
  parsed: any;
  isError: boolean;
  errorKind: string | null;
  /**
   * Environment / configuration / timeout failures aren't the model's fault —
   * they're reported as warnings so the user reads them as "something on this
   * machine", not "the AI screwed up".
   */
  isSetupIssue: boolean;
  status: StepStatus;
  /** True when the result renders as a visual (plan, diagram, plot, file). */
  hasVisual: boolean;
}

export function extractToolResultText(json: string): string {
  try {
    const parts = JSON.parse(json) as ContentPart[];
    if (Array.isArray(parts)) {
      return parts
        .filter((p): p is Extract<ContentPart, { type: "text" }> => p.type === "text")
        .map((p) => p.text)
        .join("\n");
    }
  } catch {}
  return json;
}

export function parseJson(s: string | null): any {
  if (s === null) return null;
  try {
    return readJson(s);
  } catch {
    return null;
  }
}

/** What a step card says about a step that didn't run or couldn't finish, though the model did nothing wrong. */
export function setupIssueWords(kind: string, message: string, hint?: string, language?: string): { title: string; text: string } {
  if (kind === "denied")
    // The engine's own words for a no at the approval card; a rule that said no brings its reason.
    return /denied by user/.test(message) ? { title: "You declined this", text: "It didn't run." } : { title: "This wasn't allowed", text: hint || message };
  // Its message is written for the model ("do not call it again").
  if (kind === "unanswered") return { title: "It waited for approval and didn't run", text: "Nobody answered in time." };
  if (kind === "timeout") return { title: "It took too long and was stopped", text: hint || message };
  if (kind === "configuration") return { title: "This zone isn't set up for that tool", text: hint || message };
  return {
    title: language ? `${language} isn't installed on your computer` : "A program it needs isn't installed",
    text: `The model did nothing wrong: your computer needs setting up. ${hint || message}`,
  };
}

/** `app_read` and `app_control` answer a refusal as `{ status, ok: false, result }`, with no `error` of their own. */
function appRefused(name: string, body: any): boolean {
  return (name === "app_read" || name === "app_control") && body?.ok === false;
}

const AGENT_TOOLS = new Set(["spawn_subagent", "send_subchat_message", "collect_subagents"]);

/** How one sub-agent's reply ended. A result stored before 0.23.15 says "stopped" for a failed turn too. */
export function agentEnd(r: any): "failed" | "stopped" | null {
  if (r?.status === "failed" || (r?.status === "stopped" && /^The turn failed/.test(r.stopped ?? ""))) return "failed";
  return r?.status === "stopped" ? "stopped" : null;
}

/** The worst of a spawn's, message's or collect's sub-agents: the call worked, the agent may not have. */
function agentsEnd(name: string, body: any): "error" | "stopped" | null {
  if (!AGENT_TOOLS.has(name)) return null;
  const ends = (Array.isArray(body?.collected) ? body.collected : [body]).map(agentEnd);
  return ends.includes("failed") ? "error" : ends.includes("stopped") ? "stopped" : null;
}

/** A call Stop came before (it was still waiting for an answer): "Ran command" would say it had run. */
export const neverRan = (a: { parsed: any; name: string }) => a.parsed?.ran === false && a.name !== "ask_user"; // a question was asked all the same

export function analyzeToolStep(step: ToolStep): ToolAnalysis {
  const { toolCall, toolResult, pending } = step;
  // A pending block can open before the provider has named the function (some
  // stream the arguments first), so there needs to be something to show until
  // the name lands.
  const name = toolCall.function.name || (pending ? "…" : "unknown tool");
  const resultText = toolResult ? extractToolResultText(toolResult.content) : null;
  const parsed = parseJson(resultText);
  const isError = !!parsed && typeof parsed === "object" && "error" in parsed;
  const errorKind: string | null = isError
    ? ((parsed.error_kind as string | undefined) ?? null)
    : null;
  // A declined approval (0.22.0) is a warning of its own, not a failure.
  const isSetupIssue =
    errorKind === "denied" ||
    errorKind === "unanswered" ||
    errorKind === "environment" ||
    errorKind === "configuration" ||
    errorKind === "timeout";

  let status: StepStatus;
  if (pending) status = "pending";
  else if (!toolResult) status = "running";
  else if (isError) status = errorKind === "stopped" ? "stopped" : isSetupIssue ? "warning" : "error";
  // The app's own API said no (a limit an agent can't raise): the call ran, what it asked for didn't happen.
  else if (appRefused(name, parsed)) status = "error";
  else status = agentsEnd(name, parsed) ?? "done";

  const hasVisual =
    VISUAL_TOOLS.has(name) && !!parsed && typeof parsed === "object" && !isError;

  return {
    name,
    args: parseJson(toolCall.function.arguments),
    resultText,
    parsed,
    isError,
    errorKind,
    isSetupIssue,
    status,
    hasVisual,
  };
}

/** Turns `wsl_exec` into `Wsl exec` — the fallback when a tool has no label. */
function humanize(name: string): string {
  const words = name.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

export function toolLabel(name: string): string {
  if (name === "…" || name === "unknown tool") return "Calling a tool";
  // MCP tools arrive namespaced (`server__tool`); label off the tool part.
  const bare = name.includes("__") ? name.slice(name.lastIndexOf("__") + 2) : name;
  return TOOL_LABELS[canonicalToolName(bare)] ?? humanize(bare);
}

/** What a running step is doing: "Writing file…", and for a tool with no words of its own its name, set apart. */
export function runningWords(name: string): string {
  const own = name.startsWith("mcp__") ? undefined : TOOL_LABELS[canonicalToolName(name)];
  return own ? `${own}…` : `Running “${humanize(name.slice(name.lastIndexOf("__") >= 0 ? name.lastIndexOf("__") + 2 : 0))}”…`;
}

/** A short, single-line "what it acted on" for the rail, or null. */
export function toolTarget(args: any): string | null {
  if (!args || typeof args !== "object") return null;
  for (const key of TARGET_KEYS) {
    const value = args[key];
    if (typeof value !== "string" || !value.trim()) continue;
    const [line, ...more] = value.trim().split(/\r?\n/);
    let text = line!;
    // Paths read better as just their last segment.
    if ((key === "path" || key === "file_path" || key === "source_path") && text.length > 28) {
      const parts = text.split(/[\\/]/);
      text = parts[parts.length - 1] || text;
    }
    return text.length > 48 ? `${cut(text, 47)}…` : more.length ? `${text} …` : text; // a command's other lines are not kept quiet
  }
  return null;
}

const IRREGULAR_PAST: Record<string, string> = {
  Reading: "Read", Writing: "Wrote", Running: "Ran", Making: "Made", Drawing: "Drew",
  Finding: "Found", Forgetting: "Forgot", Thinking: "Thought", Copying: "Copied",
};

/** A finished step's label: "Proposing a plan" → "Proposed a plan". The labels
 *  all lead with a participle; stem + "ed" covers the rest (Updated, Trimmed). */
export function pastTense(label: string): string {
  const [first, ...rest] = label.split(" ");
  if (!first.endsWith("ing")) return label;
  return [IRREGULAR_PAST[first] ?? `${first.slice(0, -3)}ed`, ...rest].join(" ");
}

/** The label the rail shows for a single step, e.g. `Reading file · notes.md`. */
export function stepLabel(step: Step): string {
  if (step.kind === "thinking") return step.label ?? "Thinking";
  const name = step.toolCall.function.name;
  if (!name) return "Calling a tool";
  const label = toolLabel(name);
  // A question still open is shown whole below: its first words cut off say nothing.
  const target = name === "ask_user" && !step.toolResult ? null : toolTarget(parseJson(step.toolCall.function.arguments));
  return target ? `${label} · ${inOrder(target)}` : label;
}

/**
 * A call that has not run, or never did, because it asked first: "Wants to write “notes.md”", "Wanted to run this command · echo hello".
 * `raw`: what the approval shows of its arguments.
 */
export function askLabel(wants: "Wants" | "Wanted", tool: string, raw: string, servers: Parameters<typeof wantsTo>[2]): string {
  const said = `${wants} to ${wantsTo(tool, raw, servers)}`;
  const target = said.includes("“") || tool === "app_control" ? null : toolTarget(parseJson(raw));
  return target ? `${said} · ${inOrder(plainly(target))}` : said;
}

/** Of a turn's steps, the one `asked` waits for, and those after it: calls run one at a time, in order, so they haven't begun. */
export function heldSteps(steps: Step[], asked: { name: string } | undefined): { waits: string | null; later: Set<string> } {
  const all = asked ? steps.filter((s) => s.kind === "tool" && !s.pending && !s.toolResult) as ToolStep[] : [];
  const open = all.filter((s) => s.messageId === all.at(-1)!.messageId); // one of an earlier round was cut off (a crash, then Resume)
  return open[0]?.toolCall.function.name === asked?.name && open.length
    ? { waits: open[0].key, later: new Set(open.slice(1).map((s) => s.key)) }
    : { waits: null, later: new Set() };
}

export interface RunSummary {
  /** The step the rail names — the live one while working, else the last. */
  current: Step;
  /** Steps that failed outright (not setup issues). */
  errors: number;
  /** Steps that hit a host/setup problem. */
  warnings: number;
  /** Steps the user's Stop ended: neither failed nor a setup issue. */
  stopped: number;
  /** Of the warnings, steps that were not allowed: you said no, or a rule did. */
  declined: number;
  /** Tools whose approval nobody answered in time, so they never ran. */
  unanswered: string[];
  /**
   * Tool steps in the run, successful or not. Only used to decide whether
   * *everything* failed (which is what turns the rail red) — the count the rail
   * displays is out of total steps, so it agrees with the step number shown
   * alongside it. Thinking steps aren't counted here; they can't fail.
   */
  toolCount: number;
  /** True while any step in the run is still pending or running. */
  active: boolean;
  /** Steps whose output is lifted out of the rail and always shown. */
  visualSteps: ToolStep[];
}

/** Files an `edit` or `write` step names: its `path`, and each block's in `edits`. */
function editedPaths(a: ToolAnalysis): string[] {
  if (!["edit", "write"].includes(canonicalToolName(a.name)) || !a.args) return [];
  const blocks: any[] = Array.isArray(a.args.edits) ? a.args.edits : [];
  return [a.args.path, ...blocks.map((b) => b?.path)].filter((p): p is string => typeof p === "string");
}

/**
 * An edit refused because the file moved under it (`conflict`, `stale`) that a
 * later step redid on the same file: the redo is the outcome, so the refusal is
 * neither a failure nor a warning. One never redone still counts as failed.
 * The same for a call that only loaded its tool (`loaded`) and was then made again.
 */
function wasRedone(analyses: ToolAnalysis[], i: number): boolean {
  const a = analyses[i];
  if (a.errorKind === "loaded") return analyses.slice(i + 1).some((b) => b.name === a.name);
  if (a.status !== "error" || (a.errorKind !== "conflict" && a.errorKind !== "stale")) return false;
  const paths = editedPaths(a);
  return analyses
    .slice(i + 1)
    .some((b) => b.status === "done" && editedPaths(b).some((p) => paths.includes(p)));
}

/** Keys of the run's tool steps that were refused and then redone ([`wasRedone`]), for the step cards. */
export function redoneKeys(steps: Step[]): Set<string> {
  const tools = steps.filter((s): s is ToolStep => s.kind !== "thinking");
  const analyses = tools.map(analyzeToolStep);
  return new Set(tools.filter((_, i) => wasRedone(analyses, i)).map((s) => s.key));
}

export function summarizeRun(steps: Step[]): RunSummary {
  let errors = 0;
  let warnings = 0;
  let stopped = 0;
  let declined = 0;
  const unanswered: string[] = [];
  let toolCount = 0;
  let active = false;
  let running = false;
  let current: Step = steps[steps.length - 1];
  const visualSteps: ToolStep[] = [];
  const analyses = steps.filter((s): s is ToolStep => s.kind !== "thinking").map(analyzeToolStep);

  for (const step of steps) {
    if (step.kind === "thinking") {
      if (step.streaming) {
        active = true;
        current = step;
      }
      continue;
    }
    const i = toolCount++;
    const a = analyses[i];
    if (a.status === "error" && !wasRedone(analyses, i)) errors++;
    else if (a.status === "warning") warnings++;
    else if (a.status === "stopped") stopped++;
    if (a.errorKind === "denied") declined++;
    if (a.errorKind === "unanswered") unanswered.push(a.name);
    if (a.status === "pending" || a.status === "running") {
      // A round's calls run one at a time, in order: the first with no answer is the one on now.
      if (a.status === "pending" || !running || (current as ToolStep).messageId !== (step as ToolStep).messageId) current = step;
      active = true;
      running ||= a.status === "running";
    }
    if (a.hasVisual) visualSteps.push(step);
  }

  // A plan is a living document — the model rewrites it as it goes, so only the
  // latest `update_plan` is worth showing. Diagrams, plots and presented files
  // are each their own artefact and all stay.
  const lastPlanIdx = visualSteps.reduce(
    (acc, s, i) => (s.toolCall.function.name === "update_plan" ? i : acc),
    -1,
  );
  const deduped =
    lastPlanIdx < 0
      ? visualSteps
      : visualSteps.filter(
          (s, i) => s.toolCall.function.name !== "update_plan" || i === lastPlanIdx,
        );

  return { current, errors, warnings, stopped, declined, unanswered, toolCount, active, visualSteps: deduped };
}

/** How a stored tool result reads in the trace export: a declined approval is declined, a Stop stopped, other errors failed. */
export function resultStatus(body: Record<string, unknown> | null, name: string): "ok" | "error" | "declined" | "stopped" {
  if (appRefused(name, body)) return "error";
  if (!body || !("error" in body)) return agentsEnd(name, body) ?? "ok";
  if (body.error_kind === "denied" || body.error_kind === "unanswered") return "declined";
  return body.error_kind === "stopped" ? "stopped" : "error";
}
