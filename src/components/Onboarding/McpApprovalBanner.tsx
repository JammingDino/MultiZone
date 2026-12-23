import { openConnections } from "@/lib/connections";
import { awaitingApproval } from "@/lib/zoneMcp";
import { useEffect } from "react";
import { ShieldAlert } from "lucide-react";
import { useApp } from "@/store/app";
import { onMcpStatusChanged } from "@/lib/tauri";

/** Startup notice: an MCP server's command is new or changed, so it has not been started. */
export function McpApprovalBanner() {
  const servers = useApp((s) => s.mcpServers);
  const refresh = useApp((s) => s.refreshMcpServers);
  const openSettings = useApp((s) => s.openSettings);
  const setSettingsTab = useApp((s) => s.setSettingsTab);

  useEffect(() => {
    refresh().catch(() => {});
    const un = onMcpStatusChanged(() => { refresh().catch(() => {}); });
    return () => { un.then((f) => f()).catch(() => {}); };
  }, [refresh]);

  const waiting = awaitingApproval(servers);
  if (waiting.length === 0) return null;
  return (
    <div className="flex items-center gap-2.5 border-b border-amber-500/30 bg-amber-500/10 px-4 py-2 text-xs">
      <ShieldAlert size={15} className="shrink-0 text-amber-500" />
      <div className="flex-1">
        {waiting.length === 1 ? `MCP server "${waiting[0].name}"` : `${waiting.length} MCP servers`} will not start until you approve the command.
      </div>
      <button
        onClick={() => openConnections(waiting.length === 1 ? `server:${waiting[0].id}` : null)}
        className="rounded border border-amber-500/60 px-2 py-1 hover:bg-amber-500/20"
      >
        Review
      </button>
    </div>
  );
}
