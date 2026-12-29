import { wholeNumber } from "@/lib/wholeNumber";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronDown, Search } from "lucide-react";
import type { ApprovalCategory, ApprovalPolicy } from "@/lib/types";
import { rovingKeyDown, rovingTab } from "@/lib/keyboard";
import { TypedLines, useTyped } from "@/components/common/Typed";

/**
 * A radio group from the keyboard (0.21): one Tab stop, the arrows move the
 * choice, as native radios do.
 */
export const radioKeys = (e: React.KeyboardEvent<HTMLElement>) => rovingKeyDown(e, "[role=radio]", { select: true });

/** A labelled checkbox row used by the export selector. */
export function CheckLine({
  label, hint, checked, onChange,
}: { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="flex cursor-pointer items-center gap-2 text-xs coarse:min-h-10">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
      {hint && <span className="text-[var(--color-text-muted)]">— {hint}</span>}
    </label>
  );
}

/**
 * Per-row picker for one collection. `selected === null` means "all", which is
 * kept distinct from "every id happens to be listed" so rows added later stay in.
 */
export function PickList({
  title, rows, selected, onToggle, onAll,
}: {
  title: string;
  rows: { id: string; name: string }[];
  selected: string[] | null;
  onToggle: (id: string) => void;
  onAll: (on: boolean) => void;
}) {
  if (rows.length === 0) return null;
  const isOn = (id: string) => selected === null || selected.includes(id);
  const count = selected === null ? rows.length : selected.length;
  return (
    <div>
      <div className="mb-1 flex items-center justify-between">
        <span className="text-2xs font-medium text-[var(--color-text-muted)]">
          {title} ({count}/{rows.length})
        </span>
        <div className="flex gap-2 text-2xs">
          <button onClick={() => onAll(true)} className="text-[var(--color-accent)] hover:underline">All</button>
          <button onClick={() => onAll(false)} className="text-[var(--color-accent)] hover:underline">None</button>
        </div>
      </div>
      <div className="flex max-h-[7.5rem] flex-col gap-0.5 overflow-y-auto">
        {rows.map((r) => (
          <label key={r.id} className="flex cursor-pointer items-center gap-2 text-xs coarse:min-h-10">
            <input type="checkbox" checked={isOn(r.id)} onChange={() => onToggle(r.id)} />
            <span className="truncate">{r.name}</span>
          </label>
        ))}
      </div>
    </div>
  );
}

// ─── Shared components ────────────────────────────────────────────────────────

/** Standard section block: title, optional help text, and consistent spacing. */
function Section({ title, help, children }: { title: string; help?: React.ReactNode; children?: React.ReactNode }) {
  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">{title}</h3>
      {help && <p className="mb-3 text-xs text-[var(--color-text-muted)]">{help}</p>}
      {children}
    </section>
  );
}

/** Styled <select> matching the app's input chrome — replaces bare native selects. */
export function SettingSelect({
  value, onChange, children, className = "", disabled, label,
}: {
  value: string;
  /** Its name, when no label element wraps it. */
  label?: string;
  onChange: (v: string) => void;
  children: React.ReactNode;
  className?: string;
  disabled?: boolean;
}) {
  return (
    <div className={`relative ${className}`}>
      <select
        value={value}
        aria-label={label}
        onChange={(e) => onChange(e.target.value)}
        disabled={disabled}
        className="w-full appearance-none rounded border border-[var(--color-border)] bg-[var(--color-panel)] py-2 pl-3 pr-8 text-sm outline-none focus:border-[var(--color-accent)] disabled:opacity-50"
      >
        {children}
      </select>
      <ChevronDown size={14} className="pointer-events-none absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--color-text-muted)]" />
    </div>
  );
}

/**
 * A group of mutually-exclusive options — the settings counterpart to
 * [`ToggleRow`], for a choice with more than two states or one that needs a line
 * of explanation per option.
 *
 * This markup was hand-copied ten times across this file and had drifted in
 * padding and in whether an option could carry a description, so two settings
 * screens away from each other looked subtly different. One component, one look.
 *
 * `layout` is only about shape: `row` for two or three short labels side by
 * side, `column` when the descriptions need the width. `align` centres a row of
 * bare values (a numeric choice) where a label with prose reads better left.
 */
/**
 * A segmented control's two states. The selected one is a quiet fill rather
 * than the accent (0.18.3): a page of seven "Inherit"s in solid accent was the
 * loudest thing in Settings, and accent is what a switch that is on looks like.
 */
