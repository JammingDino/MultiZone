/**
 * Fill a blank default directory, judged on the stored row, not on the window's copy of it.
 * The copy can be older than a change made over the API while the window was loading; going by
 * it put Downloads over the folder the API had just set. Returns whether it wrote.
 */
export async function fillDefaultDirectory(
  readRow: () => Promise<string | null>,
  write: (dir: string) => Promise<unknown>,
  dir: () => Promise<string>,
): Promise<boolean> {
  const stored = (JSON.parse((await readRow()) || "{}") as { defaultDirectory?: unknown }).defaultDirectory;
  if (typeof stored === "string" && stored.trim()) return false;
  await write(await dir());
  return true;
}
