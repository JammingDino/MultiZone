/**
 * Two per-zone settings that live in the zone's tool config JSON (docs/LIVE_SHARING.md,
 * docs/SANDBOX.md): `guestTools` (which guest-safe tools a shared chat on this zone may use;
 * no key follows Settings → Phone & remote) and `shell_sandbox_allow` (extra folders a
 * sandboxed run may write in). Every function returns the config unchanged while it isn't
 * valid JSON (mid-edit in the raw box).
 */

/** What a shared chat can ever use; the backend (share.rs GUEST_SAFE) holds the same list. */
export const GUEST_SAFE: { id: string; label: string }[] = [
  { id: "smart_search", label: "Web search" },
  { id: "web_search", label: "Web search (simple)" },
  { id: "get_current_datetime", label: "Date and time" },
  { id: "render_chart", label: "Charts" },
  { id: "plot_function", label: "Function plots" },
  { id: "draw_diagram", label: "Diagrams" },
];

/** A tool config read as an object; null when the text isn't one (yet). */
export const parse = (cfg: string): Record<string, unknown> | null => {
  try {
    const o = JSON.parse(cfg || "{}");
    return o && typeof o === "object" && !Array.isArray(o) ? o : null;
  } catch { return null; }
};
const write = (cfg: string, edit: (o: Record<string, unknown>) => void) => {
  const o = parse(cfg);
  if (!o) return cfg;
  edit(o);
  return JSON.stringify(o);
};
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

/** The zone's own guest tools, or null when it follows the app setting. */
export function zoneGuestTools(cfg: string): string[] | null {
  const v = parse(cfg)?.guestTools;
  return Array.isArray(v) ? strings(v) : null;
}
/** A list sets it (an empty one means no tools); null goes back to following Settings. */
export function setZoneGuestTools(cfg: string, list: string[] | null): string {
  return write(cfg, (o) => { if (list) o.guestTools = list; else delete o.guestTools; });
}

export const allowedFolders = (cfg: string): string[] => strings(parse(cfg)?.shell_sandbox_allow);

/** An absolute path that isn't the filesystem root; the backend also refuses home and wider. */
export function folderProblem(path: string): string | null {
  const p = path.trim();
  if (!/^(\/|[A-Za-z]:[\\/]|\\\\)/.test(p)) return "Use a full path, such as /Volumes/data/out.";
  if (/^(\/+|[A-Za-z]:[\\/]*)$/.test(p)) return "That is the whole disk; pick a folder inside it.";
  return null;
}
export function addAllowedFolder(cfg: string, path: string): string {
  const p = path.trim().replace(/(.)[\\/]+$/, "$1");
  const cur = allowedFolders(cfg);
  return cur.includes(p) ? cfg : write(cfg, (o) => { o.shell_sandbox_allow = [...cur, p]; });
}
export function removeAllowedFolder(cfg: string, path: string): string {
  return write(cfg, (o) => {
    const left = allowedFolders(cfg).filter((x) => x !== path);
    if (left.length) o.shell_sandbox_allow = left; else delete o.shell_sandbox_allow;
  });
}
