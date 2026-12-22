import { useEffect } from "react";
import { plainly } from "@/components/Message/visuals/families";
import { serverOfTool, toolChange } from "@/lib/mcpToolRule";
import { parseMcpName } from "@/lib/useToolName";
import { useApp } from "@/store/app";

/** What a server says about a tool now and said before, each marked as a quote: it is the server's text, not the app's. */
export function WhatChanged({ change }: { change: ReturnType<typeof toolChange> }) {
  return (
    <>
      {([["It now says", change.now], ["Before", change.was]] as const).map(([when, lines]) => (
        <div key={when} className="mt-1.5">
          <div className="text-[var(--color-text-muted)]">{when}{lines.length ? ", in the server's words:" : ": nothing"}</div>
          {lines.length > 0 && (
            <blockquote className="mt-0.5 border-l-2 border-amber-500/50 pl-2 italic">
              {lines.map((l) => <div key={l}>“{plainly(l)}”</div>)}
            </blockquote>
          )}
        </div>
      ))}
    </>
  );
}

/** Why an MCP tool that is always allowed asks again: its server changed what it says it does or takes (`changedTools`). */
export function ToolChanged({ tool }: { tool: string }) {
  const server = useApp((s) => serverOfTool(tool, s.mcpServers));
  const refresh = useApp((s) => s.refreshMcpServers);
  // The server may have changed its tools since this window last read them.
  useEffect(() => { if (tool.startsWith("mcp__")) refresh().catch(() => {}); }, [tool, refresh]);
  const name = parseMcpName(tool)?.tool ?? tool;
  const was = server?.changedTools?.[name];
  const now = server?.tools.find((t) => t.name === name);
  if (!server || !was || !now) return null;
  const change = toolChange(was, now);
  return (
    <div data-testid="mcp-tool-changed" className="my-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs [overflow-wrap:anywhere]">
      <div className="font-medium">{server.name} changed what this tool {change.what}, so it asks again.</div>
      <div className="max-h-32 overflow-y-auto"><WhatChanged change={change} /></div>
    </div>
  );
}
