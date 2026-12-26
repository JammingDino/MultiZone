// A text saved whole over the one it was read from (a file, a study sheet), when the answer to a save was lost and it was typed
// in since: what is stored is then this editor's own earlier save (`tried`), not a change made elsewhere.

/** Saves `text` over the version `at`; refused, over its own earlier save when that is what is stored. `failed` is told what is there now. */
export async function saveText<F extends { content: string; modifiedMs: number | null }>(
  io: { read: () => Promise<F>; write: (at: number | null) => Promise<F> }, text: string, at: number | null, tried: string[], failed: (now: F | null) => void,
): Promise<F> {
  try { return await io.write(at); } catch (e) {
    const now = await io.read().catch(() => null);
    if (now?.content === text) return now; // this one landed too
    if (now && tried.includes(now.content)) return io.write(now.modifiedMs);
    failed(now);
    throw e;
  }
}

/** The text a sheet's edit is told by when it is saved: the app keeps what was added below that since. */
export const baseOf = (now: string, base: string, tried: string[]): string =>
  [base, ...tried].filter((t) => now.trimEnd().startsWith(t.trimEnd())).sort((a, b) => b.length - a.length)[0] ?? base;
