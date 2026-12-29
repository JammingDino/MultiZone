import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import type { ShortcutAction } from "./shortcuts.ts";

/**
 * Keyboard plumbing shared by dialogs, menus and Settings' controls (0.21).
 * The decisions are pure and tested (scripts/keyboard.test.mjs); the DOM
 * helpers below them only apply those decisions.
 */

/** What can take keyboard focus, before visibility and tabindex are checked. */
export const FOCUSABLE =
  "button:not(:disabled), [href], input:not(:disabled):not([type='hidden']), select:not(:disabled), textarea:not(:disabled), summary, [tabindex]";

/** Surfaces a global shortcut toggles, and whether each is open right now. */
export type OpenSurfaces = {
  settings: boolean;
  zones: boolean;
  projects: boolean;
  palette: boolean;
  help: boolean;
};

/**
 * Whether a global shortcut fires while a dialog, menu or the palette is up.
 * The surface on top owns the keyboard, so a shortcut only gets through when
 * pressing it closes a surface it opened (Ctrl+K again to leave the palette);
 * Ctrl+N, Ctrl+B and the rest would act on the window behind it.
 */
export function shortcutFires(action: ShortcutAction, layerOpen: boolean, open: OpenSurfaces): boolean {
  if (!layerOpen) return true;
  switch (action) {
    case "openSettings": return open.settings;
    case "openZoneLibrary": return open.zones;
    case "openProjects": return open.projects;
    // The one way in from behind a dialog: the palette opens over Settings.
    case "openCommandPalette": return open.palette || open.settings;
    case "toggleShortcutsHelp": return open.help;
    default: return false;
  }
}

export type Orientation = "horizontal" | "vertical" | "both";

/**
 * Where an arrow, Home or End moves focus in a row or column of `count`
 * items, wrapping at the ends; null for any other key. From nothing focused
 * (`index` -1), forward lands on the first and back on the last.
 */
export function rovingIndex(key: string, index: number, count: number, orientation: Orientation = "both"): number | null {
  if (count <= 0) return null;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  const across = orientation !== "vertical";
  const down = orientation !== "horizontal";
  const fwd = (across && key === "ArrowRight") || (down && key === "ArrowDown");
  const back = (across && key === "ArrowLeft") || (down && key === "ArrowUp");
  if (!fwd && !back) return null;
  if (index < 0 || index >= count) return fwd ? 0 : count - 1;
  return (index + (fwd ? 1 : -1) + count) % count;
}

/**
 * Type-to-jump in a list: the next item after `from` whose label starts with
 * `query`, wrapping; -1 when none does. Repeating one letter steps through the
 * items that start with it, the way a native select does.
 */
export function typeaheadIndex(labels: string[], from: number, query: string): number {
  const q = query.toLowerCase();
  if (!q || !labels.length) return -1;
  const same = [...q].every((c) => c === q[0]);
  // "aaa" means the third item starting with "a", not one starting with "aaa".
  const needle = same ? q[0] : q;
  // A longer query refines the current item; a repeated letter moves past it.
  const start = same ? from + 1 : Math.max(from, 0);
  for (let k = 0; k < labels.length; k++) {
    const i = (start + k + labels.length) % labels.length;
    if (labels[i].trim().toLowerCase().startsWith(needle)) return i;
  }
  return -1;
}

/** Letters typed in one menu within this long of each other make one word (`menu`: its first item, so a sub-menu starts afresh). */
const TYPEAHEAD_MS = 700;
let typed: { text: string; at: number; menu?: unknown } = { text: "", at: 0 };

/** A letter pressed in a menu: the item it jumps to (item `i` has the focus), or null for any other key and for no match. */
export function typeahead(e: { key: string; timeStamp: number }, items: { textContent: string | null }[], i: number): number | null {
  if (e.key.length !== 1 || e.key === " ") return null;
  typed = { text: (typed.menu === items[0] && e.timeStamp - typed.at < TYPEAHEAD_MS ? typed.text : "") + e.key, at: e.timeStamp, menu: items[0] };
  const hit = typeaheadIndex(items.map((el) => el.textContent ?? ""), i, typed.text);
  return hit === -1 ? null : hit;
}

