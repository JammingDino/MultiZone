/**
 * What the app's own right-click menu offers where nothing more specific has
 * one (0.22): the webview's menu (Reload, Inspect, Back) is never the app's.
 * Pure, so the choice can be tested apart from the DOM.
 */

export type ContextItem = "cut" | "copy" | "paste" | "selectAll" | "copyLink" | "newChat" | "palette" | "settings";

export interface ContextTarget {
  /** A text field or contenteditable, not disabled. */
  editable: boolean;
  /** That field is read-only: copy and select, never change. */
  readOnly: boolean;
  /** Text is selected (in the field, or on the page). */
  hasSelection: boolean;
  /** The field holds any text, so Select all has something to select. */
  hasText: boolean;
  /** A link was right-clicked. */
  link: boolean;
}

export function contextItems(t: ContextTarget): ContextItem[] {
  if (t.editable) {
    const out: ContextItem[] = [];
    if (t.hasSelection && !t.readOnly) out.push("cut");
    if (t.hasSelection) out.push("copy");
    if (!t.readOnly) out.push("paste");
    if (t.hasText) out.push("selectAll");
    return out;
  }
  const out: ContextItem[] = [];
  if (t.hasSelection) out.push("copy");
  if (t.link) out.push("copyLink");
  // Nothing to act on: the app's own ways in, so a right-click still does something.
  return out.length ? out : ["newChat", "palette", "settings"];
}
