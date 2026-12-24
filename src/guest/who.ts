// What a guest's browser remembers of them, for the next shared chat or board at this address: their name and icon.
// Storage may be off (a private window, a blocked site): then they are asked each time, and nothing else changes.
const KEY = "mzGuestWho";

export interface Who { name: string; icon: string }

/** Where a shared board's page keeps {token, code}. */
export const BOARD_KEY = "mz-guest-board";
export function recall(key: string): string | null { try { return localStorage.getItem(key); } catch { return null; } }
export function remember(key: string, value: string | null) { try { if (value === null) localStorage.removeItem(key); else localStorage.setItem(key, value); } catch { /* not kept */ } }
/** The same for this tab alone, which comes before what the browser keeps: two tabs may be on two chats or boards. */
export function recallHere(key: string): string | null { try { return sessionStorage.getItem(key); } catch { return null; } }
export function rememberHere(key: string, value: string | null) { try { if (value === null) sessionStorage.removeItem(key); else sessionStorage.setItem(key, value); } catch { /* not kept */ } }

export function parseWho(raw: string | null): Who {
  try {
    const v = JSON.parse(raw ?? "");
    return { name: typeof v?.name === "string" ? v.name.slice(0, 40) : "", icon: typeof v?.icon === "string" ? v.icon.slice(0, 20) : "person" };
  } catch { return { name: "", icon: "person" }; }
}
export const who = () => parseWho(recall(KEY));
export const keepWho = (w: Who) => remember(KEY, JSON.stringify(w));
