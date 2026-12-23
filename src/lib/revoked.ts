import { keepDraft } from "./drafts.ts";
import { clearUnsent } from "./unsentStore.ts";
import { wordsOf } from "./wordsOwner.ts";

/**
 * The computer refused this device. Only its plain "revoked" answer clears what was typed for it and not sent: any other
 * refusal (a database it can't read just now, one that was replaced, something in between) leaves the words.
 */
export async function clearIfRevoked(res: Response, computer: string) {
  const said = (await res.json().catch(() => null)) as { error?: unknown } | null;
  if (res.status !== 401 || said?.error !== "revoked") return;
  for (const id of wordsOf(computer, "draft")) keepDraft(id, "");
  const held = wordsOf(computer, "held");
  clearUnsent((id) => held.has(id));
}
