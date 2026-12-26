import { useMemo, useState } from "react";
import { ChevronRight, Pin } from "lucide-react";
import { Popover, pointRect } from "@/components/common/Popover";
import { byId } from "@/lib/byId";
import { markInk, mix, paletteOf } from "@/lib/gridTheme";
import { useApp } from "@/store/app";

/**
 * The sidebar's one row shape (0.18.1): projects, chats, boards, branches and the
 * "show more" line are all this height and size, so the list reads as one
 * list rather than a stack of differently-sized ones. `--row-in` moves what is in a row to the right and leaves its box
 * the full width, so the chosen row is marked from the same edge in every list.
 */
export const SIDEBAR_ROW = "group flex h-9 coarse:h-11 w-full shrink-0 cursor-pointer items-center gap-[0.5625rem] rounded-[7px] pl-[calc(0.5625rem+var(--row-in,0rem))] pr-[0.5625rem] text-left text-sm transition-colors";
/** That height in rem, for the empty box that stands for rows out of view. */
export const rowHeight = () => (matchMedia("(pointer: coarse)").matches ? 2.75 : 2.25);
/** A name in the list: near the full text colour, and all of it when it is the one open. */
export const rowTone = (active: boolean) => active
  ? "bg-[color-mix(in_srgb,var(--color-accent)_16%,transparent)] text-[var(--color-text)]"
  : "text-[color-mix(in_srgb,var(--color-text)_86%,var(--color-text-muted))] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]";
/** The colours of the list's small marks, clear on every theme whatever colour was picked: a project's, and a board's pencil. */
export function useMarks() {
  const theme = useApp((s) => s.theme);
  return useMemo(() => {
    const p = paletteOf(theme);
    const project = (x: { accentColor: string | null }) => markInk(x.accentColor ?? p.accent, p);
    return { project, board: (x: { accentColor: string | null } | null | undefined) => (x ? project(x) : markInk(mix(p.accent, p.text, 0.25), p)) };
  }, [theme]);
}

/** The sidebar's one disclosure glyph: points right when closed, down when open. */
export function Disclosure({ open }: { open: boolean }) {
  return (
    <ChevronRight
      size={13}
      className={`shrink-0 transition-transform duration-150 ${open ? "rotate-90" : ""}`}
    />
  );
}

/**
 * A sidebar row's menu, for whoever doesn't try the right button: there under the pointer, always there on a
 * touchscreen, which has no right button (and a long press is not something anyone finds).
 */
export function RowMore({ name, onOpen, place = "" }: { name: string; place?: string; onOpen: (e: React.MouseEvent<HTMLButtonElement>) => void }) {
  return (
    <button
      type="button"
      title="More"
      aria-label={`More for ${name}`}
      onClick={(e) => { e.stopPropagation(); onOpen(e); }}
      className={`hidden h-8 w-8 shrink-0 items-center justify-center rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)] group-hover:flex group-focus-within:flex coarse:flex coarse:h-11 coarse:w-11 ${place}`}
    >
      {/* Three dots drawn by one element: every row has them, and an icon is four. */}
      <span aria-hidden className="h-[3px] w-[13.5px] bg-[radial-gradient(circle,currentColor_1.05px,transparent_1.45px)] bg-[length:4.5px_3px]" />
    </button>
  );
}

/** On a pinned row, in a list that has no Pinned heading to say so. */
export const PinMark = () => <Pin role="img" aria-label="Pinned" size={12} className="shrink-0 text-[var(--color-text-muted)]" />;

/** A row's end: when it was last used, and its menu, which takes the time's place under the pointer so the name keeps its room. */
export function RowEnd({ when, name, onOpen }: { when: string; name: string; onOpen: (e: React.MouseEvent<HTMLButtonElement>) => void }) {
  return (
    <span className="relative -mr-1 flex h-full min-w-8 shrink-0 items-center justify-end coarse:-mr-2">
      <time className="pr-1 text-[0.71875rem] tabular-nums text-[var(--color-text-muted)] group-hover:invisible group-focus-within:invisible coarse:visible! coarse:pr-0">{when}</time>
      <RowMore name={name} onOpen={onOpen} place="absolute right-0 coarse:static" />
    </span>
  );
}

