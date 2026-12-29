import type { ItemText } from "./itemTexts";
import type { ClaudeCodeSetup } from "./types";

/** What Claude Code has here, for the import panel. Import-free, so `node --test` loads it directly. */
export type Agent = ClaudeCodeSetup["agents"][number];
export type Server = ClaudeCodeSetup["mcpServers"][number];

export const agentKey = (a: Agent) => `a:${a.project ?? ""}:${a.name}`;
export const serverKey = (s: Server) => `s:${s.name}:${s.scope}`;

/** Your own setup first (`project: null`), then what lies in each project's folder: that came with the folder, so anyone may have written it. */
export function bySource(found: ClaudeCodeSetup): { project: string | null; agents: Agent[]; servers: Server[] }[] {
  const all = [...found.agents, ...found.mcpServers].map((x) => x.project);
  return [...new Set([null, ...all])].map((project) => ({
    project, agents: found.agents.filter((a) => a.project === project), servers: found.mcpServers.filter((s) => s.project === project),
  }));
}

/** Ticked from the start: your own, and nothing from a project's folder. */
export const ticked = (found: ClaudeCodeSetup): Set<string> =>
  new Set([...found.agents.filter((a) => a.project === null).map(agentKey), ...found.mcpServers.filter((s) => s.project === null).map(serverKey)]);

/** All that an agent brings, to be read first. */
export const agentTexts = (a: Agent, label: (tool: string) => string): ItemText[] =>
  [{ name: "Instructions", text: a.prompt }, { name: a.readOnly ? "Tools, for reading only" : "Tools", text: a.tools.map(label).join("\n") }].filter((t) => t.text.trim());

/** What a server runs or connects to: the one it uses first. */
export function serverTexts(s: Server): ItemText[] {
  const both = [{ name: "Command", text: s.command ?? "" }, { name: "Address", text: s.url ?? "" }];
  return (s.transport === "stdio" ? both : both.reverse()).filter((t) => t.text.trim());
}