const SEG_ON = "bg-[var(--color-panel-hover)] font-medium text-[var(--color-text)]";
const SEG_OFF = "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]";

/** Its name for a screen reader: the row it is the choice of, else the nearest heading above it. */
const nameChoice = (el: HTMLElement | null) => {
  let at = el?.parentElement;
  while (at && !at.matches('[role="group"][aria-label]') && !at.querySelector("h3")) at = at.parentElement;
  const name = at?.getAttribute("aria-label") ?? at?.querySelector("h3")?.textContent;
  if (name) el!.setAttribute("aria-label", name);
};

export function OptionCards<T extends string | number>({
  value,
  onChange,
  options,
}: {
  value: T;
  onChange: (value: T) => void;
  /** `[value, label]`, `[value, label, description]`, or with a small picture of it as well: then cards in a grid. */
  options: readonly (readonly [T, string] | readonly [T, string, string] | readonly [T, string, string, ReactNode])[];
  /** Kept for callers; the shape now follows whether options are described. */
  layout?: "row" | "column";
  align?: "left" | "center";
}) {
  const anyChosen = options.some((o) => o[0] === value);
  // Bare values are a segmented control: one line, the choice readable at a
  // glance (0.18.3). They were a row of full-width cards, which made "Enter or
  // Ctrl+Enter" the heaviest thing on its page.
  if (options.every((o) => o.length === 2)) {
    return (
      <div ref={nameChoice} role="radiogroup" onKeyDown={radioKeys} className="inline-flex flex-wrap overflow-hidden rounded border border-[var(--color-border)] text-sm">
        {options.map(([val, label], i) => (
          <button
            key={val}
            role="radio"
            aria-checked={value === val}
            tabIndex={rovingTab(value === val, i, anyChosen)}
            onClick={() => onChange(val)}
            className={`px-3 py-1.5 ${value === val ? SEG_ON : SEG_OFF}`}
          >
            {label}
          </button>
        ))}
      </div>
    );
  }
  if (options.every((o) => o.length === 4)) {
    return (
      <div ref={nameChoice} role="radiogroup" onKeyDown={radioKeys} className={`grid ${options.length === 6 ? "grid-cols-3" : "grid-cols-4"} narrow:grid-cols-2 gap-3`}>
        {options.map(([val, label, description, picture], i) => (
          <button
            key={val}
            role="radio"
            aria-checked={value === val}
            tabIndex={rovingTab(value === val, i, anyChosen)}
            onClick={() => onChange(val)}
            className={`flex min-w-0 flex-col gap-1.5 rounded-lg p-1.5 text-left transition-shadow ${
              value === val ? "ring-2 ring-[var(--color-accent)]" : "ring-1 ring-[var(--color-border)] hover:ring-[var(--color-text-muted)]"
            }`}
          >
            {picture}
            <span className="px-0.5 text-sm">{label}</span>
            <span className="px-0.5 text-xs text-[var(--color-text-muted)]">{description}</span>
          </button>
        ))}
      </div>
    );
  }
  // Described options are a radio list: a dot, the label, the line of
  // explanation beside it — no box around each.
  return (
    <div ref={nameChoice} role="radiogroup" onKeyDown={radioKeys} className="flex flex-col">
      {options.map(([val, label, description], i) => (
        <button
          key={val}
          role="radio"
          aria-checked={value === val}
          tabIndex={rovingTab(value === val, i, anyChosen)}
          onClick={() => onChange(val)}
          className="-mx-2 flex items-baseline gap-2.5 rounded px-2 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)]"
        >
          <span
            className={`relative top-0.5 h-3.5 w-3.5 shrink-0 self-start rounded-full border ${
              value === val ? "border-[4px] border-[var(--color-accent)]" : "border-[var(--color-border)]"
            }`}
          />
          <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
            <span className={value === val ? "text-[var(--color-text)]" : ""}>{label}</span>
            {description && <span className="text-xs text-[var(--color-text-muted)]">{description}</span>}
          </span>
        </button>
      ))}
    </div>
  );
}

/** One choice of a few short values, on a line with its name: the choosing counterpart of `ToggleRow`. */
export function ChoiceRow<T extends string | number>({ label, description, ...choice }: {
  label: string;
  description?: ReactNode;
  value: T;
  onChange: (value: T) => void;
  options: readonly (readonly [T, string])[];
}) {
  return (
    <div role="group" aria-label={label} className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 py-1.5">
      <div className="min-w-0 flex-1 basis-40">
        <div className="text-sm">{label}</div>
        {description && <div className="mt-0.5 text-2xs text-[var(--color-text-muted)]">{description}</div>}
      </div>
      <OptionCards {...choice} />
    </div>
  );
}