/** The whole of a list past its cap, a press away. */
export function ShowMore({ hidden, onClick }: { hidden: number; onClick: () => void }) {
  return (
    <button data-row="" tabIndex={-1} onClick={onClick}
      className={`${SIDEBAR_ROW} text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}>
      {hidden > 0 ? `Show ${hidden} more` : "Show less"}
    </button>
  );
}

/** A rename finished by key: the box goes, so the focus goes back to its row. */
export function focusRowAfter(box: Element) {
  const row = box.closest<HTMLElement>("[data-row]");
  setTimeout(() => row?.focus());
}

/** Renaming in place, the old name selected so typing replaces it. `onDone(null)` is Escape. */
export function TitleInput({ title, label, onDone }: { title: string; label: string; onDone: (title: string | null) => void }) {
  const [value, setValue] = useState(title);
  return (
    <input
      autoFocus
      value={value}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => onDone(value)}
      aria-label={label}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === "Escape") focusRowAfter(e.currentTarget);
        if (e.key === "Enter") onDone(value);
        if (e.key === "Escape") { e.stopPropagation(); onDone(null); }
      }}
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.stopPropagation()} // a finger on the marked name is after Paste, not the row's own menu, which covered the box
      className="min-w-0 flex-1 rounded bg-[var(--color-bg)] px-1 text-sm ring-1 ring-[var(--color-accent)]"
    />
  );
}

/** The sidebar's right-click menu, for chats and boards. */
export function ContextMenu({
  x,
  y,
  onClose,
  items,
  moveRef,
  head,
  label = "Actions",
}: {
  x: number;
  y: number;
  onClose: () => void;
  items: {
    label: string;
    icon?: React.ReactNode;
    onClick: () => void;
    danger?: boolean;
    /** On or off, for a line that switches something. */
    checked?: boolean;
    submenu?: { label: string; icon?: React.ReactNode; onClick: () => void }[];
  }[];
  moveRef?: React.RefObject<HTMLDivElement | null>;
  /** What the row it opened from says only by a mark: its project. */
  head?: React.ReactNode;
  /** What a screen reader calls the menu. */
  label?: string;
}) {
  // Anchored on the click point and clamped to the window (#12): a right-click
  // near the bottom of a full sidebar used to open a menu whose last entries —
  // Delete among them — were off-screen with no way to scroll to them.
  return (
    <Popover open onClose={onClose} anchorRect={pointRect(x, y)} zIndex={40}
      className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg">
      {head}
      <div role="menu" aria-label={label}>
        {items.map((item, i) => (
          <div key={i} role="none">
            <button
              role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
              aria-checked={item.checked}
              onClick={item.onClick}
              className={`flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)] ${
                item.danger ? "text-[var(--color-danger-ink)]" : ""
              }`}
            >
              {item.icon}
              {item.label}
            </button>
            {item.submenu && (
              <div ref={moveRef} role="group" aria-label={item.label} className="border-t border-[var(--color-border)] py-0.5">
                {item.submenu.map((sub, j) => (
                  <button
                    key={j}
                    role="menuitem"
                    onClick={sub.onClick}
                    className="flex w-full items-center gap-2 px-5 py-1.5 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                  >
                    {sub.icon}
                    {sub.label}
                  </button>
                ))}
              </div>
            )}
          </div>
        ))}
      </div>
    </Popover>
  );
}

/** The project a chat or board is in, at the top of its menu: in the list only a colour says it, and a finger can't hover. */
export function MenuHead({ projectId }: { projectId: string | null | undefined }) {
  const project = useApp((s) => byId(s.projects, projectId));
  const marks = useMarks();
  if (!project) return null;
  return (
    <p className="mb-1 flex items-center gap-2 border-b border-[var(--color-border)] px-3 pb-1.5 pt-0.5 text-xs text-[var(--color-text-muted)]">
      <span className="h-2 w-2 shrink-0 rounded-[2px]" style={{ background: marks.project(project) }} />
      <span className="min-w-0 max-w-[14rem] truncate">In {project.name}</span>
    </p>
  );
}
