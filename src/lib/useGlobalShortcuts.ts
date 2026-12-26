import { liveChats } from "@/lib/archive";
import { useEffect } from "react";
import { useApp } from "@/store/app";
import { GLOBAL_SHORTCUTS, type GlobalShortcut, type ShortcutAction } from "@/lib/shortcuts";
import { backToComposer, isTyping, shortcutFires } from "@/lib/keyboard";
import { layerOpen } from "@/lib/useDismissOnEscape";
import { newBoard } from "@/components/Sidebar/BoardList";
import { reportError } from "@/lib/reportError";
import { boardOf, chatOf, focusedGroup, HOME_TAB } from "@/lib/tabLayout";

/** Does this event match the shortcut's modifier + key combination? */
function matches(e: KeyboardEvent, s: GlobalShortcut): boolean {
  const mod = e.metaKey || e.ctrlKey;
  if (!!s.mod !== mod) return false;
  if (!!s.shift !== e.shiftKey) return false;
  if (!!s.alt !== e.altKey) return false;
  return e.key.toLowerCase() === s.key.toLowerCase();
}

/**
 * Central keyboard-shortcut handler. Every app-wide shortcut lives in
 * `GLOBAL_SHORTCUTS`; this hook maps each to a store action so the shortcut
 * reference and the behaviour can never drift apart. Modifier-based shortcuts
 * fire even while typing in a field (Ctrl+N still opens a new chat mid-message);
 * the plain `?` help shortcut is suppressed while typing since it's a character.
 */
export function useGlobalShortcuts() {
  useEffect(() => {
    function run(action: ShortcutAction) {
      const s = useApp.getState();
      switch (action) {
        case "newChat":
          s.triggerNewChat(null);
          void s.setActiveChat(null);
          break;
        case "newBoard":
          void newBoard().catch(reportError("Couldn't make the board"));
          break;
        case "openSettings":
          s.settingsOpen ? s.closeSettings() : s.openSettings();
          break;
        case "toggleSidebar":
          s.toggleSidebar();
          break;
        case "openZoneLibrary":
          s.settingsOpen && s.settingsTab === "zones" ? s.closeSettings() : s.openZoneLibrary();
          break;
        case "openProjects":
          s.projectsPanelOpen ? s.closeProjectsPanel() : s.openProjectsPanel();
          break;
        case "focusComposer": {
          // Settings or a file may be the tab in front of the chat, so its
          // composer is not mounted: bring the chat forward, and the composer
          // takes the caret as it mounts (it reads the nonce on mount).
          // A tab behind another stays mounted, hidden: ask for real visibility.
          const shown = [...document.querySelectorAll<HTMLElement>("textarea[data-composer]")].some((t) =>
            t.checkVisibility ? t.checkVisibility({ checkVisibilityCSS: true } as CheckVisibilityOptions) : t.offsetParent !== null,
          );
          // A Settings tab in front clears activeChatId, so fall back on the
          // last chat in the focused pane's strip.
          const back = s.activeChatId ?? focusedGroup(s.tabLayout).tabs.map(chatOf).filter(Boolean).at(-1);
          if (!shown && back) {
            void s.setActiveChat(back, "tab");
            // Once the pane it was hidden in is on screen; a hidden field
            // can't take the caret.
            window.setTimeout(() => useApp.getState().focusComposer(), 50);
          } else s.focusComposer();
          break;
        }
        case "openCommandPalette":
          s.commandPaletteOpen ? s.closeCommandPalette() : s.openCommandPalette();
          break;
        case "prevChat":
        case "nextChat": {
          // Navigate the flat, top-level chat list (subchats excluded — they're
          // read-only). From the home screen, step onto the nearest end.
          const list = liveChats(s.chats, s.projects).filter((c) => !c.parentChatId);
          if (list.length === 0) break;
          const idx = list.findIndex((c) => c.id === s.activeChatId);
          let next: number;
          if (idx === -1) {
            next = action === "nextChat" ? 0 : list.length - 1;
          } else {
            next = action === "nextChat" ? idx + 1 : idx - 1;
            if (next < 0 || next >= list.length) break; // stop at the ends
          }
          // Stepping moves the one view along whatever "Clicking a chat" is
          // set to: a tab per keypress would bury the tabs the user opened.
          void s.setActiveChat(list[next].id, "here");
          backToComposer(list[next].id); // the box the focus was in went with the chat before
          break;
        }
        case "reopenTab":
          s.reopenTab();
          break;
        case "toggleShortcutsHelp":
          s.shortcutsHelpOpen ? s.closeShortcutsHelp() : s.openShortcutsHelp();
          break;
      }
    }

    function onKeyDown(e: KeyboardEvent) {
      // Plain "?" opens the reference, unless the user is typing.
      if (e.key === "?" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        if (isTyping(e.target) || layerOpen()) return;
        e.preventDefault();
        useApp.getState().openShortcutsHelp();
        return;
      }
      for (const s of GLOBAL_SHORTCUTS) {
        if (matches(e, s)) {
          // A dialog, menu or the palette on top owns the keyboard.
          const st = useApp.getState();
          const open = {
            settings: st.settingsOpen,
            zones: st.settingsOpen && st.settingsTab === "zones",
            projects: st.projectsPanelOpen,
            palette: st.commandPaletteOpen,
            help: st.shortcutsHelpOpen,
          };
          if (!shortcutFires(s.action, layerOpen(), open)) {
            // Still not the webview's (Ctrl+N, Ctrl+P), but Alt+↓ stays a
            // select's way to open.
            if (s.mod) e.preventDefault();
            return;
          }
          e.preventDefault();
          run(s.action);
          return;
        }
      }
      // A chat or board just picked with the mouse leaves the focus on its row or tab: typing goes to that chat's box
      // (T203), a board's letters to the board (T229). So does a tab closed or a zone picked, which leave it on the page or
      // on a button (T337): a letter does nothing there.
      const at = e.target as Element, loose = at === document.body || at.matches?.('[data-row], [data-trellis-part="tab"]');
      if (e.key.length === 1 && e.key !== " " && !e.metaKey && !e.ctrlKey && !e.altKey && !e.defaultPrevented && !layerOpen()
        && (loose || at.matches?.("button"))) {
        const front = focusedGroup(useApp.getState().tabLayout).active, id = loose && boardOf(front);
        // The key itself is left alone, so it lands in the box that now has the focus.
        if (chatOf(front) || front === HOME_TAB) useApp.getState().focusComposer();
        const board = id && document.querySelector<HTMLElement>(`[data-board-tab="${id}"]`);
        if (board) { // the board hears keys on itself, and this one is already on its way to the row: send it again
          e.preventDefault();
          board.focus({ preventScroll: true });
          board.dispatchEvent(new KeyboardEvent("keydown", e));
        }
      }
    }

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
