import { useMemo, useRef, useState } from "react";
import { Pencil, X } from "lucide-react";
import { getZoneIcon, GENERATED_PREFIX, ZONE_ICONS, ZONE_ICON_GROUPS, type ZoneIconDef } from "@/lib/zoneIcons";
import { useApp } from "@/store/app";
import { Popover } from "@/components/common/Popover";

/**
 * The app's one icon picker.
 *
 * Zones, projects and anything else that carries an icon choose from the same
 * set, so they get the same control: a trigger showing the current icon on its
 * colour, and a popover with a search box and the grouped grid. It lives in a
 * popover rather than inline because the full grid was otherwise the tallest
 * thing on the form, for what is a one-off choice.
 *
 * Both editors used to hand-roll this and had drifted — the project editor's
 * grid was always open, had no "no results" state and styled selection
 * differently. One component means picking an icon feels the same wherever you
 * do it, and a fix lands in both places.
 */
export function IconPicker({
  value,
  onChange,
  activeColor,
  label = "Icon",
  tile,
  children,
}: {
  /** Stored icon id, or null for the default. */
  value: string | null;
  onChange: (iconId: string | null) => void;
  /** Colour the selected icon is drawn on — the owner's accent. */
  activeColor: string;
  label?: string;
  /** A bare 42 px tile instead of the labelled field (the zone editor's title row). */
  tile?: boolean;
  /** More choices under the grid, e.g. the colour (the zone editor). */
  children?: React.ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [search, setSearch] = useState("");

  // Icons a model drew, first: they were made for something in this app.
  const drawn = useApp((s) => s.generatedIcons);
  const generated = useMemo<ZoneIconDef[]>(
    () =>
      drawn.map((g) => ({
        id: `${GENERATED_PREFIX}${g.id}`,
        icon: getZoneIcon(`${GENERATED_PREFIX}${g.id}`),
        label: g.name,
      })),
    [drawn],
  );
  const groups = useMemo(
    () => (generated.length ? [{ label: "Generated", icons: generated }, ...ZONE_ICON_GROUPS] : ZONE_ICON_GROUPS),
    [generated],
  );

  // null = show the grouped grid; an array = flat search results.
  const filtered = useMemo(() => {
    if (!search.trim()) return null;
    const q = search.toLowerCase();
    return [...generated, ...ZONE_ICONS].filter((i) => i.label.toLowerCase().includes(q));
  }, [search, generated]);

  const SelectedIcon = getZoneIcon(value);


  function pick(iconId: string) {
    // Clicking the current icon clears it, which is the only way back to the
    // default from inside the grid.
    onChange(iconId === value ? null : iconId);
    setOpen(false);
    setSearch("");
  }

  const grid = (icons: typeof ZONE_ICONS) => (
    <div className="grid grid-cols-10 gap-1">
      {icons.map(({ id, icon: IconComp, label: iconLabel }) => (
        <IconSwatch
          key={id}
          IconComp={IconComp}
          label={iconLabel}
          selected={value === id}
          activeColor={activeColor}
          onClick={() => pick(id)}
        />
      ))}
    </div>
  );

  const clear = value && (
    <button
      type="button"
      onClick={() => onChange(null)}
      className="flex items-center gap-1 hover:text-[var(--color-text)]"
    >
      <X size={10} /> {tile ? "Default icon" : "Clear"}
    </button>
  );

  return (
    <div className="relative">
      {tile ? (
        // The 4 Dec review: the tile must look editable. Hover lifts it with a
        // ring, and the pencil badge says so before anyone hovers.
        <button
          ref={buttonRef}
          type="button"
          data-zone-icon-tile=""
          onClick={() => setOpen((v) => !v)}
          title="Change icon and colour"
          aria-label="Change icon and colour"
          className="group relative flex h-[2.625rem] w-[2.625rem] shrink-0 cursor-pointer items-center justify-center rounded-lg ring-offset-2 ring-offset-[var(--color-panel)] transition hover:ring-2 hover:ring-[var(--color-text-muted)] hover:brightness-110 focus-visible:ring-2 focus-visible:ring-[var(--color-accent)]"
          style={{ background: activeColor }}
        >
          <SelectedIcon size={20} color="white" />
          <span className="absolute -bottom-1.5 -right-1.5 flex h-[1.125rem] w-[1.125rem] items-center justify-center rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] text-[var(--color-text-muted)] shadow-sm transition group-hover:scale-110 group-hover:text-[var(--color-text)]">
            <Pencil size={9} />
          </span>
        </button>
      ) : (
      <>
      <div className="mb-1 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
        <span>{label}</span>
        {clear}
      </div>
      <button
        ref={buttonRef}
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center gap-2 rounded border border-[var(--color-border)] px-2 py-1 text-left hover:border-[var(--color-accent)]"
      >
        <span
          className="flex h-[1.625rem] w-[1.625rem] shrink-0 items-center justify-center rounded-md"
          style={{ background: activeColor }}
        >
          <SelectedIcon size={15} color="white" />
        </span>
        <span className="truncate text-xs">
          {value?.startsWith(GENERATED_PREFIX)
            ? generated.find((g) => g.id === value)?.label ?? "Generated"
            : value ?? "Default"}
        </span>
        <span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">Change</span>
      </button>
      </>
      )}

      <Popover
        open={open}
        onClose={() => { setOpen(false); setSearch(""); }}
        anchorRef={buttonRef}
        matchAnchorWidth={!tile}
        zIndex={90}
        className="w-[20rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-2 shadow-xl"
      >
          <div className={`mz-fields ${tile ? "mz-fields-zone" : "mz-fields-project"}`}>
            {tile && (
              <div className="mb-1.5 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
                <span>{label}</span>
                {clear}
              </div>
            )}
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search icons…"
              className="input mb-2 text-xs"
              autoFocus
            />
            <div className="max-h-56 overflow-y-auto rounded border border-[var(--color-border)] p-2">
              {filtered !== null ? (
                filtered.length === 0 ? (
                  <div className="py-2 text-center text-xs text-[var(--color-text-muted)]">
                    No icons found
                  </div>
                ) : (
                  grid(filtered)
                )
              ) : (
                <div className="flex flex-col gap-3">
                  {groups.map((group) => (
                    <div key={group.label}>
                      <div className="mb-1 text-2xs font-medium text-[var(--color-text-muted)]">
                        {group.label}
                      </div>
                      {grid(group.icons)}
                    </div>
                  ))}
                </div>
              )}
            </div>
            {children && <div className="mt-3">{children}</div>}
          </div>
      </Popover>
    </div>
  );
}

function IconSwatch({
  IconComp,
  label,
  selected,
  activeColor,
  onClick,
}: {
  IconComp: React.ComponentType<{ size?: number; color?: string }>;
  label: string;
  selected: boolean;
  activeColor: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={selected} onClick={onClick}
      title={label}
      className={`flex items-center justify-center rounded p-1.5 transition ${
        selected ? "" : "hover:bg-[var(--color-panel-hover)]"
      }`}
      style={selected ? { background: activeColor } : undefined}
    >
      <IconComp size={14} color={selected ? "white" : undefined} />
    </button>
  );
}
