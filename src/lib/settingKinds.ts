/**
 * A stored setting of the wrong kind reads as its default (sweep 27).
 *
 * The settings row is a JSON blob anyone can write: the API, `app_control`, a
 * hand-edited backup. `fontSize: "huge"` used to land in the store as is, so
 * every reader had to guard its own `typeof` or render nonsense. A value whose
 * kind differs from the default's is dropped here instead, and so is a null
 * over a default that is not null: the API documents null as "back to the
 * default". Settings whose default is null ("a string, or none") take anything.
 * `table` (setting_kinds.json, sweep 31) lists the choices of a setting that
 * has fixed ones, and a value outside them reads as the default too; it also
 * gives the kind of a setting whose default is null (`planUsagePauseAt`).
 */
export const kindOf = (v: unknown): string => (v === null ? "null" : Array.isArray(v) ? "array" : typeof v);

export function sameKindAsDefault<T extends object>(defaults: T, stored: Partial<T>, table: Record<string, unknown> = {}): Partial<T> {
  return Object.fromEntries(
    Object.entries(stored ?? {}).filter(([k, v]) => {
      const d = (defaults as Record<string, unknown>)[k];
      const want = table[k];
      if (v === null) return d === null || d === undefined;
      if (Array.isArray(want)) return want.includes(v);
      if (typeof want === "string") return kindOf(v) === want;
      return d === null || d === undefined || kindOf(v) === kindOf(d);
    }),
  ) as Partial<T>;
}