/**
 * The eight categories, in the order someone reads them: what an agent looks
 * at, then what it changes, then what it reaches (0.14.2).
 */
const APPROVAL_CATEGORIES: [ApprovalCategory, string, string][] = [
  ["read", "Read", "Open files, search, read memory or another agent's work."],
  ["edit", "Edit", "Write, move, copy or delete files."],
  ["shell", "Shell", "Run commands and code, use a terminal."],
  ["web", "Web", "Search, read pages, call web addresses."],
  ["mcp", "MCP", "Any tool from an MCP server."],
  ["spawn", "Sub-agents", "Start a sub-agent or hand it work."],
  ["state", "MultiZone itself", "Change settings, memories, skills, zones, tags."],
  ["submit", "Submit, sign in, pay", "A browser step that sends a form, signs in, pays, deletes, publishes or sends something. Default asks."],
];

/**
 * Three states per category, and the third one matters: *inherit* is not the
 * same as *ask*. An install that never touches this panel has to keep behaving
 * exactly as it did, which means "undecided" has to be representable.
 */
export function ApprovalCategoryGrid({
  value,
  onChange,
  compact,
}: {
  value: ApprovalPolicy;
  /** `apply` makes the same change to the policy as it is by then, where another choice may still be on its way. */
  onChange: (next: ApprovalPolicy, apply: (now: ApprovalPolicy) => ApprovalPolicy) => void;
  compact?: boolean;
}) {
  function set(cat: ApprovalCategory, next: boolean | undefined) {
    const apply = (now: ApprovalPolicy) => {
      const categories = { ...now.categories };
      if (next === undefined) delete categories[cat];
      else categories[cat] = next;
      return { ...now, categories };
    };
    onChange(apply(value), apply);
  }

  return (
    <div className="divide-y divide-[var(--color-border)]">
      {APPROVAL_CATEGORIES.map(([cat, label, description]) => {
        const current = value.categories[cat];
        return (
          <div key={cat} className="flex items-center gap-3 py-2">
            <div className="min-w-0 flex-1">
              <div className="text-xs font-medium">{label}</div>
              {!compact && (
                <div className="mt-0.5 text-2xs text-[var(--color-text-muted)]">{description}</div>
              )}
            </div>
            <div role="radiogroup" aria-label={label} onKeyDown={radioKeys} className="flex shrink-0 overflow-hidden rounded border border-[var(--color-border)] text-2xs">
              {([
                [undefined, "Default"],
                [false, "Ask"],
                [true, "Allow"],
              ] as [boolean | undefined, string][]).map(([state, text]) => (
                <button
                  key={text}
                  role="radio"
                  aria-checked={current === state}
                  tabIndex={current === state ? 0 : -1}
                  onClick={() => set(cat, state)}
                  className={`px-2 py-1 ${current === state ? SEG_ON : SEG_OFF}`}
                >
                  {text}
                </button>
              ))}
            </div>
          </div>
        );
      })}
    </div>
  );
}

/** A newline-separated prefix list, edited as text because that is how people
 * think about a list of commands. Blank lines are dropped on the way out. */
export function PrefixList({
  label,
  placeholder,
  value,
  onChange,
}: {
  label: string;
  placeholder: string;
  value: string[];
  onChange: (next: string[]) => void;
}) {
  return (
    <label className="block">
      <span className="mb-1 block text-xs font-medium">{label}</span>
      <TypedLines
        value={value}
        onSave={onChange}
        rows={4}
        spellCheck={false}
        placeholder={placeholder}
        className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 font-mono text-2xs outline-none focus:border-[var(--color-accent)]"
      />
    </label>
  );
}

/** Integer input that validates on every keystroke: commits valid values
 *  immediately and highlights invalid ones inline rather than on save. */
