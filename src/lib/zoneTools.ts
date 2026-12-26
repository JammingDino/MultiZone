/** Reading and changing the tool ids a zone holds (`toolsEnabled`, a JSON list). Pure. */

export function parseTools(json: string): string[] {
  try {
    const v = JSON.parse(json || "[]");
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
}

/** The start of every tool id one MCP server's tools have in a zone (`mcpToolEnableId`). */
export const serverPrefix = (serverId: string) => `mcp__${serverId.replace(/-/g, "").slice(0, 8)}__`;

/** The zones that hold any of one MCP server's tools. */
export const zonesWith = <Z extends { toolsEnabled: string }>(zones: Z[], serverId: string): Z[] =>
  zones.filter((z) => parseTools(z.toolsEnabled).some((t) => t.startsWith(serverPrefix(serverId))));

/** The list with these tools added or taken out, everything else kept as it was. */
export function withTools(json: string, ids: string[], on: boolean): string {
  const rest = parseTools(json).filter((t) => !ids.includes(t));
  return JSON.stringify(on ? [...rest, ...ids] : rest);
}

/** What has been given of these tools: all, some or none. */
export function toolsOn(json: string, ids: string[]): "all" | "some" | "none" {
  const have = parseTools(json);
  const n = ids.filter((i) => have.includes(i)).length;
  return n === 0 ? "none" : n === ids.length ? "all" : "some";
}
