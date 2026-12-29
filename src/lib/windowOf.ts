// What a tab is as a window on a board. Apart from the rest of The Grid's cards, which the start-up script has no use for.
/** The workspace sections a window can show, each about one chat (src-tauri commands/boards.rs WINDOW_SECTIONS). */
export const WINDOW_SECTIONS = ["browser", "terminals", "files", "plan", "context", "research", "review", "study", "chat"] as const;
export type WindowKind = "section" | "goal" | "goals" | "automations" | "everything" | "plan" | "study" | "file";
/** What tab `tab` is as a window and its name; null for a tab that can't sit on a board (a board, the new-chat screen, the sidebar, Settings, a chat: that is a chat card). */
export function windowOf(tab: string): { kind: WindowKind; name: string; section?: string } | null {
  if (tab.startsWith("@ws:")) {
    const s = tab.slice(4);
    if (!(WINDOW_SECTIONS as readonly string[]).includes(s)) return null;
    const name = { browser: "Browser", terminals: "Terminal", files: "Files", plan: "Plan", context: "Context", research: "Research", review: "Review", study: "Study", chat: "Chat details" }[s] ?? s;
    return { kind: "section", name, section: s };
  }
  if (tab === "goal:all") return { kind: "goals", name: "Goals" };
  if (tab.startsWith("goal:") && tab.length > 5) return { kind: "goal", name: "Goal" };
  if (tab === "@settings:automations") return { kind: "automations", name: "Automations" };
  if (tab === "@everything") return { kind: "everything", name: "Everything" };
  if (tab.startsWith("plan:") && tab.length > 5) return { kind: "plan", name: "Plan" };
  if (tab.startsWith("study:")) return { kind: "study", name: "Study" };
  if (/^(\/|\\\\|[A-Za-z]:[\\/])/.test(tab)) return { kind: "file", name: tab.slice(Math.max(tab.lastIndexOf("/"), tab.lastIndexOf("\\")) + 1) || tab };
  return null;
}
