/**
 * Single source of truth for the app's keyboard shortcuts.
 *
 * `GLOBAL_SHORTCUTS` are handled centrally by `useGlobalShortcuts` (App.tsx)
 * and also rendered in the help modal. `CONTEXTUAL_SHORTCUTS` are behaviours
 * wired up locally (send-on-Enter, scrolling, inline-edit) — documented here so
 * the help modal lists them, but not dispatched by the global handler.
 *
 * Keeping both lists here means the reference the user sees can never drift from
 * what the app actually does.
 */

export const IS_MAC =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform ?? navigator.userAgent);

/** Display glyph for the primary modifier (⌘ on macOS, Ctrl elsewhere). */
export const MOD = IS_MAC ? "⌘" : "Ctrl";
/** The same in front of its key, in a menu or a sentence: ⌘C, Ctrl+C. */
export const MOD_KEY = IS_MAC ? "⌘" : "Ctrl+";

/** Actions the global handler can dispatch. */
export type ShortcutAction =
  | "newChat"
  | "newBoard"
  | "openSettings"
  | "toggleSidebar"
  | "openZoneLibrary"
  | "openProjects"
  | "focusComposer"
  | "openCommandPalette"
  | "prevChat"
  | "nextChat"
  | "reopenTab"
  | "toggleShortcutsHelp";

export type GlobalShortcut = {
  action: ShortcutAction;
  /** Requires the primary modifier (Ctrl/Cmd). */
  mod?: boolean;
  shift?: boolean;
  alt?: boolean;
  /** `KeyboardEvent.key`, matched case-insensitively. */
  key: string;
  /** Keys to render in the help modal. */
  display: string[];
  description: string;
};

export const GLOBAL_SHORTCUTS: GlobalShortcut[] = [
  { action: "newChat", mod: true, key: "n", display: [MOD, "N"], description: "New chat" },
  { action: "newBoard", mod: true, shift: true, key: "b", display: [MOD, "Shift", "B"], description: "New board" },
  { action: "openSettings", mod: true, key: ",", display: [MOD, ","], description: "Open settings" },
  { action: "toggleSidebar", mod: true, key: "b", display: [MOD, "B"], description: "Show / hide the sidebar" },
  { action: "openZoneLibrary", mod: true, key: "l", display: [MOD, "L"], description: "Configure zones (zone library)" },
  { action: "openProjects", mod: true, shift: true, key: "p", display: [MOD, "Shift", "P"], description: "Manage projects" },
  // The palette takes ⌘K, which is where every app that has one puts it, and
  // composer focus moves next door to ⌘J. Worth the relearning: ⌘K reaching a
  // text field the user is usually already in was the weaker binding.
  { action: "openCommandPalette", mod: true, key: "k", display: [MOD, "K"], description: "Command palette" },
  { action: "focusComposer", mod: true, key: "j", display: [MOD, "J"], description: "Focus the message input" },
  { action: "prevChat", alt: true, key: "ArrowUp", display: ["Alt", "↑"], description: "Previous chat" },
  { action: "nextChat", alt: true, key: "ArrowDown", display: ["Alt", "↓"], description: "Next chat" },
  { action: "reopenTab", mod: true, shift: true, key: "t", display: [MOD, "Shift", "T"], description: "Bring back the tab just closed; again, the one before it" },
  { action: "toggleShortcutsHelp", mod: true, key: "/", display: [MOD, "/"], description: "Open this shortcuts reference (also ? outside a text field)" },
];

export type ShortcutGroup = {
  title: string;
  items: { keys: string[]; description: string }[];
};

/**
 * Contextual (locally-wired) shortcuts, for documentation only. These are not
 * dispatched by the global handler — they are behaviours of specific fields or
 * views.
 */
