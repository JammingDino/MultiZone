/** A path's last part, a trailing slash aside. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** The folder a file is in. A drive's root keeps its slash: "C:" alone is whatever folder that drive was last in. */
export function folderOf(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return path.slice(0, /^[A-Za-z]:$/.test(path.slice(0, cut)) ? cut + 1 : cut) || "/";
}
