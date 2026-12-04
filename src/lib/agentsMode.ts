/**
 * Sub-agents only when asked (0.24). A zone's tool config holds `agents`:
 * "auto" or "on_request"; a zone without it follows the app setting
 * `agentsDefault`. The backend (`agent_gate.rs`) holds the agent tools back
 * on "on_request" unless the message asks, and `/agents` is the plain way to ask.
 */
export type AgentsMode = "auto" | "on_request";

/** The zone's own `agents` setting, else the app default, else Automatic. */
export function zoneAgentsMode(toolConfig: string | null | undefined, appDefault?: AgentsMode): AgentsMode {
  try {
    const own = JSON.parse(toolConfig || "{}").agents;
    if (own === "auto" || own === "on_request") return own;
  } catch { /* unparseable config: the default */ }
  return appDefault === "on_request" ? "on_request" : "auto";
}

/** The tool config with `agents` set; unchanged while it isn't valid JSON (mid-edit). */
export function setAgentsMode(toolConfig: string, mode: AgentsMode): string {
  try {
    return JSON.stringify({ ...JSON.parse(toolConfig || "{}"), agents: mode });
  } catch {
    return toolConfig;
  }
}

/**
 * The message with `/agents` in front, unless it already holds the command.
 * `compete` (0.23.3): `/agents compete`, which arms a compete run; a message
 * with a bare `/agents` gains the word after it.
 */
export function withAgentsCommand(text: string, compete = false): string {
  if (compete) {
    if (/(^|\s)\/agents\s+compete(\s|$)/i.test(text)) return text;
    const bare = /(^|\s)\/agents(\s|$)/i;
    return bare.test(text) ? text.replace(/(^|\s)\/agents(?=\s|$)/i, "$1/agents compete") : `/agents compete ${text}`.trim();
  }
  return /(^|\s)\/agents(\s|$)/i.test(text) ? text : `/agents ${text}`.trim();
}

/** The chat header's note: null in Automatic, else whether this turn may start agents. */
export function agentsChipLabel(mode: AgentsMode, asked: boolean): string | null {
  if (mode !== "on_request") return null;
  return asked ? "agents allowed" : "agents on request";
}

/** A zone prompt that counts on sub-agents, which Only when I ask holds back on most turns. */
export function promptUsesAgents(prompt: string | null | undefined): boolean {
  return /\bsub[- ]?agents?\b|spawn_subagent/i.test(prompt ?? "");
}

/** A provider on a subscription plan (Claude Code, Codex), where agents use the plan fast. */
export function isPlanProvider(baseUrl: string): boolean {
  return /^cli:\/\/(claude|codex)\b/i.test(baseUrl.trim());
}
