import type { McpServerView } from "./types";

/** Why a server that is on has nothing to tick in a zone, and what would change that. */
export interface McpGap {
  text: string;
  /** "retry" connects it again, "approve" is in Settings → Connections; null: nothing to do on this device. */
  fix: "retry" | "approve" | null;
}

/** The servers whose command waits for the user's yes, for the notice over the app: one turned off asks for nothing. */
export const awaitingApproval = (servers: McpServerView[]) => servers.filter((s) => s.enabled && s.trust?.state === "pending");

export interface ZoneMcpGroup {
  server: McpServerView;
  /** Null when its tools can be ticked. */
  gap: McpGap | null;
}

/**
 * The zone editor's MCP servers: every one that is on, so a server with no tools
 * to offer says why instead of being missing. What this device can run is the
 * backend's word (`trust.state`), so a paired phone lists the computer's servers.
 */
export function zoneMcpGroups(servers: McpServerView[]): ZoneMcpGroup[] {
  return servers.filter((s) => s.enabled).map((server) => ({ server, gap: gapOf(server) }));
}

function gapOf(s: McpServerView): McpGap | null {
  if (s.trust?.state === "needsComputer") return { text: "Needs a computer: it starts a program, which a phone can't do.", fix: null };
  if (s.tools.length > 0) return null;
  if (s.trust?.state === "pending") return { text: "Waiting for you to approve its command.", fix: "approve" };
  if (s.status.state === "connecting") return { text: "Connecting. Its tools appear here when it answers.", fix: null };
  if (s.status.state === "error") return { text: `Couldn't connect, so its tools aren't known yet. ${s.status.error ?? ""}`.trim(), fix: "retry" };
  if (s.status.state === "connected") return { text: "Connected, but it offers no tools.", fix: "retry" };
  return { text: "Not connected yet, so its tools aren't known.", fix: "retry" };
}
