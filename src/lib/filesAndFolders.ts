/** "3 files", "1 folder", "3 files and 1 folder": a folder's shown path ends in a slash. */
export function filesAndFolders(list: { displayPath: string }[]): string {
  const folders = list.filter((f) => f.displayPath.endsWith("/")).length;
  const say = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;
  if (!folders) return say(list.length, "file");
  return list.length === folders ? say(folders, "folder") : `${say(list.length - folders, "file")} and ${say(folders, "folder")}`;
}

/** A shown path from the folder `root` it is in, if it is. `root` is written with `/`; the path, on Windows, may not be. */
export function under(root: string, path: string): string {
  const at = path.replaceAll("\\", "/");
  return root && at.startsWith(root) && at !== root ? at.slice(root.length) : path;
}
