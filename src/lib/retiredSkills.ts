// Built-in skills a release stopped shipping (0.23.3). No imports, so the
// script tests can load it.

/**
 * Built-ins no longer shipped, with the SHA-256 of `description + "\n" +
 * content` for every version that was. An install's copy is removed only while
 * it still matches one, so a skill the user edited stays theirs. Dropping a
 * name from `DEFAULT_SKILLS` is what keeps a later seed from re-adding it.
 */
export const RETIRED_SKILLS: Record<string, string[]> = {
  // 9 Dec review: no longer a default; Impeccable is the design skill to install.
  "frontend-design": ["f31a5f40d9a28b887a37515c752e31de32569cef89bd7e5cadf43ca7a2989f62"],
};

export async function skillHash(description: string, content: string): Promise<string> {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`${description}\n${content}`));
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Delete the retired built-ins this install still has unedited. Returns how many. */
export async function retireDefaultSkills(
  existing: { id: string; name: string; description: string | null; content: string }[],
  remove: (id: string) => Promise<unknown>,
  retired: Record<string, string[]> = RETIRED_SKILLS,
): Promise<number> {
  let removed = 0;
  for (const s of existing) {
    const hashes = retired[s.name];
    if (!hashes?.includes(await skillHash(s.description ?? "", s.content))) continue;
    await remove(s.id);
    removed += 1;
  }
  return removed;
}
