/**
 * Which computer the words kept on this device belong to, per draft or chat id. Words with no owner (kept before this
 * was noted, or typed for this device itself) are never cleared for a computer.
 */
const KEY = "mz.wordsOwner";
let source: () => string | undefined = () => undefined;
/** The transport says which paired computer is being used, if any. */
export function setWordsOwner(of: () => string | undefined) { source = of; }

const read = (): Record<string, string> => { try { return JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {}; } catch { return {}; } };

/**
 * Words are being kept under `key`, typed for `owner` (none: for this device itself). `keepFirst`: an owner already
 * noted stays, as for a held message, which is for the computer it was first held for.
 */
export function claimWords(key: string, owner = source(), keepFirst = false) {
  const all = read();
  if ((keepFirst && all[key]) || all[key] === owner) return;
  if (owner) all[key] = owner; else delete all[key];
  try { localStorage.setItem(KEY, JSON.stringify(all)); } catch { /* storage is full or off: the words stay */ }
}

export const wordsOwner = () => source();
/** The ids of one kind ("draft" or "held") owned by a computer: a chat's draft and its held messages are owned apart. */
export const wordsOf = (computer: string, kind: "draft" | "held") =>
  new Set(Object.entries(read()).filter(([k, c]) => c === computer && k.startsWith(`${kind}:`)).map(([k]) => k.slice(kind.length + 1)));
