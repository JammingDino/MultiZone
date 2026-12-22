/** A message held for its chat. `clientId` names it, here and on the computer, however often it is sent. */
export type Held = { at: number; opts?: { clientId?: string } };
export const heldId = (m: Held) => m.opts?.clientId ?? String(m.at);

/**
 * Messages a phone could not hand to its computer (0.21), per chat in the order
 * they were written. Each goes on its own, under its own id, so one the computer
 * already has is never stored again as part of another. One is let go of only
 * once it was sent, or dropped here or in another tab. `onChange` gets the chat
 * it is about, what that one holds, and the ids it let go of.
 */
export function createOutbox<T extends Held>(send: (chatId: string, item: T) => Promise<void>, onChange: (all: Record<string, T[]>, chatId: string, held: T[], gone: string[]) => void, kept: Record<string, T[]> = {}) {
  let lists: Record<string, T[]> = { ...kept };
  const sending = new Set<string>();
  const set = (chatId: string, held: T[], gone: string[] = []) => {
    lists = { ...lists, [chatId]: held };
    if (!held.length) delete lists[chatId];
    onChange(lists, chatId, held, gone);
  };
  const of = (chatId: string) => lists[chatId] ?? [];
  const without = (chatId: string, gone: string[]) => of(chatId).filter((m) => !gone.includes(heldId(m)));
  return {
    hold(chatId: string, item: T) { set(chatId, [...of(chatId), item]); },
    /** Another tab holds `theirs`, and has sent or dropped `gone`. */
    take(chatId: string, theirs: T[], gone: string[]) {
      const mine = without(chatId, gone), more = theirs.filter((t) => !mine.some((m) => heldId(m) === heldId(t)));
      if (more.length || mine.length < of(chatId).length) set(chatId, [...mine, ...more].sort((a, b) => a.at - b.at), gone);
    },
    drop(chatId: string) { set(chatId, [], of(chatId).map(heldId)); },
    /** Say all of them again: whether they may be kept has changed. */
    again() { for (const [id, held] of Object.entries(lists)) set(id, held); },
    /** Send a chat's messages one after another. False when there is none, or they are on their way already. */
    async flush(chatId: string): Promise<boolean> {
      if (sending.has(chatId) || !of(chatId).length) return false;
      sending.add(chatId);
      try {
        for (let item; (item = of(chatId)[0]); ) {
          await send(chatId, item);
          const gone = [heldId(item)];
          set(chatId, without(chatId, gone), gone);
        }
        return true;
      } finally { sending.delete(chatId); }
    },
  };
}

/**
 * When held messages are tried. `due` names the chats in order; a try that fails is, by `verdict`, worth another one
 * "later" (each wait twice the last), stopped by the link being "down" (`fresh` when it is back), or refused ("no").
 */
export function createSender(due: () => string[], flush: (chatId: string) => Promise<boolean>, verdict: (e: unknown) => "later" | "down" | "no", first = 5000, most = 240_000) {
  const waits = new Map<string, { wait: number; until: number }>();
  let busy = false, anew = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const plan = () => {
    clearTimeout(timer);
    const next = Math.min(...[...waits.values()].map((w) => w.until));
    if (Number.isFinite(next)) timer = setTimeout(() => void run(), Math.max(0, next - Date.now()));
  };
  const later = (id: string) => { const wait = Math.min((waits.get(id)?.wait ?? first / 2) * 2, most); waits.set(id, { wait, until: Date.now() + wait }); plan(); };
  /** One chat's, now. */
  const one = async (id: string) => {
    try {
      const sent = await flush(id);
      if (sent) waits.delete(id);
      else if (waits.has(id)) later(id); // on its way already, by hand: not due again until its next wait is over
      return sent;
    } catch (e) {
      const is = verdict(e);
      if (is === "later") later(id);
      else waits.set(id, { wait: first / 2, until: Infinity });
      throw e;
    }
  };
  async function run() {
    if (busy) return;
    busy = true;
    try {
      const ids = due();
      for (const id of waits.keys()) if (!ids.includes(id)) waits.delete(id);
      for (const id of ids) {
        if ((waits.get(id)?.until ?? 0) > Date.now()) continue;
        try { await one(id); } catch (e) { if (verdict(e) === "down") break; }
      }
    } finally { busy = false; plan(); }
    if (anew) { anew = false; await run(); }
  }
  return {
    one, run,
    /** Just held: try in a moment, whatever this chat waited before. */
    soon(id: string) { waits.delete(id); later(id); },
    /** The link is back: nothing has to wait any more. */
    fresh() { waits.clear(); anew = busy; return run(); },
  };
}
