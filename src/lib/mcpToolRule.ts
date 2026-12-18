// "Tools: ask me / always allow / always deny" for one MCP server (R24), kept in
// the global approvals. An allow names the server as it is now (`toolRule`,
// `<id>@<pin>`), so any edit to the server makes its tools ask again.

type Rules = { mcpAllow?: string[]; mcpDeny?: string[] };
type Server = { id: string; toolRule: string };

export type McpToolRule = "ask" | "allow" | "deny";

const mine = (id: string) => (e: string) => e === id || e.startsWith(`${id}@`);

/** The rule for this server's tools, and whether an allow was lost to an edit. */
export function mcpToolRule(rules: Rules, s: Server): { rule: McpToolRule; changed: boolean } {
  if ((rules.mcpDeny ?? []).some(mine(s.id))) return { rule: "deny", changed: false };
  const allow = rules.mcpAllow ?? [];
  if (allow.includes(s.toolRule)) return { rule: "allow", changed: false };
  return { rule: "ask", changed: allow.some(mine(s.id)) };
}

/** The approvals lists with this server's rule set to `rule` (and any old entry for it gone). */
export function withMcpToolRule<T extends Rules>(rules: T, s: Server, rule: McpToolRule): T {
  const allow = (rules.mcpAllow ?? []).filter((e) => !mine(s.id)(e));
  const deny = (rules.mcpDeny ?? []).filter((e) => !mine(s.id)(e));
  if (rule === "allow") allow.push(s.toolRule);
  if (rule === "deny") deny.push(s.id);
  return { ...rules, mcpAllow: allow, mcpDeny: deny };
}

/** The server a qualified tool name (`mcp__<8 hex>__tool`) belongs to. */
export function serverOfTool<S extends { id: string }>(tool: string, servers: S[]): S | undefined {
  const m = /^mcp__([0-9a-f]{8})__/i.exec(tool);
  return m ? servers.find((s) => s.id.replace(/-/g, "").slice(0, 8).toLowerCase() === m[1].toLowerCase()) : undefined;
}
