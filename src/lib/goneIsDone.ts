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

/**
 * A staged edit another window or the phone settled first answers 409 "already
 * applied" / "already discarded": the queue item is done either way, so no error.
 */
export function settledIsDone<T>(p: Promise<T>): Promise<T | undefined> {
  return p.catch((e: unknown) => {
    const msg = e instanceof Error ? e.message : String(e);
    if (msg === "already applied" || msg === "already discarded") return undefined;
    throw e;
  });
}

/** A read that failed: only a real "not found" means the thing is gone; anything else (a dropped link, a busy app) is "couldn't load". */
export const isNotFound = (e: unknown) => (e instanceof Error ? e.message : String(e)).startsWith("not found");