export const CONTEXTUAL_GROUPS: ShortcutGroup[] = [
  {
    title: "Messaging",
    items: [
      { keys: ["Enter"], description: "Send message" },
      { keys: [MOD, "Enter"], description: `Send message (when Send key is ${MOD_KEY}Enter, in Settings → Chat → Send key)` },
      { keys: [MOD, "Enter"], description: "Save an in-progress message edit" },
      { keys: ["Esc"], description: "Cancel a message edit" },
    ],
  },
  {
    title: "Panes",
    items: [
      { keys: [MOD, "←", "→", "↑", "↓"], description: "Move to the pane on that side (in a text field, only while it is empty)" },
      { keys: [MOD, "Shift", "←", "→", "↑", "↓"], description: "Move the pane itself to that side" },
      { keys: [MOD, "Enter"], description: "Maximise the pane or floating window, and put it back (when the text box has no use for it)" },
      { keys: [MOD, "Esc"], description: "Put a maximised pane back (where Windows does not take it for the Start menu)" },
      { keys: [MOD, "Shift", "Enter"], description: "Maximise the pane or floating window, and put it back (always)" },
      { keys: [MOD, "+"], description: "Make the pane bigger (wider, or taller when it is in a column of its own)" },
      { keys: [MOD, "−"], description: "Make the pane smaller" },
      { keys: [MOD, "0"], description: "Even out the panes (the sidebar and workspace keep their width)" },
      { keys: ["F6"], description: "Go to the next pane, or to a notice with Undo while there is one; Shift+F6 the previous pane" },
    ],
  },
  {
    title: "Tabs",
    items: [
      { keys: [MOD, "Tab"], description: `Next tab in the pane (also ${MOD}+PgDn)` },
      { keys: [MOD, "Shift", "Tab"], description: `Previous tab in the pane (also ${MOD}+PgUp)` },
      { keys: [MOD, "1–8"], description: "Go to that tab in the pane" },
      { keys: [MOD, "9"], description: "Go to the pane's last tab" },
      { keys: [MOD, "W"], description: "Close the tab (asks first for a file with unsaved changes)" },
      { keys: ["←", "→", "Home", "End"], description: "On a focused tab: move along the tabs" },
      { keys: ["Enter"], description: "On a focused tab: go into it" },
      { keys: ["Delete"], description: "On a focused tab: close it" },
      { keys: ["Shift", "F10"], description: "On a focused tab: open the pane's ⋯ menu" },
    ],
  },
  {
    title: "Boards",
    items: [
      { keys: ["V", "P", "H", "E", "T", "K", "G", "F"], description: "Select, pen, highlighter, eraser, text, note, lasso, frame" },
      { keys: ["Space", "drag"], description: "Pan the board" },
      { keys: [".", ","], description: "Pick the next or previous item on the board" },
      { keys: ["Shift", ".", ","], description: "Add the next or previous item to what is picked; with Alt instead, move on from the last one added" },
      { keys: ["C"], description: "With two items picked: join them with an arrow, from the first to the second" },
      { keys: ["←", "→", "↑", "↓"], description: "Nudge the selection one unit; with Shift, ten" },
      { keys: ["]", "["], description: "Bring the selection to the front, or send it to the back" },
      { keys: [MOD, "D"], description: "Duplicate the selection" },
      { keys: [MOD, "G"], description: "Group the selection, or ungroup it" },
      { keys: ["Shift", "H"], description: "Flip the selection left to right; Shift+V top to bottom" },
      { keys: ["Shift", "F"], description: "Put a frame around the selection" },
      { keys: ["Shift", "R"], description: "Turn the selection a quarter turn clockwise" },
      { keys: ["Menu key or Shift", "F10"], description: "Open the board menu at the selection (arrows move through it, Escape closes it)" },
      { keys: ["Right click"], description: "A menu for what is under it: group, delete, colour, size, align, lock, pen setups. A long press on touch. Drag to draw a selection" },
      { keys: ["Alt", "1 to 8"], description: "Switch to a saved pen setup" },
      { keys: ["Ctrl or Alt", "drag"], description: "Move without lining up to other items or the grid" },
      { keys: [MOD, "C"], description: `Copy the selection; ${MOD_KEY}X cuts, ${MOD_KEY}V pastes` },
      { keys: ["Two fingers", "tap"], description: "Undo on touch; three fingers redo" },
    ],
  },
  {
    title: "Scrolling",
    items: [
      { keys: ["↑", "↓", "PgUp", "PgDn", "Home", "End"], description: "Scroll the chat (unpins auto-scroll while streaming)" },
    ],
  },
  {
    title: "Settings",
    items: [
      { keys: [MOD, "F"], description: "Search every settings tab (also / outside a field); Esc clears" },
    ],
  },
  {
    title: "Lists & fields",
    items: [
      { keys: ["Enter"], description: "Confirm a rename or inline text field" },
      { keys: ["Esc"], description: "Cancel a rename" },
      { keys: ["↑", "↓", "Home", "End"], description: "In a menu, a model list or Settings' rail: move through it (type a name to jump to it in a menu)" },
      { keys: ["←", "→"], description: "In a set of choices (a segmented control, the themes): pick the next one" },
    ],
  },
  {
    title: "Diagrams",
    items: [
      { keys: [MOD, "Click"], description: "Pan/zoom interaction inside a Mermaid diagram" },
    ],
  },
];

/** The global shortcuts rendered as a display group for the help modal. */
export function globalShortcutsGroup(): ShortcutGroup {
  return {
    title: "App",
    items: [
      ...GLOBAL_SHORTCUTS.map((s) => ({ keys: s.display, description: s.description })),
      { keys: ["Esc"], description: "Close the top-most dialog, menu or popover" },
    ],
  };
}