export function NumberField({
  value, min, max, onCommit, width = "w-24",
}: {
  value: number;
  min: number;
  max?: number;
  onCommit: (v: number) => void;
  width?: string;
}) {
  const read = (text: string) => wholeNumber(text) ?? NaN;
  const ok = (v: number) => Number.isFinite(v) && v >= min && (max === undefined || v <= max);
  const field = useTyped(String(value), (text) => { const v = read(text); if (ok(v)) onCommit(v); });
  const invalid = !ok(read(field.value));

  return (
    <div>
      <input
        {...field}
        onBlur={() => { if (!invalid) field.onBlur(); }}
        inputMode="numeric"
        className={`${width} rounded border bg-[var(--color-panel)] px-2 py-1.5 text-sm outline-none ${
          invalid ? "border-[var(--color-danger)]" : "border-[var(--color-border)] focus:border-[var(--color-accent)]"
        }`}
      />
      {invalid && (
        <p className="mt-1 text-2xs text-[var(--color-danger-ink)]">
          Enter a whole number {max !== undefined ? `between ${min} and ${max}` : `${min} or greater`}.
        </p>
      )}
    </div>
  );
}

/**
 * A plain number box: it shows what is typed, and saves it once it is in range. Brought into range as it was typed, "25"
 * became 45 (the 2 was put up to 4 first). Leaving the box brings it into range; left empty, it goes back to what it was.
 * Whole numbers, unless `step` is "any".
 */
export function NumberInput({ value, min, max = Infinity, onCommit, ...rest }: {
  value: number;
  min: number;
  max?: number;
  onCommit: (v: number) => void;
} & Omit<React.ComponentProps<"input">, "value" | "min" | "max" | "type" | "onChange" | "onBlur">) {
  const read = (text: string) => (!text.trim() ? NaN : rest.step === "any" ? Number(text) : Math.round(Number(text)));
  const field = useTyped(String(value), (text) => { const n = read(text); if (n >= min && n <= max) onCommit(n); });
  return (
    <input
      {...rest}
      {...field}
      type="number"
      min={min}
      max={Number.isFinite(max) ? max : undefined}
      onBlur={() => {
        const n = read(field.value);
        if (n < min || n > max) onCommit(Math.min(max, Math.max(min, n)));
        field.onBlur();
      }}
    />
  );
}

export function Field({ label, children }: { label: ReactNode; children: React.ReactNode }) {
  return (
    <label className="mb-2 block">
      <div className="mb-1 text-xs text-[var(--color-text-muted)]">{label}</div>
      {children}
    </label>
  );
}

/** The form that Edit on a row opens above the list. From far down a long list that is out of sight, and the button looked
 *  dead: its top is brought into view. Keyed by the item, so another row's Edit does too. */
export function EditBox({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => ref.current?.firstElementChild?.scrollIntoView({ block: "nearest" }), []);
  return <section ref={ref} className="rounded border border-[var(--color-border)] p-3 narrow:rounded-none narrow:border-x-0 narrow:px-0 [&>:first-child]:scroll-mt-4">{children}</section>;
}

/** Above Save, when what the form edits was changed while it was open (`useEditForm`). */
export function ChangedNote({ show }: { show: boolean }) {
  return show && <p role="status" className="my-2 text-xs text-amber-600 dark:text-amber-400">This changed while the form was open. The new values are in the form now, and what you typed is kept. Check it, then save.</p>;
}

export function SliderRow({
  label, value, min, max, step, display, onChange,
}: {
  label: string; value: number; min: number; max: number; step: number; display: string;
  onChange: (v: number) => void;
}) {
  // The thumb stays where it was put while that is saved: a setting comes back a moment later, and until then each step
  // began again from the old value. One save at a time, and only the newest.
  const [held, setHeld] = useState<number | null>(null);
  const next = useRef<number | null>(null), saving = useRef(false);
  async function move(v: number) {
    setHeld(v);
    next.current = v;
    if (saving.current) return;
    saving.current = true;
    try {
      while (next.current !== null) {
        const to = next.current;
        next.current = null;
        await onChange(to);
      }
    } finally {
      saving.current = false;
      setHeld(null);
    }
  }
  return (
    <div>
      <div className="mb-1 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
        <span>{label}</span>
        <span className="tabular-nums">{display}</span>
      </div>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={held ?? value}
        onChange={(e) => void move(parseFloat(e.target.value))}
        aria-label={label}
        aria-valuetext={display}
        className="w-full"
      />
    </div>
  );
}

/** Above "Save as new", when what the form edits was deleted while it was open (`useEditForm`). */
export function GoneNote({ show, also }: { show: boolean; also?: string }) {
  return show && <p role="alert" className="my-2 text-xs text-amber-600 dark:text-amber-400">This was deleted while it was open here. What you typed is kept. Save as new makes a new one.{also && ` ${also}`}</p>;
}
