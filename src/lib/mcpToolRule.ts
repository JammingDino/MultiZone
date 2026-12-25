// "Tools: as in Approvals / always allow / always deny" for one MCP server (R24), kept in
// the global approvals. An allow names the server as it is now (`toolRule`,
// `<id>@<pin>`), so any edit to the server takes the allow away.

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

type Says = { description: string | null; inputSchema: string | null };

/** Each input a tool takes, by name, in one line; anything else its schema says under "(the rest)". */
function inputs(schema: string | null): Map<string, string> {
  let s: Record<string, unknown> = {};
  try { s = Object(JSON.parse(schema ?? "{}")); } catch { /* not JSON: nothing to list */ }
  const { properties, required, type: _type, ...rest } = s;
  const must = Array.isArray(required) ? required : [];
  const out = new Map(Object.entries(Object(properties)).map(([name, p]) => {
    const { type, description, ...more } = Object(p);
    const facts = [type === undefined ? "" : typeof type === "string" ? type : JSON.stringify(type), must.includes(name) && "required", Object.keys(more).length > 0 && JSON.stringify(more)];
    const said = typeof description === "string" ? description : description && JSON.stringify(description);
    return [name, [facts.filter(Boolean).join(", "), said].filter(Boolean).join(". ") || "anything"];
  }));
  if (Object.keys(rest).length) out.set("(the rest)", JSON.stringify(rest));
  return out;
}

/** What a server changed about a tool: which part, and that part as it was and as it is, a line each, all the server's own words. */
export function toolChange(was: Says, now: Says): { what: string; was: string[]; now: string[] } {
  const said = (was.description ?? "") !== (now.description ?? "");
  const [before, after] = [inputs(was.inputSchema), inputs(now.inputSchema)];
  const names = [...new Set([...before.keys(), ...after.keys()])].filter((n) => before.get(n) !== after.get(n));
  const side = (s: Says, i: Map<string, string>) => {
    const lines = [said ? s.description : "", ...names.map((n) => i.has(n) && `${n}: ${i.get(n)}`)].filter((l): l is string => !!l);
    return !said && !names.length && s.inputSchema ? [s.inputSchema] : lines;
  };
  const takes = !said || names.length > 0;
  return { what: [said && "says it does", takes && "takes"].filter(Boolean).join(" and what it "), was: side(was, before), now: side(now, after) };
}
