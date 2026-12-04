/**
 * Whether a parsed JSON file can be imported as a zone. Import-free so
 * `node --test` loads it directly.
 */

/** Other MultiZone files that are easy to drop on the library by mistake. */
const OTHER_KINDS: Record<string, string> = {
  "multizone.saved-run": "a saved run",
  "multizone.settings": "a settings export",
};

/** A zone file has at least one of these; a name or an icon alone is not a zone. */
const ZONE_FIELDS = ["systemPrompt", "system", "model", "tools", "toolsEnabled", "toolConfig"];

/** Why `raw` isn't a zone, as a short message for the import toast, or null when it is one. */
export function notAZone(raw: unknown): string | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return "Not a zone file";
  const o = raw as Record<string, unknown>;
  if (typeof o.kind === "string" && Object.hasOwn(OTHER_KINDS, o.kind)) return `That's ${OTHER_KINDS[o.kind]}, not a zone`;
  if (!ZONE_FIELDS.some((k) => o[k] != null)) return "Not a zone file: it has no prompt, model or tools";
  return null;
}
