/**
 * A large dropped file goes to the model by path, not by content (0.19.3
 * backlog): a 40 MB log does not need to be in context when the agent can open
 * the part it needs with its read tool. Only a drop that came with real paths
 * can do this (the desktop's drop bridge); anything else is inlined as before.
 */

/** Text above this is referenced, not inlined: about 64K tokens of prose. */
export const INLINE_LIMIT_BYTES = 256 * 1024;

export interface DropFile { name: string; size: number }
export interface DropPath { path: string; isDir: boolean }

const baseName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

/**
 * Which of `big` (files already judged large text) can be referenced, and by
 * which path. A name two dropped paths share is ambiguous, so it is not
 * referenced: inlining the wrong file's content would be worse than inlining.
 */
export function referenceable<F extends DropFile>(big: F[], paths: DropPath[]): { file: F; path: string }[] {
  const files = paths.filter((p) => !p.isDir);
  return big.flatMap((file) => {
    const hits = files.filter((p) => baseName(p.path) === file.name);
    return hits.length === 1 ? [{ file, path: hits[0].path }] : [];
  });
}

const mb = (n: number) => (n >= 1024 * 1024 ? `${(n / (1024 * 1024)).toFixed(1)} MB` : `${Math.round(n / 1024)} KB`);

/** What the model is given instead of the file's content. */
export function referenceNote(path: string, size: number): string {
  return (
    `[Not inlined: this file is ${mb(size)}, too large to put in the conversation. ` +
    `It is at ${path} and has been granted to this chat. Open the parts you need ` +
    `with your read tool (offset and limit), or search it, rather than reading it whole.]`
  );
}

/**
 * Where each large file goes: by reference when its path is known and could be
 * granted to the chat, inline otherwise. Every file lands in one of the two; a
 * failed grant must not lose the attachment.
 */
export async function placeLarge<F extends DropFile>(
  big: F[],
  paths: DropPath[],
  grant: (path: string) => Promise<boolean>,
): Promise<{ referenced: { file: F; path: string }[]; inline: F[] }> {
  const referenced: { file: F; path: string }[] = [];
  for (const r of referenceable(big, paths)) if (await grant(r.path)) referenced.push(r);
  return { referenced, inline: big.filter((f) => !referenced.some((r) => r.file === f)) };
}