/** On screen and switched on: not in a closed fold, nor in a tab behind another. */
export const drawn = (el: HTMLElement) =>
  !(el as HTMLButtonElement).disabled && el.getClientRects().length > 0 && el.checkVisibility?.({ visibilityProperty: true }) !== false;
export const tabbable = (el: HTMLElement) => el.tabIndex >= 0 && drawn(el);

/** The tabbable elements inside `root`, in document order. */
export function tabbables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(tabbable);
}

/** Tab and Shift+Tab go round the controls of a dialog or menu instead of out to the page behind it. */
export function wrapTab(e: KeyboardEvent | ReactKeyboardEvent<HTMLElement>, panel: HTMLElement) {
  if (e.key !== "Tab" || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || !panel.contains(e.target as Node)) return;
  const items = tabbables(panel);
  if (!items.length) return e.preventDefault();
  // By position, not index: focus can sit on something Tab skips (a
  // radio that is not the group's stop, the panel itself).
  const a = document.activeElement ?? panel;
  const after = (el: Element) => !!(a.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING);
  const wrap = e.shiftKey
    ? !items.some((el) => el !== a && !after(el)) && items[items.length - 1]
    : !items.some((el) => el !== a && after(el)) && items[0];
  if (wrap) {
    e.preventDefault();
    wrap.focus();
  }
}

/**
 * Arrow keys over a group's items. Focus moves; with `select` (a radio group)
 * the item it lands on is also chosen, as native radios do. Items are the
 * group's enabled `selector` matches.
 */
export function rovingKeyDown(
  e: ReactKeyboardEvent<HTMLElement>,
  selector: string,
  { orientation = "both", select = false }: { orientation?: Orientation; select?: boolean } = {},
) {
  if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>(selector)].filter(
    (el) => !(el as HTMLButtonElement).disabled && el.getClientRects().length > 0,
  );
  const at = items.findIndex((el) => el.contains(e.target as Node));
  if (at === -1) return;
  const next = rovingIndex(e.key, at, items.length, orientation);
  if (next === null) return;
  e.preventDefault();
  e.stopPropagation();
  items[next].focus();
  if (select) items[next].click();
}

/**
 * The one Tab stop of a roving group: the chosen item, or the first when
 * nothing is chosen, so the group can always be reached.
 */
export function rovingTab(chosen: boolean, index: number, anyChosen: boolean): 0 | -1 {
  return chosen || (!anyChosen && index === 0) ? 0 : -1;
}

/** A key press as a global-shortcut accelerator for the quick assistant (0.22.2) (`Alt+Space`, `Cmd+Shift+K`), or null for a bare modifier. */
export function acceleratorOf(e: { key: string; code: string; altKey: boolean; ctrlKey: boolean; shiftKey: boolean; metaKey: boolean }, mac: boolean): string | null {
  if (["Alt", "Control", "Shift", "Meta", "OS"].includes(e.key)) return null;
  const key = e.code.startsWith("Key") ? e.code.slice(3) : e.code.startsWith("Digit") ? e.code.slice(5) : e.code;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && (mac ? "Cmd" : "Super")].filter(Boolean);
  // A shortcut with no modifier would swallow that key in every app.
  if (mods.length === 0) return null;
  return [...mods, key].join("+");
}

