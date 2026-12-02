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

/** The message with `/agents` in front, unless it already holds the command. */
export function withAgentsCommand(text: string): string {
  return /(^|\s)\/agents(\s|$)/i.test(text) ? text : `/agents ${text}`.trim();
}

/** A provider on a subscription plan (Claude Code, Codex), where agents use the plan fast. */
export function isPlanProvider(baseUrl: string): boolean {
  return /^cli:\/\/(claude|codex)\b/i.test(baseUrl.trim());
}
