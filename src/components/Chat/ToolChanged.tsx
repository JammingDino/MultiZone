import { useEffect } from "react";
import { serverOfTool } from "@/lib/mcpToolRule";
import { parseMcpName } from "@/lib/useToolName";
import { useApp } from "@/store/app";

/** Why an MCP tool that is always allowed asks again: its server changed what it says it does (`changedTools`). */
export function ToolChanged({ tool }: { tool: string }) {
  const server = useApp((s) => serverOfTool(tool, s.mcpServers));
  const refresh = useApp((s) => s.refreshMcpServers);
  // The server may have changed its tools since this window last read them.
  useEffect(() => { if (tool.startsWith("mcp__")) refresh().catch(() => {}); }, [tool, refresh]);
  const name = parseMcpName(tool)?.tool ?? tool;
  if (!server?.changedTools || !(name in server.changedTools)) return null;
  return (
    <p data-testid="mcp-tool-changed" className="my-2 max-h-40 overflow-y-auto rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs [overflow-wrap:anywhere]">
      {server.name} changed what this tool says it does, so it asks again. It now says: {server.tools.find((t) => t.name === name)?.description || "nothing"}
    </p>
  );
}