const MAC_MODS: Record<string, string> = { CmdOrCtrl: "⌘", Cmd: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧" };
/** An accelerator as shortcuts are written here: ⌘⇧Space on a Mac, Ctrl+Shift+Space elsewhere. */
export const acceleratorText = (acc: string, mac: boolean): string =>
  mac ? acc.replace(/\b(CmdOrCtrl|Cmd|Ctrl|Alt|Shift)\+/g, (_, mod: string) => MAC_MODS[mod]!) : acc.replace("CmdOrCtrl", "Ctrl");

/** A key the input method is using for its own word (Enter takes it, Escape drops it, arrows and Tab pick another): not the app's. */
export const imeKey = (e: { key: string; isComposing?: boolean; keyCode?: number }): boolean =>
  (e.isComposing === true || e.keyCode === 229) && /^(Enter|Escape|Tab|Arrow|Page)/.test(e.key);

/** Keeps an input method's keys from every handler in a page. First on the window, and "immediate": menus that listen
 * there too (the slash menu) must not see them either. Each entry page calls it before anything else listens. */
export const holdImeKeys = (page: Window) => page.addEventListener("keydown", (e) => { if (imeKey(e)) e.stopImmediatePropagation(); }, true);

/**
 * The Enter that confirms an IME composition (Japanese, Chinese, Korean input) belongs to the input method:
 * it is never a send, a pick or a submit. Safari reports it after the composition ends, as keyCode 229.
 */
export const imeEnter = (e: { key: string; isComposing?: boolean; keyCode?: number }): boolean =>
  e.key === "Enter" && (e.isComposing === true || e.keyCode === 229);

/** The keyboard is most likely the one on the screen: a phone or tablet, not a computer that can also be touched. */
export const onScreenKeyboard = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

/**
 * Whether this key sends what is in a message box. Enter does, Shift+Enter makes a line. An on-screen keyboard has no
 * Shift+Enter, so there Enter makes the line and the button sends. The "Ctrl+Enter" send key holds everywhere.
 */
export function sendsMessage(e: { key: string; shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }, sendKey: "enter" | "ctrl_enter", onScreen = onScreenKeyboard()): boolean {
  if (e.key !== "Enter") return false;
  return sendKey === "ctrl_enter" || onScreen ? e.ctrlKey || e.metaKey : !e.shiftKey;
}

/** Keys the Windows web view answers itself, as Edge does, when nothing in the app took them: load the page again, find, print, move by a text cursor. */
export const browserKey = (e: { key: string; ctrlKey: boolean; altKey: boolean }): boolean =>
  ["F3", "F5", "F7"].includes(e.key) || (e.ctrlKey && !e.altKey && "fgpr".includes(e.key.toLowerCase()));

/**
 * Keeps those keys from the web view once all of the app has had them: what listens on the page later than this still hears the
 * key first (a chat's find leaves one alone that is already taken), and a box that stops a key on its way, as a board's do,
 * doesn't hand it to the web view.
 */
export function holdBrowserKeys(page: EventTarget) {
  page.addEventListener("keydown", (ev) => {
    const e = ev as KeyboardEvent;
    if (!browserKey(e)) return;
    const hold = () => e.preventDefault();
    for (const stop of ["stopPropagation", "stopImmediatePropagation"] as const) {
      const was = e[stop];
      e[stop] = () => { page.removeEventListener("keydown", hold); hold(); was.call(e); };
    }
    page.addEventListener("keydown", hold, { once: true }); // now, so behind every other one
  }, true);
}

/** Whether the last thing pressed was a key or the mouse, and whether the last pointer was a pen or finger (`keepFocus` keeps it). */
export const lastPress = { key: false, mouse: false, finger: false };
/** A menu opened by a finger or pen has rows a finger tall (styles.css) until it closes: they must not move under a press by the other. */
export const markFinger = (menu: Element | null) => { menu?.toggleAttribute("data-tall", lastPress.finger); };

/** After a press that removes its own button, focus falls to the page. For someone at the keyboard,
 * put it back on the first of these that shows; with `move`, also from where it is now. After a click only the message
 * box takes it, so the next words typed have somewhere to go: a finger would bring up the on-screen keyboard. */
export function focusBack(selector: string, move = false) {
  if (typeof document === "undefined" || !(lastPress.key || lastPress.mouse)) return;
  // What takes the focus may still be on its way (a chat being opened): it is looked for a few times.
  const look = (more: number) => setTimeout(() => {
    // A selection is words being copied: the box would take it away.
    if (!lastPress.key && !getSelection()?.isCollapsed) return;
    if (!move && document.activeElement !== document.body) return;
    const el = [...document.querySelectorAll<HTMLElement>(selector)].find((el) => el.getClientRects().length && el.checkVisibility?.() !== false && (lastPress.key || el.matches("[data-composer]")));
    el?.focus();
    if (more && (!el || document.activeElement !== el)) look(more - 1); // not there yet, or still switched off
  }, 100);
  look(5);
}

/** After stopping, answering or stepping to a chat: that chat's composer, or the approval card in its place. */
export const backToComposer = (chatId: string, move = false) => focusBack(`[data-composer="${chatId}"], [data-approval-key^="${chatId}"][tabindex]`, move);

/** Ctrl+Enter (Cmd on a Mac) in a box it sends or finishes. Elsewhere it maximizes the pane, so a box that uses it takes it. */
export const isModEnter = (e: { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }) =>
  e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey;

/**
 * While what was asked for by a key is still on its way (a screen's chunk, a board being made), what is typed or Enter
 * pressed is held back: it was not meant for the box behind, whose draft it would fill or send. Escape calls `cancel`,
 * where there is one, and goes no further: behind, it may stop an answer. Then keys are held for as long as it takes, as
 * a sign says what is awaited and how to leave it (lib/part.tsx). Returns the release.
 */
export function holdKeys(page: EventTarget = window, cancel?: () => void) {
  let over = false;
  const limit = cancel ? undefined : setTimeout(() => { over = true; }, 3000); // what never arrives must not leave the keyboard dead
  const hold = (e: Event) => {
    const k = e as KeyboardEvent;
    const esc = k.key === "Escape" && !!cancel;
    if (!esc && (over || !(k.key === "Enter" || (!(k.ctrlKey || k.metaKey || k.altKey) && (k.key.length === 1 || k.key === "Backspace" || k.key === "Delete"))))) return;
    k.preventDefault(); k.stopImmediatePropagation();
    if (esc) cancel!();
  };
  const change = (e: Event) => { if (!over) { e.preventDefault(); e.stopImmediatePropagation(); } }; // pasted, undone, dictated
  const press = () => { over = true; }; // on to something else meanwhile: what is typed next is for that
  page.addEventListener("keydown", hold, true);
  page.addEventListener("beforeinput", change, true);
  page.addEventListener("pointerdown", press, true);
  return () => { clearTimeout(limit); page.removeEventListener("keydown", hold, true); page.removeEventListener("beforeinput", change, true); page.removeEventListener("pointerdown", press, true); };
}

/**
 * Enter pressed twice, or held down, on something that closes onto a message box (the palette, a dialog, a menu, a
 * rename) must not also send what waits there: that spends money. So an Enter that reaches a text box within 400 ms of
 * one pressed somewhere else (or taken by the box's own slash menu), with nothing between, goes no further.
 */
export function holdSecondEnter(page: EventTarget, menuUp = () => !!document.querySelector('[role="listbox"][aria-label="Commands and skills"]')) {
  let last: { on: EventTarget | null; menu: boolean; at: number } | null = null;
  page.addEventListener("pointerdown", () => { last = null; }, true);
  page.addEventListener("keydown", (e) => {
    const k = e as KeyboardEvent, on = k.target;
    if (k.key !== "Enter" || k.shiftKey) { if (!["Control", "Meta", "Shift", "Alt"].includes(k.key)) last = null; return; }
    if (last && (on as HTMLElement | null)?.tagName === "TEXTAREA" && (last.menu || last.on !== on) && (k.repeat || k.timeStamp - last.at < 400)) {
      k.preventDefault(); k.stopImmediatePropagation();
      last.at = k.timeStamp; // a third press in the same burst too
      return;
    }
    if (!k.repeat) last = { on, menu: menuUp(), at: k.timeStamp };
  }, true);
}

/** True when focus is in a text-entry surface, where plain keys are content. */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  const tag = el?.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || !!el?.isContentEditable;
}
