import { useApp } from "@/store/app";

/** What Connections can open on: its list (null), or one thing's own step. */
export type ConnectTarget = "google" | "search" | "models" | "tools" | `server:${string}`;

/** Settings → Connections, from anywhere: the palette, a menu, or a place that failed because something isn't connected. */
export function openConnections(target: ConnectTarget | null = null) {
  useApp.setState({ settingsTab: "connections", connectTarget: target, zoneLibraryInitialEdit: null });
  useApp.getState().openSettings();
}
