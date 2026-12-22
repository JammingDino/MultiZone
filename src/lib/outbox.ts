/**
 * Messages a phone could not hand to its computer (0.21). One per chat is
 * enough: the composer is disabled-looking while one waits. `flush` takes the
 * item out BEFORE sending, so a second flush (the `online` event and the
 * visibility event firing together, or Retry tapped meanwhile) finds nothing
 * and cannot send it twice; a failed send puts it back, unless it was dropped or
 * replaced meanwhile. `onChange` also gets the chat it is about and what that one
 * holds, on its way too: what a reload would lose.
 */
export function createOutbox<T>(send: (chatId: string, item: T) => Promise<void>, onChange: (items: Record<string, T>, chatId: string, held: T | undefined) => void, join: (old: T, item: T) => T = (_, item) => item, kept: Record<string, T> = {}) {
  const items: Record<string, T> = { ...kept };
  const away: Record<string, T> = {};
  const held = (id: string) => (id in away ? (id in items ? join(away[id], items[id]) : away[id]) : items[id]);
  const emit = (id: string) => onChange({ ...items }, id, held(id));
  return {
    // A second hold joins the first (when `join` is given), also while the first is out being sent.
    hold(chatId: string, item: T) { const old = items[chatId]; items[chatId] = old !== undefined ? join(old, item) : item; emit(chatId); },
    /** Sent or dropped (null), or added to, somewhere else: that is how it stands. */
    take(chatId: string, item: T | null) { delete away[chatId]; if (item) items[chatId] = item; else delete items[chatId]; emit(chatId); },
    drop(chatId: string) { this.take(chatId, null); },
    /** Say all of them again: whether they may be kept has changed. */
    again() { for (const id of new Set([...Object.keys(items), ...Object.keys(away)])) emit(id); },
    async flush(chatId: string): Promise<boolean> {
      const item = items[chatId];
      if (item === undefined) return false;
      delete items[chatId];
      away[chatId] = item;
      emit(chatId);
      try {
        await send(chatId, item);
        if (away[chatId] === item) delete away[chatId];
        emit(chatId);
        return true;
      } catch (e) {
        if (away[chatId] === item) {
          // Something may have been held while this was in flight: keep both, this one first.
          items[chatId] = held(chatId)!;
          delete away[chatId];
        }
        emit(chatId);
        throw e;
      }
    },
  };
}
