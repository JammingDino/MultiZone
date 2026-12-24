import { useEffect, useState } from "react";
import { ClipboardPaste, Command, Copy, Link, Plus, Scissors, Settings, TextSelect } from "lucide-react";
import { Popover, pointRect } from "@/components/common/Popover";
import { contextItems, type ContextItem } from "@/lib/contextMenu";
import { reportError } from "@/lib/reportError";
import { installLongPress } from "@/lib/longPress";
import { MOD_KEY } from "@/lib/shortcuts";
import { useApp } from "@/store/app";

type Field = HTMLInputElement | HTMLTextAreaElement;

const TEXT_INPUTS = new Set(["text", "search", "url", "email", "tel", "password", ""]);

const LABELS: Record<ContextItem, [string, React.ReactNode, string?]> = {
  cut: ["Cut", <Scissors size={14} />, `${MOD_KEY}X`],
  copy: ["Copy", <Copy size={14} />, `${MOD_KEY}C`],
  paste: ["Paste", <ClipboardPaste size={14} />, `${MOD_KEY}V`],
  selectAll: ["Select all", <TextSelect size={14} />, `${MOD_KEY}A`],
  copyLink: ["Copy link", <Link size={14} />],
  newChat: ["New chat", <Plus size={14} />, `${MOD_KEY}N`],
  palette: ["Command palette", <Command size={14} />, `${MOD_KEY}K`],
  settings: ["Settings", <Settings size={14} />, `${MOD_KEY},`],
};

interface Open {
  x: number;
  y: number;
  items: ContextItem[];
  /** The text field right-clicked, which keeps the focus and selection the actions work on. */
  field: Field | HTMLElement | null;
  /** The selection when the menu opened: focusing the menu must not lose it. */
  text: string;
  href: string | null;
}

/**
 * The app's right-click menu wherever nothing more specific has one (0.22).
 * A menu of the app's own (a chat row, a project, a zone card) calls
 * preventDefault in its React handler, which runs before this window listener,
 * so those keep working untouched. A dev build keeps the webview's menu, and
 * its inspector, on Shift+right-click.
 */
export function AppContextMenu() {
  const [menu, setMenu] = useState<Open | null>(null);

  // On a touch screen a long press is the right-click, for every menu at once.
  useEffect(() => installLongPress(), []);

  useEffect(() => {
    function onContextMenu(e: MouseEvent) {
      if (e.defaultPrevented) return;
      if (import.meta.env.DEV && e.shiftKey) return;
      e.preventDefault();
      const target = e.target instanceof Element ? e.target : null;
      const el = target?.closest<HTMLElement>("input, textarea, [contenteditable]") ?? null;
      const field =
        el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && TEXT_INPUTS.has(el.type))
          ? (el as Field)
          : el?.isContentEditable
            ? el
            : null;
      // An input or textarea; a contenteditable has no value of its own.
      const tf = field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement ? field : null;
      const editable = !!field && !tf?.disabled;
      const text = tf
        ? tf.value.slice(tf.selectionStart ?? 0, tf.selectionEnd ?? 0)
        : window.getSelection()?.toString() ?? "";
      const href = target?.closest("a[href]")?.getAttribute("href") ?? null;
      const items = contextItems({
        editable,
        readOnly: editable && !!tf?.readOnly,
        hasSelection: text.length > 0,
        hasText: tf ? tf.value.length > 0 : !!field?.textContent,
        link: !!href && !href.startsWith("#"),
      });
      setMenu({ x: e.clientX, y: e.clientY, items, field: editable ? field : null, text, href });
    }
    window.addEventListener("contextmenu", onContextMenu);
    return () => window.removeEventListener("contextmenu", onContextMenu);
  }, []);

  if (!menu) return null;
  const close = () => setMenu(null);

  async function run(item: ContextItem) {
    const { field, text, href } = menu!;
    close();
    const s = useApp.getState();
    field?.focus();
    try {
      switch (item) {
        case "copy":
          await navigator.clipboard.writeText(text);
          break;
        case "cut":
          await navigator.clipboard.writeText(text);
          // execCommand, not a value write: it keeps undo and fires the input event React listens for.
          document.execCommand("delete");
          break;
        case "paste": {
          const clip = await navigator.clipboard.readText();
          field?.focus();
          document.execCommand("insertText", false, clip);
          break;
        }
        case "selectAll":
          if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) field.select();
          else document.execCommand("selectAll");
          break;
        case "copyLink":
          if (href) await navigator.clipboard.writeText(href);
          break;
        case "newChat":
          s.triggerNewChat(null);
          void s.setActiveChat(null);
          break;
        case "palette":
          s.openCommandPalette();
          break;
        case "settings":
          s.openSettings();
          break;
      }
    } catch (err) {
      reportError(item === "paste" ? "Couldn't read the clipboard" : "Couldn't copy to the clipboard")(err); // only those can fail
    }
  }

  return (
    <Popover
      open
      onClose={close}
      anchorRect={pointRect(menu.x, menu.y)}
      zIndex={80}
      className="min-w-[12.5rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
    >
      <div role="menu" aria-label="Context menu" data-mz-context-menu="">
        {menu.items.map((item) => {
          const [label, icon, keys] = LABELS[item];
          return (
            <button
              key={item}
              role="menuitem"
              // Keep the field's focus and selection: the action works on them.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => void run(item)}
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)] focus:bg-[var(--color-panel-hover)] focus:outline-none"
            >
              {icon}
              <span className="flex-1">{label}</span>
              {keys && <span className="text-xs text-[var(--color-text-muted)]">{keys}</span>}
            </button>
          );
        })}
      </div>
    </Popover>
  );
}
