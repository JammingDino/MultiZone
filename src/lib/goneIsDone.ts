/**
 * A delete of something already gone did what was asked: a double-click, or
 * another window or the phone deleting it first, answers 404 ("not found: …")
 * and must not show an error toast. Import-free so `node --test` loads it.
 */
export function goneIsDone<T>(p: Promise<T>): Promise<T | undefined> {
  return p.catch((e: unknown) => {
    // A Tauri command rejects with the error's text, the HTTP transport with an Error.
    const msg = e instanceof Error ? e.message : String(e);
    if (msg.startsWith("not found")) return undefined;
    throw e;
  });
}
