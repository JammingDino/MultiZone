/**
 * Messages a phone could not hand to its computer (0.21). One per chat is
 * enough: the composer is disabled-looking while one waits. `flush` takes the
 * item out BEFORE sending, so a second flush (the `online` event and the
 * visibility event firing together, or Retry tapped meanwhile) finds nothing
 * and cannot send it twice; a failed send puts it back. `onChange` also gets
 * `all`, with the ones on their way: what a reload would lose.
 */
export function createOutbox<T>(send: (chatId: string, item: T) => Promise<void>, onChange: (items: Record<string, T>, all: Record<string, T>) => void, join: (old: T, item: T) => T = (_, item) => item, kept: Record<string, T> = {}) {
  const items: Record<string, T> = { ...kept };
  const away: Record<string, T> = {};
  const emit = () => {
    const all = { ...away };
    for (const [id, item] of Object.entries(items)) all[id] = id in away ? join(away[id], item) : item;
    onChange({ ...items }, all);
  };
  return {
    // A second hold joins the first (when `join` is given), also while the first is out being sent.
    hold(chatId: string, item: T) { const old = items[chatId]; items[chatId] = old !== undefined ? join(old, item) : item; emit(); },
    drop(chatId: string) { delete items[chatId]; emit(); },
    async flush(chatId: string): Promise<boolean> {
      const item = items[chatId];
      if (item === undefined) return false;
      delete items[chatId];
      away[chatId] = item;
      emit();
      try {
        await send(chatId, item);
        delete away[chatId];
        emit();
        return true;
      } catch (e) {
        delete away[chatId];
        // Something may have been held while this was in flight: keep both, this one first.
        const later = items[chatId];
        items[chatId] = later !== undefined ? join(item, later) : item;
        emit();
        throw e;
      }
    },
  };
}
