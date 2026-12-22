/**
 * Which computer the words kept on this device belong to, per draft or chat id. Words with no owner (kept before this
 * was noted, or typed for this device itself) are never cleared for a computer.
 */
const KEY = "mz.wordsOwner";
let source: () => string | undefined = () => undefined;
/** The transport says which paired computer is being used, if any. */
export function setWordsOwner(of: () => string | undefined) { source = of; }

const read = (): Record<string, string> => { try { return JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {}; } catch { return {}; } };

/** Words are being kept under `id`. `fresh`: there were none, so whoever owned the last ones no longer matters. */
export function claimWords(id: string, fresh = false) {
  const all = read(), now = source();
  if ((all[id] && !fresh) || all[id] === now) return;
  if (now) all[id] = now; else delete all[id];
  try { localStorage.setItem(KEY, JSON.stringify(all)); } catch { /* storage is full or off: the words stay */ }
}

export const wordsOf = (computer: string) => new Set(Object.entries(read()).filter(([, c]) => c === computer).map(([id]) => id));
