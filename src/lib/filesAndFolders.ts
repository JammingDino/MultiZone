/** "3 files", "1 folder", "3 files and 1 folder": a folder's shown path ends in a slash. */
export function filesAndFolders(list: { displayPath: string }[]): string {
  const folders = list.filter((f) => f.displayPath.endsWith("/")).length;
  const say = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;
  if (!folders) return say(list.length, "file");
  return list.length === folders ? say(folders, "folder") : `${say(list.length - folders, "file")} and ${say(folders, "folder")}`;
}
