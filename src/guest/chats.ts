// The shared chats this browser has joined at this address: for each its guest token, so a shared board can show the ones
// on it (docs/LIVE_SHARING.md, "Chats on a shared board"). A token goes to its own host in a header and nowhere else:
// never in an address, a saved board, or anything the board's other guests get.
import { recall, recallHere, remember, rememberHere } from "./who.ts";

export interface JoinedChat { chat: string; token: string; code: string }
/** The chat the shared-chat page is on, and the list of every chat joined here. */
export const TOKEN = "mzGuest", CODE = "mzGuestCode", CHATS = "mzGuestChats";
/** The most the host reads from one request (MAX_CHATS, remote/share.rs). */
const MOST = 50;

export function parseChats(raw: string | null): JoinedChat[] {
  try {
    const v: unknown = JSON.parse(raw ?? "[]");
    return (Array.isArray(v) ? v : []).filter((c) => typeof c?.chat === "string" && typeof c.code === "string" && typeof c.token === "string" && /^\w{16,200}$/.test(c.token)).slice(0, MOST);
  } catch { return []; }
}
let held: JoinedChat[] | null = null; // storage is off: only for this visit
export const joinedChats = () => held ?? parseChats(recall(CHATS));
function save(list: JoinedChat[]) {
  const raw = list.length ? JSON.stringify(list) : null;
  remember(CHATS, raw);
  held = recall(CHATS) === raw ? null : list;
}
/** The newest first; a chat joined again keeps only its new token. */
export const keepChat = (c: JoinedChat) => save([c, ...joinedChats().filter((x) => x.chat !== c.chat)].slice(0, MOST));
/** Its share ended, or the guest was removed: nothing here opens it any more. */
export function forgetChat(token: string) {
  save(joinedChats().filter((c) => c.token !== token));
  if (recall(TOKEN) === token) remember(TOKEN, null);
  if (recallHere(TOKEN) === token) rememberHere(TOKEN, ""); // not null: another tab's chat is not this one's
}
/** The chat this tab is on, or in a new tab the last one. */
export const chatHere = () => ({ token: recallHere(TOKEN) ?? recall(TOKEN) ?? "", code: recallHere(CODE) ?? recall(CODE) ?? "" });
export function beOn(token: string, code: string) { for (const keep of [remember, rememberHere]) { keep(TOKEN, token); keep(CODE, code); } }
/** What is typed in a shared chat or board and not sent, in this tab: `of` is the chat, or who this guest is on the board. */
export const draftOf = (of: string) => recallHere(`mzGuestDraft ${of}`) ?? "";
export const keepDraft = (of: string, text: string) => rememberHere(`mzGuestDraft ${of}`, text || null);
const plain = (code: string) => code.toUpperCase().replace(/[^A-Z0-9]/g, "");
export const chatWithCode = (code: string) => joinedChats().find((c) => c.code && plain(c.code) === plain(code)) ?? null;

/** The code in this page's own address; "" when what is there can't be read. */
export function linkCode(): string { try { return decodeURIComponent(location.hash.slice(1)); } catch { return ""; } }

/** The code in what a guest pasted: a chat's link, or the code alone. */
export function codeIn(pasted: string): { code: string; board: boolean } | null {
  const s = pasted.trim(), i = s.indexOf("#");
  let code = i < 0 ? s : s.slice(i + 1);
  try { code = decodeURIComponent(code); } catch { /* as it is */ }
  return /^[A-Z0-9]{4}([- ]?[A-Z0-9]{4}){1,4}$/i.test(code) ? { code, board: i > 0 && /\/guest\/board\/?(\?.*)?$/.test(s.slice(0, i)) } : null;
}

// The way back from a chat to the board it was opened from, in this tab only: where the board stood, nothing of the chat.
const BACK = "mzGuestBack";
export const fromBoard = (): string | null => { try { return sessionStorage.getItem(BACK); } catch { return null; } };
export const leaveBoard = (at: unknown) => { try { sessionStorage.setItem(BACK, JSON.stringify(at)); } catch { /* the browser's own Back */ } };
