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

/** Built-ins whose text changed, with the same hash of every earlier version: an unedited copy gets the new text. */
export const OUTDATED_SKILLS: Record<string, string[]> = {
  "about-this-app": [
    "b3997f3182c0aade20521c55573bde6aa1fbd7a09c36f75c2beaeb4a8d583f66",
    "3af88ff0b28f4a6dd902ab6dc94a50b8dff6122a8ff7562e01e4589fecac2f9d",
    "c6c01773cf6f177683098e5ca2b0f091571f51e95350dd8b662c19a4a4c39801",
    "e42c50c23452e2663e4db835c43f05c67f914ca4da347d182d8d080ff6459ce2",
    "2159738be65cd4229d4da666515a9c9ebae69307c6bf7d4db8311c4b5794dc50",
    "1ae8ae78622e8970f0b758e54bbe4998bd8bf7772039964234c9c86a18012402",
    "cd226fd77f6215d8aeef194fec972bb09003c1b85b00e7ffa407f4cbfb6cb0ae",
    "87ad579f8aa9b7e3aa5930a2d82971dca18bc340bb40c5912d43c3db6592c460",
    "ff4ea0d28a6e86920b07625d0e74d344a9d2a34a288d396097e4d0b75afc8585",
    "b949364e3a4bc8c1ed48bd21c47cb925829b089e79b3fadebc11209af0a6da75",
    "e058878350dbe06c13bddb8a09b6d036efafd6fc865d95326890c65a01d5b125",
    "3a7ee13316294228859e0993d16b63911fe5f96deca6ab50a8363ade3e4d644f",
    "06ce561d91cc56acd60f5aabc7d8704d0d8c85a70253117225dcc1ad66d723a9",
    "c33bd02f1ec0cbf568e3dcb15f2fd442ed001baaafb6d2f8caaba2278f1715fc",
    "326e44ddfb1f593debf21773dbb22a7bc56df3590e98547f5aaa6b75f50fa625",
  ],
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

/** Write the shipped text over unedited older copies, keeping each one's id and on/off. Returns how many. */
export async function refreshDefaultSkills<S extends { name: string; description: string | null; content: string }>(
  existing: S[],
  shipped: { name: string; description: string; content: string }[],
  save: (skill: S) => Promise<unknown>,
  outdated: Record<string, string[]> = OUTDATED_SKILLS,
): Promise<number> {
  let changed = 0;
  for (const s of existing) {
    const next = shipped.find((d) => d.name === s.name);
    if (!next || !outdated[s.name]?.includes(await skillHash(s.description ?? "", s.content))) continue;
    await save({ ...s, description: next.description, content: next.content });
    changed += 1;
  }
  return changed;
}
